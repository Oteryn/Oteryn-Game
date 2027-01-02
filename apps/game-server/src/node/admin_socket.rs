//! Private ADM-01 endpoint. Database-backed handlers commit their receipts and
//! append-only ledger in the same transaction as the authoritative change.
use super::{
    config::AdminConfig,
    secure_file::{effective_uid, open_read_directory},
    uuid_bytes, uuid_text,
    world_admission::{AdmissionError, AdmissionFence, set_world_admission},
};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::character_authority::lock_character_recovery_seal;
use crate::durability::owner_watch::EnforcementChange;
use crate::durability::runtime_scope_assignment::NodeRegistrationFact;
use crate::durability::{
    CheckoutOutcome, DurabilityError, DurabilityRoot, HolderCommitError,
    begin_semantic_transaction, commit_holder_transaction,
};
use crate::foundation::WorldId;
use oteryn_admin_contracts::{
    Effect, EffectPreview, ErrorCode as E, KickParams, KickResult, NODE_ADMIN_MAX_FRAME,
    NoEffectReceipt, NodeAdminReply as Reply, NodeAdminRequest, NodeCommand, NodeReceipt,
    NodeResult, Operation, Preview, PreviewImpact, PreviewSession, Request, WorldStateParams,
    WorldStateResult, digest, node_command_binding, parse_json, signed_bytes,
};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_durability::admin_effects::{
    Attempt, AttemptError, AuthorityError, authority_deadline_elapsed, authorize_legacy_effect,
    lock_effect_attempt, record_effect_attempt, store_effect_preview,
};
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

pub(super) mod adm_g10;
#[cfg(test)]
mod adm_g12_test;
#[cfg(test)]
pub(crate) use adm_g12_test::execute_adm_g12_case;
pub(in crate::node) mod channels;
mod character_rescue;
#[cfg(test)]
pub(crate) mod conformance_socket;
mod drain;
mod event;
pub(super) mod gpo_3;
mod guild_disband;
mod guild_moderation;
mod house_moderation;
#[path = "admin_item_corrections.rs"]
mod item_corrections;
mod market_cancel;
pub(in crate::node) mod messages;
#[path = "admin_placement.rs"]
mod placement;
pub(in crate::node) mod raid;
pub(crate) mod save;
pub(in crate::node) mod spawn;
pub(super) mod staff_rename;
#[path = "world_maintenance.rs"]
mod world_maintenance;

pub use character_rescue::{RescuePlacementMap, execute_character_rescue};

const FRAME_TIMEOUT: Duration = Duration::from_secs(1);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Scope<'a> {
    pub spawn: Option<spawn::Context<'a>>,
    pub raid: Option<raid::Context<'a, 'a, 'a>>,
    pub world: String,
    pub channel: String,
    pub registration: NodeRegistrationFact,
    pub generation: u64,
    pub staff_rename_recovery: Option<staff_rename::StaffRenameRecovery>,
    pub value_changes: Option<adm_g10::Owner<'a>>,
    pub messages: Option<messages::Context<'a>>,
    /// The background save of every Channel of this node. Absent outside the running node.
    pub saves: Option<Vec<crate::gameplay_transport::gameplay_drain::ChannelSaves>>,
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
    channels: Vec<channels::ChannelAdmin<'_, '_, '_>>,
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
        let reply = if !socket_operation(&request.request.operation) {
            refused(E::AdmUnknownOperation)
        } else {
            match channels::route(root, &request.request, &channels).await {
                Err(reply) => reply,
                Ok(None) => refused(E::AdmTargetUnavailable),
                Ok(Some(channel)) => {
                    let within = if request.request.operation == Operation::WorldSaveNow.name() {
                        save::COMMAND_WITHIN
                    } else {
                        COMMAND_TIMEOUT
                    };
                    timeout(within, async {
                        match Operation::parse(&request.request.operation) {
                            Some(Operation::CharacterOutfitCorrect) => {
                                match &channel.outfit_correction {
                                    Some(executor) => executor.execute_socket(&request).await,
                                    None => refused(E::AdmUnknownOperation),
                                }
                            }
                            Some(Operation::CharacterRescueTeleport) => {
                                execute_character_rescue(root, &channel.rescue_map, request).await
                            }
                            _ => execute(root, &channel.scope, request).await,
                        }
                    })
                    .await
                    .unwrap_or(Reply::IssuedUnknown)
                }
            }
        };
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

fn socket_operation(operation: &str) -> bool {
    Operation::parse(operation)
        .is_some_and(|op| oteryn_admin_contracts::ACTIVE_NODE_OPERATIONS.contains(&op))
}

/// The operator command can return a durable refusal receipt from the Game ledger.
#[derive(Debug)]
pub enum OfflineCharacterAdminReply {
    Node(Reply),
    NoEffect(NoEffectReceipt),
}

/// Execute an operator-held delivery after matching its exact Game-registered
/// envelope. Reuse the node owner's custody, preview, receipt and replay fences.
pub async fn execute_offline_character_admin(
    root: &DurabilityRoot,
    envelope: NodeAdminRequest,
    scope: crate::foundation::RuntimeScopeRefV1,
    seal: &SealedCharacterRecoveryFence<'_>,
) -> OfflineCharacterAdminReply {
    use crate::durability::runtime_scope_assignment::AssignmentState;
    use crate::foundation::RuntimeScopeRefV1;
    use OfflineCharacterAdminReply::Node;

    let Some(op) = Operation::parse(&envelope.request.operation) else {
        return Node(refused(E::AdmUnknownOperation));
    };
    if !oteryn_admin_contracts::OFFLINE_CHARACTER_OPERATIONS.contains(&op) {
        return Node(refused(E::AdmUnknownOperation));
    }
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Node(refused(E::AdmInvalidParams));
    };
    if root.await_ready().await.is_err() {
        return Node(refused(E::AdmBusy));
    }
    let world = uuid_text(world_id.as_bytes());
    if envelope.request.target.world_id.as_deref() != Some(world.as_str()) {
        return Node(refused(E::AdmTargetNotFound));
    }
    match timeout(
        COMMAND_TIMEOUT,
        DurabilityRoot::with_holder_owner(offline_receipt(root, &envelope)),
    )
    .await
    {
        Ok(Ok(Some(receipt))) => return receipt,
        Ok(Ok(None)) => {}
        Ok(Err(reply)) => return Node(reply),
        Err(_) => return Node(Reply::ReadFailed),
    }
    if root.await_ready().await.is_err() {
        return Node(refused(E::AdmBusy));
    }
    let Ok(Some(assignment)) = root.read_runtime_scope_assignment(scope).await else {
        return Node(refused(E::AdmTargetUnavailable));
    };
    let Some(registration) = assignment
        .holder
        .filter(|_| assignment.state == AssignmentState::Assigned)
    else {
        return Node(refused(E::AdmTargetUnavailable));
    };
    let config = adm_g10::Config {
        stats_set: true,
        ..adm_g10::Config::default()
    };
    let content;
    let value_changes = if op == Operation::PlayerStatsSet {
        let Ok((controller, _)) =
            super::serve::activate_content(root, world_id, channel_id, 0).await
        else {
            return Node(refused(E::AdmTargetUnavailable));
        };
        content = controller;
        adm_g10::Owner::capture_offline(
            seal,
            content.active().and_then(|active| active.native_gameplay()),
            &config,
        )
    } else {
        None
    };
    let scope = Scope {
        spawn: None,
        raid: None,
        world,
        channel: uuid_text(channel_id.as_bytes()),
        registration,
        generation: assignment.ownership_generation,
        staff_rename_recovery: None,
        value_changes,
        messages: None,
        saves: None,
    };
    if root.await_ready().await.is_err() {
        return Node(refused(E::AdmBusy));
    }
    timeout(
        COMMAND_TIMEOUT,
        DurabilityRoot::with_holder_owner(async {
            // A final refusal is sealed only by the transaction that observed it.
            execute_with_receipt(root, &scope, envelope, Some(seal), true).await
        }),
    )
    .await
    .unwrap_or(Node(Reply::IssuedUnknown))
}

// Exact replay needs the durable attempt and receipt, independent of the
// source Channel's current assignment and the local recovery generation.
async fn offline_receipt(
    root: &DurabilityRoot,
    envelope: &NodeAdminRequest,
) -> Result<Option<OfflineCharacterAdminReply>, Reply> {
    let mut holder = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Err(refused(E::AdmBusy)),
        CheckoutOutcome::Failed(
            DurabilityError::AdmissionGameSessionLedgerExhausted
            | DurabilityError::SessionUseAuthorization(_)
            | DurabilityError::Unavailable
            | DurabilityError::Database(_)
            | DurabilityError::Migration(_)
            | DurabilityError::SchemaIncompatible(_)
            | DurabilityError::InvalidConfiguration
            | DurabilityError::RootNotReady
            | DurabilityError::HolderBusy(_)
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::CommitRejected
            | DurabilityError::CommitTransactionTimeout
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::RootTaskFailed
            | DurabilityError::InvalidStoredState,
        ) => return Err(Reply::ReadFailed),
    };
    let mut tx = holder.begin().await.map_err(read_error)?;
    let request = &envelope.request;
    let retained: Option<(String, Value)> = sqlx::query_as(
        "SELECT binding,receipt FROM admin_node_receipts WHERE request_id=$1::text::uuid",
    )
    .bind(&request.request_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(read_error)?;
    let Some((binding, value)) = retained else {
        let terminal: Option<(bool, sqlx::types::Json<NoEffectReceipt>)> = sqlx::query_as(
            "SELECT a.envelope=$1,a.receipt FROM admin_effect_attempts a
             JOIN admin_effect_commands c USING(operation_id) JOIN admin_effect_owners o USING(route)
             WHERE a.request_id=$2::text::uuid AND a.state='no_effect'
               AND a.agent_id=o.agent_id AND a.owner_epoch=o.owner_epoch AND o.agent_id=$3
               AND (a.envelope=$1 OR (a.envelope->>'operation'='character.transfer.placement'
                   AND a.receipt->>'reason'='ADM_PRECONDITION_FAILED'))",
        )
        .bind(sqlx::types::Json(request))
        .bind(&request.request_id)
        .bind(&envelope.agent_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(read_error)?;
        // Assignment resolution needs a ready holder immediately after this lookup.
        tx.rollback().await.map_err(read_error)?;
        holder.return_to_pool().await;
        return match terminal {
            Some((true, receipt)) => Ok(Some(OfflineCharacterAdminReply::NoEffect(receipt.0))),
            Some((false, _)) => Err(refused(E::AdmIdempotencyConflict)),
            None => Ok(None),
        };
    };
    let request_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInvalidParams))?;
    let attempt = lock_effect_attempt(&mut tx, &request_json, &envelope.agent_id)
        .await
        .map_err(attempt_error)?;
    if attempt == Attempt::Legacy {
        return Err(refused(E::AdmForbidden));
    }
    let receipt = match_node_receipt(
        request,
        &node_command_binding(request).map_err(|_| refused(E::AdmInvalidParams))?,
        &binding,
        value,
    )?;
    if attempt != Attempt::Recorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    Ok(Some(OfflineCharacterAdminReply::Node(Reply::Completed {
        receipt,
    })))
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
    /// What `world.save_now` saved before the write connection was taken.
    flushed: Option<Result<save::Flushed, E>>,
}

impl Validated {
    fn new(scope: &Scope<'_>, envelope: NodeAdminRequest) -> Result<Self, E> {
        let request = &envelope.request;
        let command = NodeCommand::decode(request)?;
        let node = uuid_text(scope.registration.node_id().as_bytes());
        let op = Operation::parse(&request.operation).ok_or(E::AdmUnknownOperation)?;
        if !oteryn_admin_contracts::ACTIVE_NODE_OPERATIONS.contains(&op)
            && !oteryn_admin_contracts::OFFLINE_CHARACTER_OPERATIONS.contains(&op)
        {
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
        } else if adm_g10::handles(op) {
            adm_g10::validate(scope, request, op)?;
        } else if let NodeCommand::CharacterTransferPlacement(params) = &command {
            placement::validate(request, params)?;
        } else if op != Operation::CharacterRenameStaff
            && !op.is_item_correction()
            && (request.target.account_ref.is_some()
                || (!matches!(
                    op,
                    Operation::GuildMemberRemove | Operation::PlayerKick | Operation::PlayerMessage
                ) && request.target.character_id.is_some()))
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
            flushed: None,
        })
    }
}

async fn execute(root: &DurabilityRoot, scope: &Scope<'_>, envelope: NodeAdminRequest) -> Reply {
    execute_with_recovery(root, scope, envelope, None).await
}

async fn execute_with_recovery(
    root: &DurabilityRoot,
    scope: &Scope<'_>,
    envelope: NodeAdminRequest,
    recovery: Option<&SealedCharacterRecoveryFence<'_>>,
) -> Reply {
    match execute_with_receipt(root, scope, envelope, recovery, false).await {
        OfflineCharacterAdminReply::Node(reply) => reply,
        OfflineCharacterAdminReply::NoEffect(receipt) => refused(receipt.reason),
    }
}

/// With `seal_refusal`, a final refusal is sealed by the transaction that observed it.
async fn execute_with_receipt(
    root: &DurabilityRoot,
    scope: &Scope<'_>,
    envelope: NodeAdminRequest,
    recovery: Option<&SealedCharacterRecoveryFence<'_>>,
    seal_refusal: bool,
) -> OfflineCharacterAdminReply {
    use OfflineCharacterAdminReply::{NoEffect, Node};
    if envelope.request.operation == Operation::CharacterSessionDisconnect.name() {
        return Node(gpo_3::execute_on_route(root, scope, envelope).await);
    }
    let mut input = match Validated::new(scope, envelope) {
        Ok(input) => input,
        Err(code) => return Node(refused(code)),
    };
    if matches!(input.command, NodeCommand::WorldSaveNow(_)) {
        // The saver needs the write connection, so this ends before the checkout below. Only a
        // command that may run now starts a save. Any other gets its stored receipt or its refusal
        // from the ordinary path, so a failure is told only where neither exists.
        input.flushed = Some(if save::may_run(root, scope, &input).await {
            save::flush(scope, &input.envelope.request).await
        } else {
            Err(E::AdmBusy)
        });
        let ready = root.await_ready_by(tokio::time::Instant::now() + FRAME_TIMEOUT);
        if ready.await.is_err() {
            return Node(refused(E::AdmBusy));
        }
    }
    let mut holder = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Node(refused(E::AdmBusy)),
        CheckoutOutcome::Failed(error) => {
            return Node(refused(match error {
                DurabilityError::RootTaskFailed => E::AdmTargetUnavailable,
                _ => E::AdmInternal,
            }));
        }
    };
    let deadline = tokio::time::Instant::now() + COMMAND_TIMEOUT;
    let _change = matches!(
        input.command,
        NodeCommand::PlayerKick(_) | NodeCommand::WorldStateSet(_)
    )
    .then(EnforcementChange::begin);
    let prepared = match input.command {
        NodeCommand::CharacterOutfitCorrect(_) => {
            return OfflineCharacterAdminReply::Node(refused(E::AdmUnknownOperation));
        }
        NodeCommand::CharacterRenameStaff(ref params) => {
            staff_rename::prepare(&mut holder, scope, &input, params, deadline).await
        }
        NodeCommand::CharacterItemCompensate(_)
        | NodeCommand::CharacterItemConfiscate(_)
        | NodeCommand::CharacterRescueTeleport(_)
        | NodeCommand::CharacterSessionDisconnect(_)
        | NodeCommand::CharacterTransferPlacement(_)
        | NodeCommand::GuildDisband(_)
        | NodeCommand::GuildMemberRemove(_)
        | NodeCommand::GuildRename(_)
        | NodeCommand::HouseEvict(_)
        | NodeCommand::HouseReset(_)
        | NodeCommand::HouseTransfer(_)
        | NodeCommand::MarketOfferCancel(_)
        | NodeCommand::NodeDrain(_)
        | NodeCommand::PlayerGmGrant(_)
        | NodeCommand::PlayerKick(_)
        | NodeCommand::PlayerMessage(_)
        | NodeCommand::PlayerStatsSet(_)
        | NodeCommand::PlayerTeleport(_)
        | NodeCommand::WorldBroadcast(_)
        | NodeCommand::WorldBroadcastPublish(_)
        | NodeCommand::WorldEventControl(_)
        | NodeCommand::WorldMaintenanceControl(_)
        | NodeCommand::WorldMotdSet(_)
        | NodeCommand::WorldRaidSchedule(_)
        | NodeCommand::WorldRaidTrigger(_)
        | NodeCommand::WorldRestart(_)
        | NodeCommand::WorldSaveNow(_)
        | NodeCommand::WorldSpawnCreature(_)
        | NodeCommand::WorldStateSet(_) => {
            prepare(
                root,
                &mut holder,
                scope,
                input,
                recovery,
                seal_refusal,
                deadline,
            )
            .await
        }
    };
    // Leave the block before reusing the holder for a retained completion.
    let replied = 'commit: {
        // Move the result into a temporary so its holder borrow ends with this
        // statement, before any publish below.
        let (tx, reply) = match std::convert::identity(prepared) {
            Ok(Prepared::Commit(tx, receipt)) => (tx, Node(Reply::Completed { receipt })),
            Ok(Prepared::CommitRefusal(tx, receipt)) => (tx, NoEffect(receipt)),
            Ok(Prepared::Replied(reply)) | Err(reply) => break 'commit reply,
        };
        // A message is already visible here, so a failed commit is never a
        // definitive refusal.
        let shown =
            matches!(&reply, Node(Reply::Completed { receipt }) if messages::shown(receipt));
        return match commit_holder_transaction(tx, deadline).await {
            Err(_) if shown => Node(Reply::IssuedUnknown),
            Ok(()) => match reply {
                Node(Reply::Completed { receipt }) => {
                    messages::settle(scope, &receipt);
                    Node(spawn::publish(&mut holder, scope, receipt).await)
                }
                reply => reply,
            },
            Err(HolderCommitError::Commit(error)) if authority_deadline_elapsed(&error) => {
                Node(refused(E::AdmExpired))
            }
            Err(error) => Node(admin_commit_reply(error)),
        };
    };
    // A retained completion still publishes a placement a lost reply left pending.
    match replied {
        Reply::Completed { receipt } => {
            messages::settle(scope, &receipt);
            Node(spawn::publish(&mut holder, scope, receipt).await)
        }
        reply => Node(reply),
    }
}

fn admin_begin_reply(error: DurabilityError) -> Reply {
    match error {
        DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement) => {
            refused(E::AdmBusy)
        }
        _ => Reply::ReadFailed,
    }
}

fn admin_commit_reply(error: HolderCommitError) -> Reply {
    match error {
        HolderCommitError::BeforeCommit(_) => Reply::ReadFailed,
        _ => Reply::IssuedUnknown,
    }
}

enum Prepared<'a> {
    Replied(Reply),
    Commit(PgTransaction<'a>, Box<NodeReceipt>),
    CommitRefusal(PgTransaction<'a>, NoEffectReceipt),
}

/// What [`prepare_in`] leaves for its transaction once no refusal escaped it.
enum Step {
    Replied(Reply),
    CommitThenReply(Reply),
    Commit(Box<NodeReceipt>),
    CommitRefusal(NoEffectReceipt),
}

async fn prepare<'a>(
    root: &DurabilityRoot,
    holder: &'a mut PgConnection,
    scope: &Scope<'_>,
    input: Validated,
    recovery: Option<&SealedCharacterRecoveryFence<'_>>,
    seal_refusal: bool,
    deadline: tokio::time::Instant,
) -> Result<Prepared<'a>, Reply> {
    let mut tx = begin_semantic_transaction(holder, deadline)
        .await
        .map_err(admin_begin_reply)?;
    let sealing = seal_refusal.then(|| input.envelope.clone());
    let reply = match prepare_in(root, &mut tx, scope, input, recovery, seal_refusal).await {
        Ok(Step::Replied(reply)) => return Ok(Prepared::Replied(reply)),
        Ok(Step::CommitThenReply(reply)) => {
            commit_holder_transaction(tx, deadline)
                .await
                .map_err(admin_commit_reply)?;
            return Ok(Prepared::Replied(reply));
        }
        Ok(Step::Commit(receipt)) => return Ok(Prepared::Commit(tx, receipt)),
        Ok(Step::CommitRefusal(receipt)) => return Ok(Prepared::CommitRefusal(tx, receipt)),
        Err(reply) => reply,
    };
    // The blocker this transaction observed is still locked by it, so the
    // independent recheck and the sealed receipt agree with the reply. A seal
    // that cannot take its locks is retryable: nothing was executed or sealed.
    if let (Some(envelope), Reply::NotIssued { code }) = (sealing, &reply)
        && !code.retryable()
        && let (Ok(request), Ok(reason)) = (
            serde_json::to_value(&envelope.request),
            serde_json::to_value(code),
        )
    {
        match sqlx::query_scalar::<_, Option<sqlx::types::Json<NoEffectReceipt>>>(
            "SELECT game_admin_reconcile_offline_refusal($1,$2,$3)",
        )
        .bind(&request)
        .bind(&envelope.agent_id)
        .bind(reason.as_str())
        .fetch_one(&mut *tx)
        .await
        {
            Ok(Some(sqlx::types::Json(receipt))) => {
                return Ok(Prepared::CommitRefusal(tx, receipt));
            }
            Err(error) if busy(&error) => return Err(refused(E::AdmBusy)),
            Ok(None) | Err(_) => {}
        }
    }
    Err(reply)
}

async fn prepare_in(
    root: &DurabilityRoot,
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    input: Validated,
    recovery: Option<&SealedCharacterRecoveryFence<'_>>,
    seal_refusal: bool,
) -> Result<Step, Reply> {
    let request = &input.envelope.request;
    sqlx::query("SET LOCAL lock_timeout = '100ms';")
        .execute(&mut **tx)
        .await
        .map_err(read_error)?;
    let request_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    if seal_refusal {
        // Registration order: the command before its attempt.
        sqlx::query("SELECT game_admin_lock_offline_effect_command($1)")
            .bind(&request_json)
            .execute(&mut **tx)
            .await
            .map_err(read_error)?;
    }
    let attempt = lock_effect_attempt(tx, &request_json, &input.envelope.agent_id)
        .await
        .map_err(attempt_error)?;
    if Operation::parse(&request.operation)
        .is_some_and(|op| oteryn_admin_contracts::OFFLINE_CHARACTER_OPERATIONS.contains(&op))
        && attempt == Attempt::Legacy
    {
        return Err(refused(E::AdmForbidden));
    }
    // Serialize both replay and conflicting world/character work. The
    // transaction-scoped lock is released on commit, refusal or cancellation.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{}", scope.world))
            .fetch_one(&mut **tx)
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
    .fetch_all(&mut **tx)
    .await
    .map_err(read_error)?;
    if let [(binding, receipt)] = retained.as_slice() {
        if recovery.is_some() && attempt != Attempt::Recorded {
            return Err(refused(E::AdmIdempotencyConflict));
        }
        if request.dry_run && matches!(input.command, NodeCommand::MarketOfferCancel(_)) {
            if binding != &input.binding {
                return Err(refused(E::AdmIdempotencyConflict));
            }
            return Ok(Step::Replied(market_cancel::retained_preview(
                request, receipt,
            )?));
        }
        let receipt = match_node_receipt(request, &input.binding, binding, receipt.clone())?;
        return Ok(Step::Replied(Reply::Completed { receipt }));
    }
    if !retained.is_empty() || attempt == Attempt::Recorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_command_claims
                       WHERE operation_id=$1::text::uuid OR request_id=$2::text::uuid)",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_error)?;
    if claimed {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    if let Some(recovery) = recovery {
        lock_character_recovery_seal(tx, recovery)
            .await
            .map_err(|_| refused(E::AdmTargetUnavailable))?;
    }
    let canonical_preview = attempt != Attempt::Legacy;
    let mut preview_revision = None;
    let mut notice = None;
    let mut drained = None;
    let (result, preview) = if let NodeCommand::CharacterTransferPlacement(params) = input.command {
        match placement::execute(
            root,
            tx,
            scope,
            request,
            &request_json,
            &input.envelope.agent_id,
            *params,
        )
        .await
        {
            Err(Reply::NotIssued {
                code: E::AdmPreconditionFailed,
            }) => {
                let receipt: Option<sqlx::types::Json<NoEffectReceipt>> =
                    sqlx::query_scalar("SELECT game_admin_seal_placement_store_hold($1,$2)")
                        .bind(&request_json)
                        .bind(&input.envelope.agent_id)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(write_error)?;
                let Some(receipt) = receipt else {
                    return Err(refused(E::AdmPreconditionFailed));
                };
                return Ok(Step::CommitRefusal(receipt.0));
            }
            result => result?,
        }
    } else {
        let mut admission = AdmissionFence::lock(tx).await.map_err(read_error)?;
        check_custody(admission.connection(), scope).await?;
        check_expiry(admission.connection(), &request.expires_at).await?;
        if !Operation::parse(&request.operation).is_some_and(|op| {
            adm_g10::handles(op)
                || op.is_item_correction()
                || matches!(
                    op,
                    Operation::GuildDisband
                        | Operation::GuildMemberRemove
                        | Operation::GuildRename
                        | Operation::HouseEvict
                        | Operation::HouseReset
                        | Operation::HouseTransfer
                        | Operation::MarketOfferCancel
                        | Operation::PlayerMessage
                        | Operation::WorldBroadcast
                        | Operation::WorldEventControl
                        | Operation::WorldMaintenanceControl
                        | Operation::WorldRaidSchedule
                        | Operation::WorldRaidTrigger
                        | Operation::WorldSaveNow
                        | Operation::WorldSpawnCreature
                )
        }) {
            let mut target =
                serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
            if matches!(input.command, NodeCommand::PlayerKick(_)) {
                target["node_id"] = json!(uuid_text(scope.registration.node_id().as_bytes()));
                target["channel_id"] = json!(scope.channel);
            }
            authorize_legacy_effect(admission.connection(), &request_json, &[target])
                .await
                .map_err(|error| match error {
                    AuthorityError::Forbidden => refused(E::AdmForbidden),
                    AuthorityError::Expired => refused(E::AdmExpired),
                    AuthorityError::Database(error) => read_error(error),
                })?;
        }
        match input.command {
            NodeCommand::CharacterItemCompensate(_) => {
                item_corrections::compensate(tx, request, &input.envelope.agent_id, attempt).await?
            }
            NodeCommand::CharacterItemConfiscate(_) => {
                item_corrections::confiscate(tx, request, &input.envelope.agent_id, attempt).await?
            }
            NodeCommand::GuildDisband(params) => {
                guild_disband::handle(tx, &input.envelope, &params).await?
            }
            NodeCommand::GuildMemberRemove(_) => {
                guild_moderation::remove_member(tx, &input.envelope).await?
            }
            NodeCommand::GuildRename(_) => guild_moderation::rename(tx, &input.envelope).await?,
            NodeCommand::HouseEvict(params) => {
                house_moderation::handle(tx, &input.envelope, params, Operation::HouseEvict).await?
            }
            NodeCommand::HouseReset(params) => {
                house_moderation::handle(tx, &input.envelope, params, Operation::HouseReset).await?
            }
            NodeCommand::HouseTransfer(params) => {
                house_moderation::handle(
                    tx,
                    &input.envelope,
                    params.into(),
                    Operation::HouseTransfer,
                )
                .await?
            }
            NodeCommand::MarketOfferCancel(_) => {
                match market_cancel::handle(tx, &input.envelope).await? {
                    market_cancel::MarketDispatch::Effect(result) => {
                        (NodeResult::MarketOfferCancel(result), None)
                    }
                    market_cancel::MarketDispatch::Preview(preview) => {
                        return market_cancel::finish_preview(
                            tx,
                            &input.envelope,
                            input.binding,
                            preview,
                        )
                        .await;
                    }
                }
            }
            NodeCommand::NodeDrain(params) => {
                let (result, planned) =
                    drain::execute(admission, scope, request, params, canonical_preview).await?;
                let preview = planned.map(|(revision, preview)| {
                    preview_revision = Some(revision);
                    preview
                });
                (result, preview)
            }
            command @ NodeCommand::PlayerGmGrant(_) => {
                adm_g10::prepare(
                    tx,
                    scope,
                    request,
                    &request_json,
                    &input.envelope.agent_id,
                    command,
                    attempt,
                )
                .await?
            }
            NodeCommand::PlayerKick(mut params) => {
                if canonical_preview {
                    params.preview_digest = None;
                }
                let (session, result, mut preview) = resolve_kick(
                    admission.connection(),
                    scope,
                    request.target.character_id.as_deref(),
                    params,
                    request.dry_run,
                )
                .await?;
                if canonical_preview {
                    let impact = PreviewImpact::PlayerKick {
                        node_id: uuid_text(scope.registration.node_id().as_bytes()),
                        channel_id: scope.channel.clone(),
                        session: PreviewSession {
                            game_session_id: session.clone(),
                            generation: result.fenced_session_generation.as_str().into(),
                        },
                    };
                    let digest =
                        bind_effect_preview(admission.connection(), request, impact).await?;
                    if let Some(preview) = &mut preview {
                        preview.digest = digest;
                    }
                } else if let Some(preview) = preview {
                    // The legacy kick projection only took locks. Commit its delivery
                    // evidence before any socket reply can be lost.
                    let retained: Option<sqlx::types::Json<Preview>> = sqlx::query_scalar(
                        "SELECT public.game_admin_retain_kick_preview($1,$2,$3,$4,$5)",
                    )
                    .bind(&input.envelope.agent_id)
                    .bind(&request_json)
                    .bind(&input.binding)
                    .bind(result.fenced_session_generation.as_str())
                    .bind(sqlx::types::Json(preview))
                    .fetch_one(admission.connection())
                    .await
                    .map_err(write_error)?;
                    let Some(sqlx::types::Json(preview)) = retained else {
                        check_expiry(admission.connection(), &request.expires_at).await?;
                        return Err(refused(E::AdmIdempotencyConflict));
                    };
                    return Ok(Step::CommitThenReply(Reply::KickPreview {
                        result,
                        preview,
                    }));
                }
                if !request.dry_run {
                    fence_kick(admission.connection(), &session, &result).await?;
                }
                preview_revision = preview
                    .as_ref()
                    .map(|_| result.fenced_session_generation.as_str().into());
                (NodeResult::PlayerKick(result), preview)
            }
            NodeCommand::PlayerMessage(params) => {
                let (result, planned) = messages::plan_player(
                    admission.connection(),
                    scope,
                    request,
                    &request_json,
                    params,
                    attempt,
                )
                .await?;
                notice = Some(planned);
                (result, None)
            }
            command @ NodeCommand::PlayerStatsSet(_) => {
                adm_g10::prepare(
                    tx,
                    scope,
                    request,
                    &request_json,
                    &input.envelope.agent_id,
                    command,
                    attempt,
                )
                .await?
            }
            NodeCommand::WorldBroadcast(params) => {
                let (result, planned) = messages::plan_world(
                    admission.connection(),
                    scope,
                    request,
                    &request_json,
                    params,
                    attempt,
                )
                .await?;
                notice = Some(planned);
                (result, None)
            }
            NodeCommand::WorldEventControl(params) => {
                event::control(tx, scope, request, &request_json, &params, attempt).await?
            }
            NodeCommand::WorldMaintenanceControl(params) => {
                world_maintenance::prepare(
                    admission.connection(),
                    scope,
                    request,
                    &request_json,
                    &input.envelope.agent_id,
                    params,
                    canonical_preview,
                )
                .await?
            }
            NodeCommand::WorldRaidSchedule(params) => {
                raid::schedule::admit(tx, scope, &input.envelope, &request_json, params, attempt)
                    .await?
            }
            NodeCommand::WorldRaidTrigger(params) => {
                raid::trigger(tx, scope, request, &request_json, params, attempt).await?
            }
            NodeCommand::WorldSaveNow(params) => {
                let (result, planned) = save::execute(
                    admission.connection(),
                    scope,
                    (request, &request_json),
                    params,
                    input.flushed.unwrap_or(Err(E::AdmInternal)),
                    attempt,
                )
                .await?;
                drained = planned;
                (result, None)
            }
            NodeCommand::WorldSpawnCreature(params) => {
                spawn::place(tx, scope, request, &request_json, params, attempt).await?
            }
            NodeCommand::WorldStateSet(params) => {
                let (result, planned) =
                    set_world_state(admission, scope, request, params, canonical_preview).await?;
                let preview = planned.map(|(revision, preview)| {
                    preview_revision = Some(revision);
                    preview
                });
                (result, preview)
            }
            _ => return Err(refused(E::AdmUnknownOperation)),
        }
    };

    if recovery.is_some() {
        let receipt = finalize_offline_receipt(
            tx,
            &input.envelope,
            &input.binding,
            &result,
            &preview,
            preview_revision.as_deref(),
        )
        .await?;
        adm_g10::record_anl_event(tx, request, &receipt).await?;
        return Ok(Step::Commit(receipt));
    }

    let (ledger_id, completed_at) = append_ledger(tx, &input.envelope, &result).await?;
    let receipt = NodeReceipt {
        ledger_id,
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at,
        preview,
        preview_revision,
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
    .execute(&mut **tx)
    .await
    .map_err(write_error)?;
    record_effect_attempt(
        tx,
        &request_json,
        &input.envelope.agent_id,
        &serde_json::to_value(&receipt).map_err(|_| refused(E::AdmInternal))?,
    )
    .await
    .map_err(attempt_error)?;
    if let Some(drained) = &drained {
        save::issue(tx, scope, request, drained).await?;
    }
    adm_g10::record_anl_event(tx, request, &receipt).await?;
    check_expiry(tx, &request.expires_at).await?;
    if let Some(notice) = notice {
        messages::publish(tx, scope, &notice).await?;
    }
    Ok(Step::Commit(Box::new(receipt)))
}

async fn finalize_offline_receipt(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    binding: &str,
    result: &NodeResult,
    preview: &Option<Preview>,
    preview_revision: Option<&str>,
) -> Result<Box<NodeReceipt>, Reply> {
    let request = &envelope.request;
    let canonical = signed_bytes(request).map_err(|_| refused(E::AdmInvalidParams))?;
    let params_digest = digest(&request.params).map_err(|_| refused(E::AdmInvalidParams))?;
    let receipt: Option<sqlx::types::Json<NodeReceipt>> =
        sqlx::query_scalar("SELECT game_admin_finalize_offline_receipt($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(sqlx::types::Json(request))
            .bind(&envelope.agent_id)
            .bind(binding)
            .bind(canonical)
            .bind(params_digest)
            .bind(sqlx::types::Json(result))
            .bind(sqlx::types::Json(preview))
            .bind(preview_revision)
            .fetch_one(tx)
            .await
            .map_err(write_error)?;
    receipt
        .map(|value| Box::new(value.0))
        .ok_or_else(|| refused(E::AdmPreconditionFailed))
}

fn match_node_receipt(
    request: &Request,
    expected_binding: &str,
    stored_binding: &str,
    value: Value,
) -> Result<Box<NodeReceipt>, Reply> {
    let receipt: NodeReceipt = serde_json::from_value(value).map_err(|_| Reply::ReadFailed)?;
    if stored_binding == expected_binding
        && receipt.operation_id == request.admin_operation_id
        && receipt.request_id == request.request_id
    {
        Ok(Box::new(receipt))
    } else {
        Err(refused(E::AdmIdempotencyConflict))
    }
}

async fn check_custody(tx: &mut PgConnection, scope: &Scope<'_>) -> Result<(), Reply> {
    check_channel_custody(tx, scope, &scope.channel, scope.generation).await
}

/// Whether this node still holds this Channel of its World.
async fn check_channel_custody(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    channel: &str,
    generation: u64,
) -> Result<(), Reply> {
    let owned: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_admin_lock_ready_channel($1::text::uuid,$2::text::uuid,false)
         WHERE holder_node_id=$3::text::uuid AND holder_registration_revision=$4::text::numeric
           AND ownership_generation=$5::text::numeric",
    )
    .bind(&scope.world)
    .bind(channel)
    .bind(uuid_text(scope.registration.node_id().as_bytes()))
    .bind(scope.registration.registration_revision().to_string())
    .bind(generation.to_string())
    .fetch_optional(tx)
    .await
    .map_err(read_error)?;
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
    scope: &Scope<'_>,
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

async fn bind_effect_preview(
    tx: &mut PgConnection,
    request: &Request,
    impact: impl oteryn_admin_contracts::EffectPreviewImpact,
) -> Result<String, Reply> {
    let preview = EffectPreview::new(request, impact).map_err(|_| refused(E::AdmInternal))?;
    let digest = preview.digest().map_err(|_| refused(E::AdmInternal))?;
    if request.dry_run {
        store_effect_preview(
            tx,
            &serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?,
            &digest,
            &serde_json::to_value(&preview).map_err(|_| refused(E::AdmInternal))?,
        )
        .await
        .map_err(|error| match error {
            AuthorityError::Forbidden => refused(E::AdmForbidden),
            AuthorityError::Expired => refused(E::AdmExpired),
            AuthorityError::Database(error) => read_error(error),
        })?;
    } else {
        preview.require_match(request).map_err(refused)?;
    }
    Ok(digest)
}

async fn set_world_state(
    fence: AdmissionFence<'_, '_>,
    scope: &Scope<'_>,
    request: &Request,
    params: WorldStateParams,
    canonical_preview: bool,
) -> Result<(NodeResult, Option<(String, Preview)>), Reply> {
    let world = uuid_bytes(&scope.world)
        .and_then(|bytes| WorldId::decode(&bytes).ok())
        .ok_or(Reply::ReadFailed)?;
    let mut admission = fence
        .inspect(
            world,
            params.expected_revision.as_deref(),
            params.kick_sessions == Some(true),
        )
        .await
        .map_err(|error| match error {
            AdmissionError::RevisionMismatch
                if canonical_preview && params.preview_digest.is_some() =>
            {
                refused(E::AdmPreviewStale)
            }
            error => admission_error(error),
        })?;
    let previous_revision = admission.previous_revision();
    let captured = admission.sessions();
    let result = NodeResult::WorldStateSet(WorldStateResult {
        previous_state: admission.previous_state(),
        state: params.state,
        sessions_kicked: captured.len() as u32,
    });
    let preview_digest = if canonical_preview {
        let impact = PreviewImpact::WorldState {
            world_id: scope.world.clone(),
            previous_revision: previous_revision.map(str::to_owned),
            previous_state: admission.previous_state(),
            state: params.state,
            sessions: captured
                .iter()
                .map(|(session, generation)| PreviewSession {
                    game_session_id: session.clone(),
                    generation: generation.clone(),
                })
                .collect(),
        };
        bind_effect_preview(admission.connection(), request, impact).await?
    } else {
        digest(&(&scope.world, previous_revision, params.state, captured))
            .map_err(|_| refused(E::AdmInternal))?
    };
    if request.dry_run {
        let previous_revision = admission.previous_revision();
        let captured = admission.sessions();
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
            Some((
                previous_revision.unwrap_or("0").into(),
                Preview {
                    effects,
                    digest: preview_digest,
                },
            )),
        ));
    }
    if !canonical_preview
        && params
            .preview_digest
            .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }

    set_world_admission(admission, params.state, &request.admin_operation_id)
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

pub(super) async fn append_ledger(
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

fn attempt_error(error: AttemptError) -> Reply {
    match error {
        AttemptError::Conflict => refused(E::AdmIdempotencyConflict),
        AttemptError::Superseded => refused(E::AdmAgentSuperseded),
        AttemptError::Database(error) => read_error(error),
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
    use oteryn_admin_contracts::{WireError, WorldState};

    const LOGGED_OUT: &str = "019a5620-0000-7000-8000-000000000032";
    const CURRENT: &str = "019a5620-0000-7000-8000-000000000033";

    #[test]
    fn offline_character_operations_are_excluded_from_the_socket() {
        for operation in [
            Operation::CharacterItemCompensate,
            Operation::CharacterItemConfiscate,
            Operation::CharacterTransferPlacement,
            Operation::PlayerStatsSet,
        ] {
            assert!(!socket_operation(operation.name()));
        }
        assert!(socket_operation(Operation::PlayerGmGrant.name()));
    }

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
    fn rollback_preview_evidence_precedes_kick_reply() -> Result<(), WireError> {
        let source = include_str!("admin_socket.rs");
        let branch = source
            .split_once("} else if let Some(preview) = preview {")
            .ok_or("missing legacy kick preview branch")?
            .1
            .split_once("return Ok(Prepared::Replied(Reply::KickPreview")
            .ok_or("missing kick preview reply")?
            .0;
        assert!(
            branch.contains("game_admin_retain_kick_preview"),
            "kick preview returns after releasing the transaction without retaining its projection"
        );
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
            spawn: None,
            raid: None,
            world: uuid_text(&id(WORLD)),
            channel: uuid_text(&id(CHANNEL)),
            registration: harness.node.fact(),
            generation: 1,
            staff_rename_recovery: None,
            value_changes: None,
            messages: None,
            saves: None,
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
            prepare(
                &harness.root,
                &mut connection,
                &scope,
                input(request.clone())?,
                None,
                false,
                tokio::time::Instant::now() + COMMAND_TIMEOUT,
            )
            .await,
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
            // A preview is its own operation; its journal keeps these identities.
            preview.request_id = uuid_text(&id(96));
            preview.admin_operation_id.clone_from(&preview.request_id);
            let input = input(preview)?;
            sqlx::query(
                "INSERT INTO admin_result_delivery(agent_id,owner_epoch,request_id,request,binding)
                         VALUES ($1,1,$2::uuid,$3,$4)",
            )
            .bind(&input.envelope.agent_id)
            .bind(&input.envelope.request.request_id)
            .bind(sqlx::types::Json(&input.envelope.request))
            .bind(&input.binding)
            .execute(&mut *connection)
            .await?;
            let Prepared::Replied(Reply::KickPreview { preview, .. }) = prepare(
                &harness.root,
                &mut connection,
                &scope,
                input,
                None,
                false,
                tokio::time::Instant::now() + COMMAND_TIMEOUT,
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            else {
                return Err("expected kick preview".into());
            };
            assert_eq!(preview.effects[0].id, CURRENT);
            assert!(!sqlx::query_scalar::<_, bool>("SELECT security_revoked FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
                .bind(CURRENT).fetch_one(&mut *connection).await?);
        }

        let Prepared::Commit(tx, _) = prepare(
            &harness.root,
            &mut connection,
            &scope,
            input(request)?,
            None,
            false,
            tokio::time::Instant::now() + COMMAND_TIMEOUT,
        )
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
    fn postgres_world_previews_execute_with_the_approved_digest()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{Harness, configured_admin, runtime};
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || -> Result<(), String> {
                runtime().map_err(|e| e.to_string())?.block_on(async {
                    let harness = Harness::create(admin, "admin_world_preview", false)
                        .await
                        .map_err(|e| e.to_string())?;
                    let result = world_previews(&harness).await.map_err(|e| e.to_string());
                    harness.cleanup().await.map_err(|e| e.to_string())?;
                    result
                })
            })?
            .join()
            .map_err(|_| "World preview test thread failed")??;
        Ok(())
    }

    async fn world_previews(
        harness: &crate::bestiary_postgres_harness::Harness,
    ) -> Result<(), WireError> {
        use crate::bestiary_postgres_harness::{CHANNEL, WORLD, id};
        let scope = Scope {
            spawn: None,
            raid: None,
            world: uuid_text(&id(WORLD)),
            channel: uuid_text(&id(CHANNEL)),
            registration: harness.node.fact(),
            generation: 1,
            staff_rename_recovery: None,
            value_changes: None,
            messages: None,
            saves: None,
        };
        let mut connection = harness.pool.acquire().await?;
        let mut revision = "0".to_owned();
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.state.set-valid.json"
        ))?;
        let mut request: Request = serde_json::from_value(fixture["request"].clone())?;
        for (id_suffix, state, kicks) in [
            (80, WorldState::Maintenance, false),
            (81, WorldState::Closed, true),
        ] {
            let next = uuid_text(&id(id_suffix));
            request.admin_operation_id.clone_from(&next);
            request.dry_run = true;
            let mut params = WorldStateParams {
                state,
                kick_sessions: Some(kicks),
                expected_revision: Some(revision.clone()),
                preview_digest: None,
            };
            let mut tx = connection.begin().await?;
            let fence = AdmissionFence::lock(&mut tx).await?;
            let (result, preview) = set_world_state(fence, &scope, &request, params.clone(), false)
                .await
                .map_err(|e| format!("{e:?}"))?;
            tx.rollback().await?;
            let (observed_revision, preview) = preview.ok_or("missing World preview")?;
            assert_eq!(observed_revision, revision);
            assert!(matches!(result, NodeResult::WorldStateSet(ref result)
                if result.sessions_kicked == u32::from(kicks)));

            let mut tx = connection.begin().await?;
            params.preview_digest = Some(preview.digest);
            request.dry_run = false;
            let fence = AdmissionFence::lock(&mut tx).await?;
            let (executed, projection) = set_world_state(fence, &scope, &request, params, false)
                .await
                .map_err(|e| format!("{e:?}"))?;
            assert!(projection.is_none());
            assert_eq!(
                serde_json::to_value(executed)?,
                serde_json::to_value(result)?
            );
            tx.commit().await?;
            revision = next;
        }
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
