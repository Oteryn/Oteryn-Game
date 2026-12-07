//! Private ADM-01 endpoint. Database-backed handlers commit their receipts and
//! append-only ledger in the same transaction as the authoritative change.
use super::{
    config::AdminConfig,
    secure_file::{effective_uid, open_read_directory},
    uuid_bytes, uuid_text,
    world_admission::{AdmissionError, AdmissionFence, set_world_admission},
};
use crate::durability::runtime_scope_assignment::NodeRegistrationFact;
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use crate::foundation::WorldId;
use oteryn_admin_contracts::{
    Effect, ErrorCode as E, KickParams, KickResult, NODE_ADMIN_MAX_FRAME, NodeAdminReply as Reply,
    NodeAdminRequest, NodeCommand, NodeReceipt, NodeResult, Operation, Preview, WorldStateParams,
    WorldStateResult, digest, node_command_binding, parse_json, signed_bytes,
};
use oteryn_foundation::CancellationToken;
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, PgTransaction};
use std::{
    io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    time::timeout,
};

pub(super) mod staff_rename;

const FRAME_TIMEOUT: Duration = Duration::from_secs(1);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Scope {
    pub world: String,
    pub channel: String,
    pub registration: NodeRegistrationFact,
    pub generation: u64,
    pub staff_rename_recovery: Option<staff_rename::StaffRenameRecovery>,
}

struct Socket {
    listener: UnixListener,
    path: PathBuf,
    _lock: std::fs::File,
}

impl Socket {
    async fn bind(config: &AdminConfig) -> io::Result<Self> {
        let parent = config
            .socket_path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?;
        let uid = effective_uid();
        let directory =
            open_read_directory(parent, uid).map_err(|_| io::ErrorKind::PermissionDenied)?;
        let metadata = rustix::fs::fstat(&directory)?;
        if metadata.st_uid != uid
            || metadata.st_mode & 0o007 != 0
            || !peer_allowed(uid, config.agent_uid, config.agent_uid)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut lock_path = config.socket_path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = std::fs::File::from(rustix::fs::open(
            Path::new(&lock_path),
            rustix::fs::OFlags::RDWR
                | rustix::fs::OFlags::CREATE
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )?);
        lock.try_lock().map_err(io::Error::from)?;
        match std::fs::symlink_metadata(&config.socket_path) {
            Ok(entry) if entry.uid() == uid && entry.file_type().is_socket() => {
                match timeout(FRAME_TIMEOUT, UnixStream::connect(&config.socket_path)).await {
                    Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        std::fs::remove_file(&config.socket_path)?;
                    }
                    _ => return Err(io::ErrorKind::AddrInUse.into()),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
        }
        let socket = Self {
            listener: UnixListener::bind(&config.socket_path)?,
            path: config.socket_path.clone(),
            _lock: lock,
        };
        // The provisioned directory grants traversal. The kernel peer UID
        // below is the authorization boundary and is checked before parsing.
        std::fs::set_permissions(&socket.path, std::fs::Permissions::from_mode(0o666))?;
        Ok(socket)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn peer_allowed(node_uid: u32, agent_uid: u32, peer: u32) -> bool {
    peer != 0 && peer != node_uid && peer == agent_uid
}

pub(super) async fn serve(
    config: Option<&AdminConfig>,
    root: &DurabilityRoot,
    scope: Scope,
    stop: &CancellationToken,
) -> io::Result<()> {
    let Some(config) = config else {
        stop.cancelled().await;
        return Ok(());
    };
    let socket = Socket::bind(config).await?;
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return Ok(()),
            accepted = socket.listener.accept() => accepted,
        };
        let (mut stream, _) = match accepted {
            Ok(connection) => connection,
            Err(error) => {
                super::serve::event(&format!(
                    "event=channel_runtime state=admin_socket_accept_retry reason={:?}",
                    error.kind()
                ));
                tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    () = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
                continue;
            }
        };
        if !stream
            .peer_cred()
            .is_ok_and(|peer| peer_allowed(effective_uid(), config.agent_uid, peer.uid()))
        {
            continue;
        }
        let Ok(Ok(request)) = timeout(FRAME_TIMEOUT, read_request(&mut stream)).await else {
            continue;
        };
        // After issuance the operation runs to its own bounded conclusion even
        // if the client closes the socket. A retry consults the durable receipt.
        let reply = timeout(COMMAND_TIMEOUT, execute(root, &scope, request))
            .await
            .unwrap_or(Reply::IssuedUnknown);
        if let Ok(bytes) = serde_json::to_vec(&reply)
            && let Ok(length) = u32::try_from(bytes.len())
            && bytes.len() <= NODE_ADMIN_MAX_FRAME
        {
            let _ = timeout(FRAME_TIMEOUT, async {
                stream.write_u32(length).await?;
                stream.write_all(&bytes).await
            })
            .await;
        }
    }
}

async fn read_request(stream: &mut UnixStream) -> io::Result<NodeAdminRequest> {
    let length = stream.read_u32().await? as usize;
    if length > NODE_ADMIN_MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await?;
    parse_json(&bytes)
        .and_then(serde_json::from_value)
        .map_err(|_| io::ErrorKind::InvalidData.into())
}

struct Validated {
    envelope: NodeAdminRequest,
    command: NodeCommand,
    binding: String,
}

impl Validated {
    fn new(scope: &Scope, envelope: NodeAdminRequest) -> Result<Self, E> {
        let request = &envelope.request;
        let command = NodeCommand::decode(request)?;
        let node = uuid_text(scope.registration.node_id().as_bytes());
        let op = Operation::parse(&request.operation).ok_or(E::AdmUnknownOperation)?;
        if !oteryn_admin_contracts::ACTIVE_NODE_OPERATIONS.contains(&op) {
            return Err(E::AdmUnknownOperation);
        }
        if request.target.world_id.as_deref() != Some(scope.world.as_str())
            || request
                .target
                .node_id
                .as_ref()
                .is_some_and(|id| *id != node)
        {
            return Err(E::AdmTargetNotFound);
        }
        if request.risk_class < op.minimum() {
            return Err(E::AdmPreconditionFailed);
        }
        if op != Operation::CharacterRenameStaff
            && (request.target.account_ref.is_some()
                || (op != Operation::PlayerKick && request.target.character_id.is_some()))
        {
            return Err(E::AdmInvalidParams);
        }
        if op == Operation::PlayerKick && request.operation_version != 2 {
            return Err(E::AdmPreconditionFailed);
        }
        let binding = node_command_binding(request).map_err(|_| E::AdmInvalidParams)?;
        Ok(Self {
            envelope,
            command,
            binding,
        })
    }
}

async fn execute(root: &DurabilityRoot, scope: &Scope, envelope: NodeAdminRequest) -> Reply {
    let input = match Validated::new(scope, envelope) {
        Ok(input) => input,
        Err(code) => return Reply::NotIssued { code },
    };
    let mut holder = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Reply::NotIssued { code: E::AdmBusy },
        CheckoutOutcome::Failed(error) => {
            return refused(match error {
                DurabilityError::RootTaskFailed => E::AdmTargetUnavailable,
                _ => E::AdmInternal,
            });
        }
    };
    let prepared = match input.command {
        NodeCommand::CharacterRenameStaff(ref params) => {
            staff_rename::prepare(&mut holder, scope, &input, params).await
        }
        _ => prepare(&mut holder, scope, input).await,
    };
    match prepared {
        Ok(Prepared::Replied(reply)) => reply,
        Ok(Prepared::Commit(tx, receipt)) => match tx.commit().await {
            Ok(()) => Reply::Completed { receipt },
            Err(_) => Reply::IssuedUnknown,
        },
        Err(reply) => reply,
    }
}

enum Prepared<'a> {
    Replied(Reply),
    Commit(PgTransaction<'a>, Box<NodeReceipt>),
}

async fn prepare<'a>(
    holder: &'a mut PgConnection,
    scope: &Scope,
    input: Validated,
) -> Result<Prepared<'a>, Reply> {
    let request = &input.envelope.request;
    let mut tx = holder.begin().await.map_err(read_error)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms';")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    // Serialize both replay and conflicting world/character work. The
    // transaction-scoped lock is released on commit, refusal or cancellation.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{}", scope.world))
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
    if !locked {
        return Err(refused(E::AdmBusy));
    }
    let retained: Vec<(String, Value)> = sqlx::query_as(
        "SELECT binding,receipt FROM admin_node_receipts
         WHERE operation_id = $1::text::uuid OR request_id = $2::text::uuid LIMIT 2",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(read_error)?;
    if let [(binding, receipt)] = retained.as_slice() {
        let receipt: NodeReceipt =
            serde_json::from_value(receipt.clone()).map_err(|_| Reply::ReadFailed)?;
        return if binding == &input.binding
            && receipt.operation_id == request.admin_operation_id
            && receipt.request_id == request.request_id
        {
            Ok(Prepared::Replied(Reply::Completed {
                receipt: Box::new(receipt),
            }))
        } else {
            Err(refused(E::AdmIdempotencyConflict))
        };
    }
    if !retained.is_empty() {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_command_claims
                       WHERE operation_id=$1::text::uuid OR request_id=$2::text::uuid)",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if claimed {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    let mut admission = AdmissionFence::lock(&mut tx).await.map_err(read_error)?;
    check_custody(admission.connection(), scope).await?;
    check_expiry(admission.connection(), &request.expires_at).await?;
    let (result, preview) = match input.command {
        NodeCommand::PlayerKick(params) => {
            let (session, result, preview) = resolve_kick(
                admission.connection(),
                scope,
                request.target.character_id.as_deref(),
                params,
                request.dry_run,
            )
            .await?;
            if let Some(preview) = preview {
                check_expiry(&mut tx, &request.expires_at).await?;
                tx.rollback().await.map_err(read_error)?;
                return Ok(Prepared::Replied(Reply::KickPreview { result, preview }));
            }
            fence_kick(admission.connection(), &session, &result).await?;
            (NodeResult::PlayerKick(result), None)
        }
        NodeCommand::WorldStateSet(params) => {
            set_world_state(
                admission,
                scope,
                &request.admin_operation_id,
                params,
                request.dry_run,
            )
            .await?
        }
        _ => return Err(refused(E::AdmUnknownOperation)),
    };

    let (ledger_id, completed_at) = append_ledger(&mut tx, &input.envelope, &result).await?;
    let receipt = NodeReceipt {
        ledger_id,
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at,
        preview,
        result,
    };
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
         VALUES($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(&receipt.operation_id)
    .bind(&receipt.request_id)
    .bind(input.binding)
    .bind(sqlx::types::Json(&receipt))
    .execute(&mut *tx)
    .await
    .map_err(write_error)?;
    check_expiry(&mut tx, &request.expires_at).await?;
    Ok(Prepared::Commit(tx, Box::new(receipt)))
}

async fn check_custody(tx: &mut PgConnection, scope: &Scope) -> Result<(), Reply> {
    let owned: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_runtime_scope_assignments a
         JOIN game_durability_admission_runtime_guards g USING (scope_key, ownership_generation)
         WHERE a.scope_key = game_admin_session_assignment_key($1::text::uuid,$2::text::uuid,NULL,NULL)
           AND a.holder_node_id = $3::text::uuid AND a.holder_registration_revision = $4::text::numeric
           AND a.ownership_generation = $5::text::numeric AND a.state = 1 AND g.ready
           AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
         FOR SHARE OF a,g",
    )
    .bind(&scope.world).bind(&scope.channel)
    .bind(uuid_text(scope.registration.node_id().as_bytes()))
    .bind(scope.registration.registration_revision().to_string()).bind(scope.generation.to_string())
    .fetch_optional(tx).await.map_err(read_error)?;
    if owned != Some(true) {
        return Err(refused(E::AdmTargetUnavailable));
    }
    Ok(())
}

async fn check_expiry(tx: &mut PgConnection, expires: &str) -> Result<(), Reply> {
    let fresh = sqlx::query_scalar::<_, bool>("SELECT clock_timestamp() < $1::text::timestamptz")
        .bind(expires)
        .fetch_one(tx)
        .await
        .map_err(read_error)?;
    if !fresh {
        return Err(refused(E::AdmExpired));
    }
    Ok(())
}

const CURRENT_KICK_SESSIONS: &str =
    "SELECT s.game_session_id::text, s.current_generation::text
         FROM game_durability_admission_character_guards c
         JOIN game_durability_reconnect_sessions s ON s.game_session_id = c.holder_game_session_id
         JOIN game_durability_admission_account_guards a ON a.account_id = c.account_id
             AND a.holder_game_session_id = c.holder_game_session_id AND a.presence_character_id = c.character_id
         WHERE c.character_id = $1::text::uuid AND c.world_id = $2::text::uuid
           AND c.holder_game_session_id = s.game_session_id AND c.lease_generation = s.character_lease_generation
           AND c.account_id = s.account_id AND s.character_id = c.character_id AND s.world_id = c.world_id
           AND (s.runtime_scope_kind <> 1 OR s.runtime_scope_channel_id = $3::text::uuid)
           AND s.session_state = 2 AND s.current_transport_ref IS NOT NULL
           AND NOT s.security_revoked
           AND EXISTS (
               SELECT 1 FROM game_runtime_scope_assignments x
               JOIN game_durability_admission_runtime_guards g ON g.scope_key =
                    CASE WHEN s.runtime_scope_kind = 1 THEN x.scope_key ELSE
                         decode('02','hex') || uuid_send(s.runtime_scope_world_id)
                         || uuid_send(s.runtime_scope_instance_id) END
               WHERE x.scope_key = game_admin_session_assignment_key(
                   s.runtime_scope_world_id,s.runtime_scope_channel_id,s.runtime_scope_house_key,
                   s.runtime_scope_instance_id)
                 AND x.world_id = c.world_id AND x.state = 1 AND g.ready
                 AND x.ownership_generation = s.scope_ownership_generation
                 AND g.ownership_generation = x.ownership_generation
                 AND x.holder_node_id = $4::text::uuid AND x.holder_registration_revision = $5::text::numeric
               FOR SHARE OF x,g
           )
         LIMIT 2 FOR UPDATE OF s";

async fn resolve_kick(
    tx: &mut PgConnection,
    scope: &Scope,
    character: Option<&str>,
    params: KickParams,
    dry_run: bool,
) -> Result<(String, KickResult, Option<Preview>), Reply> {
    let character = character
        .filter(|id| super::uuid_bytes(id).is_some())
        .ok_or_else(|| refused(E::AdmInvalidParams))?;
    let candidates = sqlx::query_as(CURRENT_KICK_SESSIONS)
        .bind(character)
        .bind(&scope.world)
        .bind(&scope.channel)
        .bind(uuid_text(scope.registration.node_id().as_bytes()))
        .bind(scope.registration.registration_revision().to_string())
        .fetch_all(tx)
        .await
        .map_err(read_error)?;
    plan_kick(&candidates, params, dry_run)
}

fn plan_kick(
    candidates: &[(String, String)],
    params: KickParams,
    dry_run: bool,
) -> Result<(String, KickResult, Option<Preview>), Reply> {
    let (session, generation) = match candidates {
        [] => return Err(refused(E::AdmTargetNotFound)),
        [current] => current,
        _ => return Err(refused(E::AdmPreconditionFailed)),
    };
    if params.expected_session_generation.as_str() != generation
        || params
            .expected_game_session_id
            .as_ref()
            .is_none_or(|expected| expected.as_str() != session)
    {
        return Err(refused(E::AdmPreconditionFailed));
    }
    let preview_digest =
        digest(&("session_fence", session, generation)).map_err(|_| refused(E::AdmInternal))?;
    if !dry_run
        && params
            .preview_digest
            .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }
    let preview = dry_run.then(|| Preview {
        effects: vec![Effect {
            aggregate: "session_fence".into(),
            id: session.clone(),
            before_revision: Some(generation.clone()),
            after_revision: None,
        }],
        digest: preview_digest,
    });
    Ok((
        session.clone(),
        KickResult {
            fenced_session_generation: params.expected_session_generation,
        },
        preview,
    ))
}

async fn fence_kick(
    tx: &mut PgConnection,
    session: &str,
    result: &KickResult,
) -> Result<(), Reply> {
    let fenced = sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET security_revoked = true
         WHERE game_session_id = $1::text::uuid AND current_generation = $2::text::numeric
           AND session_state = 2 AND NOT security_revoked",
    )
    .bind(session)
    .bind(result.fenced_session_generation.as_str())
    .execute(tx)
    .await
    .map_err(write_error)?;
    if fenced.rows_affected() != 1 {
        return Err(refused(E::AdmPreconditionFailed));
    }
    Ok(())
}

async fn set_world_state(
    fence: AdmissionFence<'_, '_>,
    scope: &Scope,
    revision: &str,
    params: WorldStateParams,
    dry_run: bool,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let world = uuid_bytes(&scope.world)
        .and_then(|bytes| WorldId::decode(&bytes).ok())
        .ok_or(Reply::ReadFailed)?;
    let admission = fence
        .inspect(
            world,
            params.expected_revision.as_deref(),
            params.kick_sessions == Some(true),
        )
        .await
        .map_err(admission_error)?;
    let previous_revision = admission.previous_revision();
    let captured = admission.sessions();
    let result = NodeResult::WorldStateSet(WorldStateResult {
        previous_state: admission.previous_state(),
        state: params.state,
        sessions_kicked: captured.len() as u32,
    });
    let preview_digest = digest(&(&scope.world, previous_revision, params.state, captured))
        .map_err(|_| refused(E::AdmInternal))?;
    if dry_run {
        let mut effects = vec![Effect {
            aggregate: "world_admission".into(),
            id: scope.world.clone(),
            before_revision: previous_revision.map(str::to_owned),
            after_revision: None,
        }];
        if !captured.is_empty() {
            effects.push(Effect {
                aggregate: "world_session_fence".into(),
                id: scope.world.clone(),
                before_revision: None,
                after_revision: None,
            });
        }
        return Ok((
            result,
            Some(Preview {
                effects,
                digest: preview_digest,
            }),
        ));
    }
    if params
        .preview_digest
        .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }

    set_world_admission(admission, params.state, revision)
        .await
        .map_err(admission_error)?;
    Ok((result, None))
}

fn admission_error(error: AdmissionError) -> Reply {
    match error {
        AdmissionError::Read(error) => read_error(error),
        AdmissionError::InvalidStoredState => Reply::ReadFailed,
        AdmissionError::TooManySessions => refused(E::AdmLimitExceeded),
        AdmissionError::Write(error) => write_error(error),
        AdmissionError::RevisionMismatch | AdmissionError::ChangedSession => {
            refused(E::AdmPreconditionFailed)
        }
    }
}

async fn append_ledger(
    tx: &mut PgConnection,
    input: &NodeAdminRequest,
    result: &NodeResult,
) -> Result<(String, String), Reply> {
    let r = &input.request;
    let canonical = signed_bytes(r).map_err(|_| refused(E::AdmInvalidParams))?;
    let params_digest = digest(&r.params).map_err(|_| refused(E::AdmInvalidParams))?;
    let (ledger, completed_at): (String, String) = sqlx::query_as(
        r#"SELECT uuidv7()::text, to_char(clock_timestamp() AT TIME ZONE 'UTC',
                                      'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(write_error)?;
    sqlx::query(
        "INSERT INTO admin_command_ledger(
             ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
             canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
             started_at,finished_at,agent_id)
         VALUES($12::text::uuid,$1::text::uuid,$2::text::uuid,$3,$14,$4,$5,$6,$7,$8,$9,'succeeded',$10,
                transaction_timestamp(),$13::text::timestamptz,$11)",
    )
    .bind(&r.request_id)
    .bind(&r.admin_operation_id)
    .bind(&r.operation)
    .bind(params_digest)
    .bind(canonical)
    .bind(&r.signer_key_id)
    .bind(&r.actor.admin_id)
    .bind(format!("{:?}", r.risk_class))
    .bind(sqlx::types::Json(&r.target))
    .bind(if r.dry_run { json!([]) } else { json!([result]) })
    .bind(&input.agent_id)
    .bind(&ledger)
    .bind(&completed_at)
    .bind(i32::try_from(r.operation_version).map_err(|_| refused(E::AdmInvalidParams))?)
    .execute(tx)
    .await
    .map_err(write_error)?;
    Ok((ledger, completed_at))
}

fn refused(code: E) -> Reply {
    Reply::NotIssued { code }
}

fn busy(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if matches!(db.code().as_deref(), Some("55P03" | "40P01")))
}

fn read_error(error: sqlx::Error) -> Reply {
    if busy(&error) {
        refused(E::AdmBusy)
    } else {
        Reply::ReadFailed
    }
}

fn write_error(error: sqlx::Error) -> Reply {
    if busy(&error) {
        refused(E::AdmBusy)
    } else if matches!(&error, sqlx::Error::Database(db) if db.code().as_deref() == Some("23505")) {
        refused(E::AdmIdempotencyConflict)
    } else {
        refused(E::AdmTargetUnavailable)
    }
}

#[cfg(test)]
#[test]
fn peer_must_be_the_distinct_nonroot_agent() {
    assert!(peer_allowed(10, 11, 11));
    assert!(!peer_allowed(10, 11, 10));
    assert!(!peer_allowed(10, 11, 12));
    assert!(!peer_allowed(10, 0, 0));
    assert!(!peer_allowed(10, 10, 10));
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::WireError;

    const LOGGED_OUT: &str = "019a5620-0000-7000-8000-000000000032";
    const CURRENT: &str = "019a5620-0000-7000-8000-000000000033";

    fn params(session: Option<&str>) -> serde_json::Result<KickParams> {
        serde_json::from_value(json!({
            "expected_game_session_id": session,
            "expected_session_generation": "1",
        }))
    }

    #[test]
    fn v1_generation_only_kick_refuses_replacement_login() -> Result<(), WireError> {
        // Logout leaves a terminal row with the same generation. The query filters
        // that row out and joins the admission holder before checking the selector.
        assert!(CURRENT_KICK_SESSIONS.contains("s.game_session_id = c.holder_game_session_id"));
        assert!(CURRENT_KICK_SESSIONS.contains("s.session_state = 2"));
        let candidates = [(CURRENT.into(), "1".into())];
        assert!(matches!(
            plan_kick(&candidates, params(None)?, false),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        assert!(matches!(
            plan_kick(&candidates, params(Some(LOGGED_OUT))?, false),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        assert!(matches!(
            plan_kick(&[], params(None)?, false),
            Err(Reply::NotIssued {
                code: E::AdmTargetNotFound
            })
        ));
        assert!(matches!(
            plan_kick(
                &[
                    (CURRENT.into(), "1".into()),
                    (LOGGED_OUT.into(), "1".into())
                ],
                params(None)?,
                false
            ),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        Ok(())
    }

    #[test]
    fn postgres_kick_relogin_and_preview() -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{Harness, configured_admin, runtime};
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || -> Result<(), String> {
                runtime().map_err(|e| e.to_string())?.block_on(async {
                    let harness = Harness::create(admin, "admin_kick", false)
                        .await
                        .map_err(|e| e.to_string())?;
                    let result = kick_relogin(&harness).await.map_err(|e| e.to_string());
                    harness.cleanup().await.map_err(|e| e.to_string())?;
                    result
                })
            })?
            .join()
            .map_err(|_| "kick test thread failed")??;
        Ok(())
    }

    async fn kick_relogin(
        harness: &crate::bestiary_postgres_harness::Harness,
    ) -> Result<(), WireError> {
        use crate::bestiary_postgres_harness::{CHANNEL, CHARACTER, SESSION, WORLD, id};
        let scope = Scope {
            world: uuid_text(&id(WORLD)),
            channel: uuid_text(&id(CHANNEL)),
            registration: harness.node.fact(),
            generation: 1,
        };
        let character = uuid_text(&id(CHARACTER));
        let logged_out = uuid_text(&id(SESSION));
        let mut connection = harness.pool.acquire().await?;
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/vectors/phase-2/player.kick-valid.json"
        ))?;
        let mut request: oteryn_admin_contracts::Request =
            serde_json::from_value(fixture["request"].clone())?;
        request.target.world_id = Some(scope.world.clone());
        request.target.character_id = Some(character);
        request.expires_at = sqlx::query_scalar(
            r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '1 minute', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
        ).fetch_one(&mut *connection).await?;
        request.operation_version = 2;
        request.params =
            json!({"expected_session_generation":"1","expected_game_session_id":CURRENT});
        let input = |request| {
            Validated::new(
                &scope,
                NodeAdminRequest {
                    agent_id: "kick-test".into(),
                    request,
                },
            )
            .map_err(|error| format!("{error:?}"))
        };

        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL
                     WHERE game_session_id=$1::text::uuid")
            .bind(&logged_out).execute(&mut *connection).await?;
        assert!(matches!(
            prepare(&mut connection, &scope, input(request.clone())?).await,
            Err(Reply::NotIssued {
                code: E::AdmTargetNotFound
            })
        ));
        sqlx::query("INSERT INTO game_durability_reconnect_sessions (
                        game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                        character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
                     SELECT $2::text::uuid,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                        2,scope_ownership_generation,1,decode(repeat('09',16),'hex'),2
                     FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;
        sqlx::query("UPDATE game_durability_admission_account_guards SET holder_game_session_id=$2::text::uuid
                     WHERE holder_game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;
        sqlx::query("UPDATE game_durability_admission_character_guards SET holder_game_session_id=$2::text::uuid,lease_generation=2
                     WHERE holder_game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;

        let mut stale = request.clone();
        stale.operation_version = 1;
        stale.params = json!({"expected_session_generation":"1"});
        assert!(matches!(
            Validated::new(
                &scope,
                NodeAdminRequest {
                    agent_id: "kick-test".into(),
                    request: stale
                }
            ),
            Err(E::AdmPreconditionFailed)
        ));

        {
            let mut preview = request.clone();
            preview.dry_run = true;
            let Prepared::Replied(Reply::KickPreview { preview, .. }) =
                prepare(&mut connection, &scope, input(preview)?)
                    .await
                    .map_err(|e| format!("{e:?}"))?
            else {
                return Err("expected kick preview".into());
            };
            assert_eq!(preview.effects[0].id, CURRENT);
            assert!(!sqlx::query_scalar::<_, bool>("SELECT security_revoked FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
                .bind(CURRENT).fetch_one(&mut *connection).await?);
        }

        let Prepared::Commit(tx, _) = prepare(&mut connection, &scope, input(request)?)
            .await
            .map_err(|e| format!("{e:?}"))?
        else {
            return Err("expected a durable kick".into());
        };
        tx.commit().await?;
        let fenced: Vec<String> = sqlx::query_scalar(
            "SELECT game_session_id::text FROM game_durability_reconnect_sessions WHERE security_revoked",
        ).fetch_all(&mut *connection).await?;
        assert_eq!(fenced, [CURRENT]);
        Ok(())
    }

    #[test]
    fn v2_kick_preview_binds_current_session() -> Result<(), WireError> {
        let candidates = [(CURRENT.into(), "1".into())];
        {
            let session = Some(CURRENT);
            let selector = params(session)?;
            let (_, _, preview) =
                plan_kick(&candidates, selector, true).map_err(|e| format!("{e:?}"))?;
            let preview = preview.ok_or("missing kick preview")?;
            assert_eq!(preview.effects.len(), 1);
            assert_eq!(preview.effects[0].id, CURRENT);
            assert_eq!(preview.effects[0].before_revision.as_deref(), Some("1"));
            let mut selector = params(session)?;
            selector.preview_digest = Some(preview.digest);
            assert!(plan_kick(&candidates, selector, false).is_ok());
        }
        let (_, _, old_plan) = plan_kick(
            &[(LOGGED_OUT.into(), "1".into())],
            params(Some(LOGGED_OUT))?,
            true,
        )
        .map_err(|e| format!("{e:?}"))?;
        let mut selector = params(Some(CURRENT))?;
        selector.preview_digest = Some(old_plan.ok_or("missing initial kick preview")?.digest);
        assert!(matches!(
            plan_kick(&candidates, selector, false),
            Err(Reply::NotIssued {
                code: E::AdmPreviewStale
            })
        ));
        Ok(())
    }
}
//! Private ADM-01 endpoint. Database-backed handlers commit their receipts and
//! append-only ledger in the same transaction as the authoritative change.
use super::{
    config::AdminConfig,
    secure_file::{effective_uid, open_read_directory},
    uuid_text,
};
use crate::durability::runtime_scope_assignment::NodeRegistrationFact;
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use oteryn_admin_contracts::{
    Effect, ErrorCode as E, KickParams, KickResult, NODE_ADMIN_MAX_FRAME, NodeAdminReply as Reply,
    NodeAdminRequest, NodeCommand, NodeReceipt, NodeResult, Operation, Preview, WorldState,
    WorldStateParams, WorldStateResult, digest, node_command_binding, parse_json, signed_bytes,
};
use oteryn_foundation::CancellationToken;
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, PgTransaction};
use std::{
    io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    time::timeout,
};

mod character_rescue;

pub use character_rescue::{RescuePlacementMap, execute_character_rescue};

pub(super) mod gpo_3;

const FRAME_TIMEOUT: Duration = Duration::from_secs(1);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Scope {
    pub world: String,
    pub channel: String,
    pub registration: NodeRegistrationFact,
    pub generation: u64,
}

struct Socket {
    listener: UnixListener,
    path: PathBuf,
    _lock: std::fs::File,
}

impl Socket {
    async fn bind(config: &AdminConfig) -> io::Result<Self> {
        let parent = config
            .socket_path
            .parent()
            .ok_or(io::ErrorKind::InvalidInput)?;
        let uid = effective_uid();
        let directory =
            open_read_directory(parent, uid).map_err(|_| io::ErrorKind::PermissionDenied)?;
        let metadata = rustix::fs::fstat(&directory)?;
        if metadata.st_uid != uid
            || metadata.st_mode & 0o007 != 0
            || !peer_allowed(uid, config.agent_uid, config.agent_uid)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut lock_path = config.socket_path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = std::fs::File::from(rustix::fs::open(
            Path::new(&lock_path),
            rustix::fs::OFlags::RDWR
                | rustix::fs::OFlags::CREATE
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::CLOEXEC,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )?);
        lock.try_lock().map_err(io::Error::from)?;
        match std::fs::symlink_metadata(&config.socket_path) {
            Ok(entry) if entry.uid() == uid && entry.file_type().is_socket() => {
                match timeout(FRAME_TIMEOUT, UnixStream::connect(&config.socket_path)).await {
                    Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        std::fs::remove_file(&config.socket_path)?;
                    }
                    _ => return Err(io::ErrorKind::AddrInUse.into()),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
        }
        let socket = Self {
            listener: UnixListener::bind(&config.socket_path)?,
            path: config.socket_path.clone(),
            _lock: lock,
        };
        // The provisioned directory grants traversal. The kernel peer UID
        // below is the authorization boundary and is checked before parsing.
        std::fs::set_permissions(&socket.path, std::fs::Permissions::from_mode(0o666))?;
        Ok(socket)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn peer_allowed(node_uid: u32, agent_uid: u32, peer: u32) -> bool {
    peer != 0 && peer != node_uid && peer == agent_uid
}

pub(super) async fn serve(
    config: Option<&AdminConfig>,
    root: &DurabilityRoot,
    scope: Scope,
    rescue_map: RescuePlacementMap<'_>,
    stop: &CancellationToken,
) -> io::Result<()> {
    let Some(config) = config else {
        stop.cancelled().await;
        return Ok(());
    };
    let socket = Socket::bind(config).await?;
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return Ok(()),
            accepted = socket.listener.accept() => accepted,
        };
        let (mut stream, _) = match accepted {
            Ok(connection) => connection,
            Err(error) => {
                super::serve::event(&format!(
                    "event=channel_runtime state=admin_socket_accept_retry reason={:?}",
                    error.kind()
                ));
                tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    () = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
                continue;
            }
        };
        if !stream
            .peer_cred()
            .is_ok_and(|peer| peer_allowed(effective_uid(), config.agent_uid, peer.uid()))
        {
            continue;
        }
        let Ok(Ok(request)) = timeout(FRAME_TIMEOUT, read_request(&mut stream)).await else {
            continue;
        };
        // After issuance the operation runs to its own bounded conclusion even
        // if the client closes the socket. A retry consults the durable receipt.
        let reply = timeout(COMMAND_TIMEOUT, async {
            match Operation::parse(&request.request.operation) {
                Some(Operation::CharacterRescueTeleport) => {
                    execute_character_rescue(root, &rescue_map, request).await
                }
                _ => execute(root, &scope, request).await,
            }
        })
        .await
        .unwrap_or(Reply::IssuedUnknown);
        if let Ok(bytes) = serde_json::to_vec(&reply)
            && let Ok(length) = u32::try_from(bytes.len())
            && bytes.len() <= NODE_ADMIN_MAX_FRAME
        {
            let _ = timeout(FRAME_TIMEOUT, async {
                stream.write_u32(length).await?;
                stream.write_all(&bytes).await
            })
            .await;
        }
    }
}

async fn read_request(stream: &mut UnixStream) -> io::Result<NodeAdminRequest> {
    let length = stream.read_u32().await? as usize;
    if length > NODE_ADMIN_MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await?;
    parse_json(&bytes)
        .and_then(serde_json::from_value)
        .map_err(|_| io::ErrorKind::InvalidData.into())
}

struct Validated {
    envelope: NodeAdminRequest,
    command: NodeCommand,
    binding: String,
}

impl Validated {
    fn new(scope: &Scope, envelope: NodeAdminRequest) -> Result<Self, E> {
        let request = &envelope.request;
        let command = NodeCommand::decode(request)?;
        let node = uuid_text(scope.registration.node_id().as_bytes());
        let op = Operation::parse(&request.operation).ok_or(E::AdmUnknownOperation)?;
        if !oteryn_admin_contracts::ACTIVE_NODE_OPERATIONS.contains(&op) {
            return Err(E::AdmUnknownOperation);
        }
        if request.target.world_id.as_deref() != Some(scope.world.as_str())
            || request
                .target
                .node_id
                .as_ref()
                .is_some_and(|id| *id != node)
        {
            return Err(E::AdmTargetNotFound);
        }
        if request.risk_class < op.minimum() {
            return Err(E::AdmPreconditionFailed);
        }
        if let NodeCommand::CharacterSessionDisconnect(params) = &command {
            gpo_3::validate(scope, request, params)?;
        } else if request.target.account_ref.is_some()
            || (op != Operation::PlayerKick && request.target.character_id.is_some())
        {
            return Err(E::AdmInvalidParams);
        }
        if op == Operation::PlayerKick && request.operation_version != 2 {
            return Err(E::AdmPreconditionFailed);
        }
        let binding = node_command_binding(request).map_err(|_| E::AdmInvalidParams)?;
        Ok(Self {
            envelope,
            command,
            binding,
        })
    }
}

async fn execute(root: &DurabilityRoot, scope: &Scope, envelope: NodeAdminRequest) -> Reply {
    if envelope.request.operation == Operation::CharacterSessionDisconnect.name() {
        return gpo_3::execute_on_route(root, scope, envelope).await;
    }
    let input = match Validated::new(scope, envelope) {
        Ok(input) => input,
        Err(code) => return Reply::NotIssued { code },
    };
    let mut holder = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Reply::NotIssued { code: E::AdmBusy },
        CheckoutOutcome::Failed(error) => {
            return refused(match error {
                DurabilityError::RootTaskFailed => E::AdmTargetUnavailable,
                _ => E::AdmInternal,
            });
        }
    };
    match prepare(&mut holder, scope, input).await {
        Ok(Prepared::Replied(reply)) => reply,
        Ok(Prepared::Commit(tx, receipt)) => match tx.commit().await {
            Ok(()) => Reply::Completed { receipt },
            Err(_) => Reply::IssuedUnknown,
        },
        Err(reply) => reply,
    }
}

enum Prepared<'a> {
    Replied(Reply),
    Commit(PgTransaction<'a>, Box<NodeReceipt>),
}

async fn prepare<'a>(
    holder: &'a mut PgConnection,
    scope: &Scope,
    input: Validated,
) -> Result<Prepared<'a>, Reply> {
    let request = &input.envelope.request;
    let mut tx = holder.begin().await.map_err(read_error)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms';")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    // Serialize both replay and conflicting world/character work. The
    // transaction-scoped lock is released on commit, refusal or cancellation.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{}", scope.world))
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
    if !locked {
        return Err(refused(E::AdmBusy));
    }
    let retained: Vec<(String, Value)> = sqlx::query_as(
        "SELECT binding,receipt FROM admin_node_receipts
         WHERE operation_id = $1::text::uuid OR request_id = $2::text::uuid LIMIT 2",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(read_error)?;
    if let [(binding, receipt)] = retained.as_slice() {
        let receipt: NodeReceipt =
            serde_json::from_value(receipt.clone()).map_err(|_| Reply::ReadFailed)?;
        return if binding == &input.binding
            && receipt.operation_id == request.admin_operation_id
            && receipt.request_id == request.request_id
        {
            Ok(Prepared::Replied(Reply::Completed {
                receipt: Box::new(receipt),
            }))
        } else {
            Err(refused(E::AdmIdempotencyConflict))
        };
    }
    if !retained.is_empty() {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_command_claims
                       WHERE operation_id=$1::text::uuid OR request_id=$2::text::uuid)",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if claimed {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    // Match the admission relation ordering. A join, transfer, reconnect or
    // logout cannot cross this boundary between selection and the effect.
    sqlx::query(
        "LOCK TABLE game_durability_admission_account_guards, game_durability_admission_character_guards,
                    game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut *tx)
    .await
    .map_err(read_error)?;
    check_custody(&mut tx, scope).await?;
    check_expiry(&mut tx, &request.expires_at).await?;
    let (result, preview) = match input.command {
        NodeCommand::PlayerKick(params) => {
            let (session, result, preview) = resolve_kick(
                &mut tx,
                scope,
                request.target.character_id.as_deref(),
                params,
                request.dry_run,
            )
            .await?;
            if let Some(preview) = preview {
                check_expiry(&mut tx, &request.expires_at).await?;
                tx.rollback().await.map_err(read_error)?;
                return Ok(Prepared::Replied(Reply::KickPreview { result, preview }));
            }
            fence_kick(&mut tx, &session, &result).await?;
            (NodeResult::PlayerKick(result), None)
        }
        NodeCommand::WorldStateSet(params) => {
            set_world_state(
                &mut tx,
                scope,
                &request.admin_operation_id,
                params,
                request.dry_run,
            )
            .await?
        }
        _ => return Err(refused(E::AdmUnknownOperation)),
    };

    let (ledger_id, completed_at) = append_ledger(&mut tx, &input.envelope, &result).await?;
    let receipt = NodeReceipt {
        ledger_id,
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at,
        preview,
        result,
    };
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
         VALUES($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(&receipt.operation_id)
    .bind(&receipt.request_id)
    .bind(input.binding)
    .bind(sqlx::types::Json(&receipt))
    .execute(&mut *tx)
    .await
    .map_err(write_error)?;
    check_expiry(&mut tx, &request.expires_at).await?;
    Ok(Prepared::Commit(tx, Box::new(receipt)))
}

async fn check_custody(tx: &mut PgConnection, scope: &Scope) -> Result<(), Reply> {
    let owned: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_runtime_scope_assignments a
         JOIN game_durability_admission_runtime_guards g USING (scope_key, ownership_generation)
         WHERE a.scope_key = game_admin_session_assignment_key($1::text::uuid,$2::text::uuid,NULL,NULL)
           AND a.holder_node_id = $3::text::uuid AND a.holder_registration_revision = $4::text::numeric
           AND a.ownership_generation = $5::text::numeric AND a.state = 1 AND g.ready
           AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
         FOR SHARE OF a,g",
    )
    .bind(&scope.world).bind(&scope.channel)
    .bind(uuid_text(scope.registration.node_id().as_bytes()))
    .bind(scope.registration.registration_revision().to_string()).bind(scope.generation.to_string())
    .fetch_optional(tx).await.map_err(read_error)?;
    if owned != Some(true) {
        return Err(refused(E::AdmTargetUnavailable));
    }
    Ok(())
}

async fn check_expiry(tx: &mut PgConnection, expires: &str) -> Result<(), Reply> {
    let fresh = sqlx::query_scalar::<_, bool>("SELECT clock_timestamp() < $1::text::timestamptz")
        .bind(expires)
        .fetch_one(tx)
        .await
        .map_err(read_error)?;
    if !fresh {
        return Err(refused(E::AdmExpired));
    }
    Ok(())
}

const CURRENT_KICK_SESSIONS: &str =
    "SELECT s.game_session_id::text, s.current_generation::text
         FROM game_durability_admission_character_guards c
         JOIN game_durability_reconnect_sessions s ON s.game_session_id = c.holder_game_session_id
         JOIN game_durability_admission_account_guards a ON a.account_id = c.account_id
             AND a.holder_game_session_id = c.holder_game_session_id AND a.presence_character_id = c.character_id
         WHERE c.character_id = $1::text::uuid AND c.world_id = $2::text::uuid
           AND c.holder_game_session_id = s.game_session_id AND c.lease_generation = s.character_lease_generation
           AND c.account_id = s.account_id AND s.character_id = c.character_id AND s.world_id = c.world_id
           AND (s.runtime_scope_kind <> 1 OR s.runtime_scope_channel_id = $3::text::uuid)
           AND s.session_state = 2 AND s.current_transport_ref IS NOT NULL
           AND NOT s.security_revoked
           AND EXISTS (
               SELECT 1 FROM game_runtime_scope_assignments x
               JOIN game_durability_admission_runtime_guards g ON g.scope_key =
                    CASE WHEN s.runtime_scope_kind = 1 THEN x.scope_key ELSE
                         decode('02','hex') || uuid_send(s.runtime_scope_world_id)
                         || uuid_send(s.runtime_scope_instance_id) END
               WHERE x.scope_key = game_admin_session_assignment_key(
                   s.runtime_scope_world_id,s.runtime_scope_channel_id,s.runtime_scope_house_key,
                   s.runtime_scope_instance_id)
                 AND x.world_id = c.world_id AND x.state = 1 AND g.ready
                 AND x.ownership_generation = s.scope_ownership_generation
                 AND g.ownership_generation = x.ownership_generation
                 AND x.holder_node_id = $4::text::uuid AND x.holder_registration_revision = $5::text::numeric
               FOR SHARE OF x,g
           )
         LIMIT 2 FOR UPDATE OF s";

async fn resolve_kick(
    tx: &mut PgConnection,
    scope: &Scope,
    character: Option<&str>,
    params: KickParams,
    dry_run: bool,
) -> Result<(String, KickResult, Option<Preview>), Reply> {
    let character = character
        .filter(|id| super::uuid_bytes(id).is_some())
        .ok_or_else(|| refused(E::AdmInvalidParams))?;
    let candidates = sqlx::query_as(CURRENT_KICK_SESSIONS)
        .bind(character)
        .bind(&scope.world)
        .bind(&scope.channel)
        .bind(uuid_text(scope.registration.node_id().as_bytes()))
        .bind(scope.registration.registration_revision().to_string())
        .fetch_all(tx)
        .await
        .map_err(read_error)?;
    plan_kick(&candidates, params, dry_run)
}

fn plan_kick(
    candidates: &[(String, String)],
    params: KickParams,
    dry_run: bool,
) -> Result<(String, KickResult, Option<Preview>), Reply> {
    let (session, generation) = match candidates {
        [] => return Err(refused(E::AdmTargetNotFound)),
        [current] => current,
        _ => return Err(refused(E::AdmPreconditionFailed)),
    };
    if params.expected_session_generation.as_str() != generation
        || params
            .expected_game_session_id
            .as_ref()
            .is_none_or(|expected| expected.as_str() != session)
    {
        return Err(refused(E::AdmPreconditionFailed));
    }
    let preview_digest =
        digest(&("session_fence", session, generation)).map_err(|_| refused(E::AdmInternal))?;
    if !dry_run
        && params
            .preview_digest
            .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }
    let preview = dry_run.then(|| Preview {
        effects: vec![Effect {
            aggregate: "session_fence".into(),
            id: session.clone(),
            before_revision: Some(generation.clone()),
            after_revision: None,
        }],
        digest: preview_digest,
    });
    Ok((
        session.clone(),
        KickResult {
            fenced_session_generation: params.expected_session_generation,
        },
        preview,
    ))
}

async fn fence_kick(
    tx: &mut PgConnection,
    session: &str,
    result: &KickResult,
) -> Result<(), Reply> {
    let fenced = sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET security_revoked = true
         WHERE game_session_id = $1::text::uuid AND current_generation = $2::text::numeric
           AND session_state = 2 AND NOT security_revoked",
    )
    .bind(session)
    .bind(result.fenced_session_generation.as_str())
    .execute(tx)
    .await
    .map_err(write_error)?;
    if fenced.rows_affected() != 1 {
        return Err(refused(E::AdmPreconditionFailed));
    }
    Ok(())
}

async fn set_world_state(
    tx: &mut PgConnection,
    scope: &Scope,
    revision: &str,
    params: WorldStateParams,
    dry_run: bool,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let previous: Option<(String, String)> = sqlx::query_as(
        "SELECT state,revision::text FROM admin_world_admission WHERE world_id = $1::text::uuid",
    )
    .bind(&scope.world)
    .fetch_optional(&mut *tx)
    .await
    .map_err(read_error)?;
    let previous_revision = previous.as_ref().map(|(_, rev)| rev.as_str());
    if let Some(expected) = params.expected_revision.as_deref()
        && previous_revision.unwrap_or("0") != expected
    {
        return Err(refused(E::AdmPreconditionFailed));
    }
    let previous_state = previous
        .as_ref()
        .map_or(Ok(WorldState::Open), |(state, _)| {
            serde_json::from_value(Value::String(state.clone())).map_err(|_| Reply::ReadFailed)
        })?;
    let captured: Vec<(String, String)> = if params.kick_sessions == Some(true) {
        sqlx::query_as(
            "SELECT r.game_session_id::text,r.current_generation::text
             FROM game_durability_admission_character_guards c
             JOIN game_durability_reconnect_sessions r ON r.game_session_id = c.holder_game_session_id
             JOIN game_durability_admission_account_guards a ON a.account_id = c.account_id
               AND a.holder_game_session_id = c.holder_game_session_id AND a.presence_character_id = c.character_id
             WHERE c.world_id = $1::text::uuid AND r.world_id = c.world_id
               AND r.character_id = c.character_id AND r.account_id = c.account_id
               AND r.character_lease_generation = c.lease_generation
               AND r.session_state IN (1,2) AND NOT r.security_revoked
             ORDER BY r.game_session_id LIMIT 1025",
        )
        .bind(&scope.world).fetch_all(&mut *tx).await.map_err(read_error)?
    } else {
        Vec::new()
    };
    if captured.len() > 1024 {
        return Err(refused(E::AdmLimitExceeded));
    }
    let result = NodeResult::WorldStateSet(WorldStateResult {
        previous_state,
        state: params.state,
        sessions_kicked: captured.len() as u32,
    });
    let preview_digest = digest(&(&scope.world, previous_revision, params.state, &captured))
        .map_err(|_| refused(E::AdmInternal))?;
    if dry_run {
        let mut effects = vec![Effect {
            aggregate: "world_admission".into(),
            id: scope.world.clone(),
            before_revision: previous_revision.map(str::to_owned),
            after_revision: None,
        }];
        if !captured.is_empty() {
            effects.push(Effect {
                aggregate: "world_session_fence".into(),
                id: scope.world.clone(),
                before_revision: None,
                after_revision: None,
            });
        }
        return Ok((
            result,
            Some(Preview {
                effects,
                digest: preview_digest,
            }),
        ));
    }
    if params
        .preview_digest
        .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }

    let state = serde_json::to_value(params.state).map_err(|_| refused(E::AdmInternal))?;
    sqlx::query(
        "INSERT INTO admin_world_admission(world_id,state,revision) VALUES($1::text::uuid,$2,$3::text::uuid)
         ON CONFLICT(world_id) DO UPDATE SET state = EXCLUDED.state, revision = EXCLUDED.revision",
    )
    .bind(&scope.world).bind(state.as_str()).bind(revision)
    .execute(&mut *tx).await.map_err(write_error)?;
    if !captured.is_empty() {
        let sessions: Vec<_> = captured.into_iter().map(|(id, _)| id).collect();
        let changed = sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET security_revoked = true
             WHERE game_session_id = ANY($1::text[]::uuid[])",
        )
        .bind(&sessions)
        .execute(&mut *tx)
        .await
        .map_err(write_error)?;
        if changed.rows_affected() != sessions.len() as u64 {
            return Err(refused(E::AdmPreconditionFailed));
        }
    }
    Ok((result, None))
}

async fn append_ledger(
    tx: &mut PgConnection,
    input: &NodeAdminRequest,
    result: &NodeResult,
) -> Result<(String, String), Reply> {
    let r = &input.request;
    let canonical = signed_bytes(r).map_err(|_| refused(E::AdmInvalidParams))?;
    let params_digest = digest(&r.params).map_err(|_| refused(E::AdmInvalidParams))?;
    let (ledger, completed_at): (String, String) = sqlx::query_as(
        r#"SELECT uuidv7()::text, to_char(clock_timestamp() AT TIME ZONE 'UTC',
                                      'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(write_error)?;
    sqlx::query(
        "INSERT INTO admin_command_ledger(
             ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
             canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
             started_at,finished_at,agent_id)
         VALUES($12::text::uuid,$1::text::uuid,$2::text::uuid,$3,$14,$4,$5,$6,$7,$8,$9,'succeeded',$10,
                transaction_timestamp(),$13::text::timestamptz,$11)",
    )
    .bind(&r.request_id)
    .bind(&r.admin_operation_id)
    .bind(&r.operation)
    .bind(params_digest)
    .bind(canonical)
    .bind(&r.signer_key_id)
    .bind(&r.actor.admin_id)
    .bind(format!("{:?}", r.risk_class))
    .bind(sqlx::types::Json(&r.target))
    .bind(if r.dry_run { json!([]) } else { json!([result]) })
    .bind(&input.agent_id)
    .bind(&ledger)
    .bind(&completed_at)
    .bind(i32::try_from(r.operation_version).map_err(|_| refused(E::AdmInvalidParams))?)
    .execute(tx)
    .await
    .map_err(write_error)?;
    Ok((ledger, completed_at))
}

fn refused(code: E) -> Reply {
    Reply::NotIssued { code }
}

fn busy(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if matches!(db.code().as_deref(), Some("55P03" | "40P01")))
}

fn read_error(error: sqlx::Error) -> Reply {
    if busy(&error) {
        refused(E::AdmBusy)
    } else {
        Reply::ReadFailed
    }
}

fn write_error(error: sqlx::Error) -> Reply {
    if busy(&error) {
        refused(E::AdmBusy)
    } else if matches!(&error, sqlx::Error::Database(db) if db.code().as_deref() == Some("23505")) {
        refused(E::AdmIdempotencyConflict)
    } else {
        refused(E::AdmTargetUnavailable)
    }
}

#[cfg(test)]
#[test]
fn peer_must_be_the_distinct_nonroot_agent() {
    assert!(peer_allowed(10, 11, 11));
    assert!(!peer_allowed(10, 11, 10));
    assert!(!peer_allowed(10, 11, 12));
    assert!(!peer_allowed(10, 0, 0));
    assert!(!peer_allowed(10, 10, 10));
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::WireError;

    const LOGGED_OUT: &str = "019a5620-0000-7000-8000-000000000032";
    const CURRENT: &str = "019a5620-0000-7000-8000-000000000033";

    fn params(session: Option<&str>) -> serde_json::Result<KickParams> {
        serde_json::from_value(json!({
            "expected_game_session_id": session,
            "expected_session_generation": "1",
        }))
    }

    #[test]
    fn v1_generation_only_kick_refuses_replacement_login() -> Result<(), WireError> {
        // Logout leaves a terminal row with the same generation. The query filters
        // that row out and joins the admission holder before checking the selector.
        assert!(CURRENT_KICK_SESSIONS.contains("s.game_session_id = c.holder_game_session_id"));
        assert!(CURRENT_KICK_SESSIONS.contains("s.session_state = 2"));
        let candidates = [(CURRENT.into(), "1".into())];
        assert!(matches!(
            plan_kick(&candidates, params(None)?, false),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        assert!(matches!(
            plan_kick(&candidates, params(Some(LOGGED_OUT))?, false),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        assert!(matches!(
            plan_kick(&[], params(None)?, false),
            Err(Reply::NotIssued {
                code: E::AdmTargetNotFound
            })
        ));
        assert!(matches!(
            plan_kick(
                &[
                    (CURRENT.into(), "1".into()),
                    (LOGGED_OUT.into(), "1".into())
                ],
                params(None)?,
                false
            ),
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed
            })
        ));
        Ok(())
    }

    #[test]
    fn postgres_kick_relogin_and_preview() -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{Harness, configured_admin, runtime};
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || -> Result<(), String> {
                runtime().map_err(|e| e.to_string())?.block_on(async {
                    let harness = Harness::create(admin, "admin_kick", false)
                        .await
                        .map_err(|e| e.to_string())?;
                    let result = kick_relogin(&harness).await.map_err(|e| e.to_string());
                    harness.cleanup().await.map_err(|e| e.to_string())?;
                    result
                })
            })?
            .join()
            .map_err(|_| "kick test thread failed")??;
        Ok(())
    }

    async fn kick_relogin(
        harness: &crate::bestiary_postgres_harness::Harness,
    ) -> Result<(), WireError> {
        use crate::bestiary_postgres_harness::{CHANNEL, CHARACTER, SESSION, WORLD, id};
        let scope = Scope {
            world: uuid_text(&id(WORLD)),
            channel: uuid_text(&id(CHANNEL)),
            registration: harness.node.fact(),
            generation: 1,
            staff_rename_recovery: None,
        };
        let character = uuid_text(&id(CHARACTER));
        let logged_out = uuid_text(&id(SESSION));
        let mut connection = harness.pool.acquire().await?;
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/vectors/phase-2/player.kick-valid.json"
        ))?;
        let mut request: oteryn_admin_contracts::Request =
            serde_json::from_value(fixture["request"].clone())?;
        request.target.world_id = Some(scope.world.clone());
        request.target.character_id = Some(character);
        request.expires_at = sqlx::query_scalar(
            r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '1 minute', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
        ).fetch_one(&mut *connection).await?;
        request.operation_version = 2;
        request.params =
            json!({"expected_session_generation":"1","expected_game_session_id":CURRENT});
        let input = |request| {
            Validated::new(
                &scope,
                NodeAdminRequest {
                    agent_id: "kick-test".into(),
                    request,
                },
            )
            .map_err(|error| format!("{error:?}"))
        };

        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL
                     WHERE game_session_id=$1::text::uuid")
            .bind(&logged_out).execute(&mut *connection).await?;
        assert!(matches!(
            prepare(&mut connection, &scope, input(request.clone())?).await,
            Err(Reply::NotIssued {
                code: E::AdmTargetNotFound
            })
        ));
        sqlx::query("INSERT INTO game_durability_reconnect_sessions (
                        game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                        character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
                     SELECT $2::text::uuid,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                        2,scope_ownership_generation,1,decode(repeat('09',16),'hex'),2
                     FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;
        sqlx::query("UPDATE game_durability_admission_account_guards SET holder_game_session_id=$2::text::uuid
                     WHERE holder_game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;
        sqlx::query("UPDATE game_durability_admission_character_guards SET holder_game_session_id=$2::text::uuid,lease_generation=2
                     WHERE holder_game_session_id=$1::text::uuid")
            .bind(&logged_out).bind(CURRENT).execute(&mut *connection).await?;

        let mut stale = request.clone();
        stale.operation_version = 1;
        stale.params = json!({"expected_session_generation":"1"});
        assert!(matches!(
            Validated::new(
                &scope,
                NodeAdminRequest {
                    agent_id: "kick-test".into(),
                    request: stale
                }
            ),
            Err(E::AdmPreconditionFailed)
        ));

        {
            let mut preview = request.clone();
            preview.dry_run = true;
            let Prepared::Replied(Reply::KickPreview { preview, .. }) =
                prepare(&mut connection, &scope, input(preview)?)
                    .await
                    .map_err(|e| format!("{e:?}"))?
            else {
                return Err("expected kick preview".into());
            };
            assert_eq!(preview.effects[0].id, CURRENT);
            assert!(!sqlx::query_scalar::<_, bool>("SELECT security_revoked FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
                .bind(CURRENT).fetch_one(&mut *connection).await?);
        }

        let Prepared::Commit(tx, _) = prepare(&mut connection, &scope, input(request)?)
            .await
            .map_err(|e| format!("{e:?}"))?
        else {
            return Err("expected a durable kick".into());
        };
        tx.commit().await?;
        let fenced: Vec<String> = sqlx::query_scalar(
            "SELECT game_session_id::text FROM game_durability_reconnect_sessions WHERE security_revoked",
        ).fetch_all(&mut *connection).await?;
        assert_eq!(fenced, [CURRENT]);
        Ok(())
    }

    #[test]
    fn v2_kick_preview_binds_current_session() -> Result<(), WireError> {
        let candidates = [(CURRENT.into(), "1".into())];
        {
            let session = Some(CURRENT);
            let selector = params(session)?;
            let (_, _, preview) =
                plan_kick(&candidates, selector, true).map_err(|e| format!("{e:?}"))?;
            let preview = preview.ok_or("missing kick preview")?;
            assert_eq!(preview.effects.len(), 1);
            assert_eq!(preview.effects[0].id, CURRENT);
            assert_eq!(preview.effects[0].before_revision.as_deref(), Some("1"));
            let mut selector = params(session)?;
            selector.preview_digest = Some(preview.digest);
            assert!(plan_kick(&candidates, selector, false).is_ok());
        }
        let (_, _, old_plan) = plan_kick(
            &[(LOGGED_OUT.into(), "1".into())],
            params(Some(LOGGED_OUT))?,
            true,
        )
        .map_err(|e| format!("{e:?}"))?;
        let mut selector = params(Some(CURRENT))?;
        selector.preview_digest = Some(old_plan.ok_or("missing initial kick preview")?.digest);
        assert!(matches!(
            plan_kick(&candidates, selector, false),
            Err(Reply::NotIssued {
                code: E::AdmPreviewStale
            })
        ));
        Ok(())
    }
}
