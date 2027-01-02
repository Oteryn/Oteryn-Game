//! Character-scoped disconnect. The Channel owns issuance under the admission
//! fence; the native session owner confirms termination in migration 3639.
use super::{
    CheckoutOutcome, DurabilityError, DurabilityRoot, E, NodeAdminRequest, NodeCommand,
    NodeReceipt, NodeResult, Operation, PgConnection, PgTransaction, Preview, Reply, Scope,
    Validated, append_ledger, check_custody, check_expiry, digest, read_error, refused,
    signed_bytes, uuid_text, write_error,
};
use crate::{
    durability::{owner_watch::EnforcementChange, runtime_scope_assignment::NodeRegistrationFact},
    foundation::{ChannelId, WorldId},
};
use oteryn_admin_contracts::{
    CharacterDisconnectParams, CharacterDisconnectResult, DisconnectedSession, Effect,
    EnforcementId, Request,
};
use serde::Serialize;

pub(super) fn validate(
    scope: &Scope<'_>,
    request: &Request,
    params: &CharacterDisconnectParams,
) -> Result<(), E> {
    params.validate_controls(request)?;
    for id in [&request.request_id, &request.admin_operation_id] {
        EnforcementId::try_from(id.clone()).map_err(|_| E::AdmInvalidParams)?;
    }
    if params.channel_id.as_str() != scope.channel {
        return Err(E::SessionOwnerSuperseded);
    }
    Ok(())
}

pub(super) async fn execute_on_route(
    root: &DurabilityRoot,
    scope: &Scope<'_>,
    envelope: NodeAdminRequest,
) -> Reply {
    let (Some(world), Some(channel)) = (
        super::super::uuid_bytes(&scope.world).and_then(|bytes| WorldId::decode(&bytes).ok()),
        super::super::uuid_bytes(&scope.channel).and_then(|bytes| ChannelId::decode(&bytes).ok()),
    ) else {
        return refused(E::SessionOwnerSuperseded);
    };
    execute_character_session_disconnect(
        root,
        world,
        channel,
        scope.registration,
        scope.generation,
        envelope,
    )
    .await
}

/// Run an ADM disconnect on the node's runtime connection. The registration
/// and scope inputs are candidates until current custody is checked.
pub async fn execute_character_session_disconnect(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    registration: NodeRegistrationFact,
    scope_generation: u64,
    envelope: NodeAdminRequest,
) -> Reply {
    let scope = Scope {
        spawn: None,
        raid: None,
        world: uuid_text(world.as_bytes()),
        channel: uuid_text(channel.as_bytes()),
        registration,
        generation: scope_generation,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: None,
    };
    let input = match Validated::new(&scope, envelope) {
        Ok(input) => input,
        Err(error) => return refused(error),
    };
    let mut holder = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return refused(E::AdmBusy),
        CheckoutOutcome::Failed(error) => {
            return refused(if matches!(error, DurabilityError::RootTaskFailed) {
                E::AdmTargetUnavailable
            } else {
                E::AdmInternal
            });
        }
    };
    let _change = EnforcementChange::begin();
    match prepare(&mut holder, &scope, input).await {
        Ok(reply) | Err(reply) => reply,
    }
}

async fn prepare(
    holder: &mut PgConnection,
    scope: &Scope<'_>,
    input: Validated,
) -> Result<Reply, Reply> {
    let NodeCommand::CharacterSessionDisconnect(params) = input.command else {
        return Err(refused(E::AdmUnknownOperation));
    };
    let request = &input.envelope.request;
    let deadline = tokio::time::Instant::now() + super::COMMAND_TIMEOUT;
    let mut tx = crate::durability::begin_semantic_transaction(holder, deadline)
        .await
        .map_err(super::admin_begin_reply)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;

    // The first locks are shared with native admission and keep lookup,
    // proof rotation, disconnect, and terminal release in one serial order.
    sqlx::query(
        "LOCK TABLE game_durability_admission_account_guards,
                    game_durability_admission_character_guards,
                    game_durability_reconnect_attempts,
                    game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut *tx)
    .await
    .map_err(read_error)?;
    check_custody(&mut tx, scope)
        .await
        .map_err(|reply| match reply {
            Reply::NotIssued {
                code: E::AdmTargetUnavailable,
            } => refused(E::SessionOwnerSuperseded),
            other => other,
        })?;
    recheck_disconnect_authority(&mut tx, scope, request).await?;

    // A completed or pending exact replay returns the original decision even
    // if the Character has logged in again. A read failure cannot mint a refusal.
    if let Some(reply) = retained(&mut tx, request, &input.binding).await? {
        return Ok(reply);
    }
    if let Some(preview) = retained_preview(&mut tx, request, &input.binding).await? {
        return Ok(Reply::CharacterDisconnectPreview { preview });
    }

    let session = session_identity(request, &params).map_err(refused)?;
    let facts = load_session(&mut tx, request, &session).await?;
    let offline = facts.state == 3;
    let snapshot = snapshot_digest(request, scope, &session, &facts)?;
    if !request.dry_run {
        consume_preview(&mut tx, &params, &snapshot).await?;
    }
    if facts.generation != session.session_generation.as_str()
        || facts.lease != params.expected_session_revision.as_str()
    {
        return Err(refused(E::SessionGenerationMismatch));
    }
    if offline {
        if !facts.offline_confirmed {
            return Err(refused(E::SessionNotActive));
        }
    } else {
        if !facts.current_holder || facts.owner_generation != scope.generation.to_string() {
            return Err(refused(E::SessionOwnerSuperseded));
        }
        if facts.security_revoked {
            return Err(refused(E::SessionTerminationUnconfirmed));
        }
    }
    if request.dry_run {
        let effects = if offline {
            Vec::new()
        } else {
            vec![Effect {
                aggregate: "session_disconnect".into(),
                id: session.active_session_id.as_str().into(),
                before_revision: Some(facts.lease),
                after_revision: None,
            }]
        };
        let preview = record_preview(&mut tx, request, &input.binding, &snapshot, effects).await?;
        check_expiry(&mut tx, &request.expires_at).await?;
        crate::durability::commit_holder_transaction(tx, deadline)
            .await
            .map_err(super::admin_commit_reply)?;
        return Ok(Reply::CharacterDisconnectPreview { preview });
    }

    let reply = if offline {
        record_offline(&mut tx, &input.envelope, &input.binding, session).await?
    } else {
        capture_live(&mut tx, &input.envelope, &input.binding, &session).await?;
        Reply::CharacterDisconnectPending
    };
    check_expiry(&mut tx, &request.expires_at).await?;
    check_step_up(&mut tx, request).await?;
    crate::durability::commit_holder_transaction(tx, deadline)
        .await
        .map_err(super::admin_commit_reply)?;
    Ok(reply)
}

async fn recheck_disconnect_authority(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    request: &Request,
) -> Result<(), Reply> {
    check_expiry(tx, &request.expires_at).await?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT game_admin_disconnect_authorized($1, $2::text::uuid, $3::text::uuid)",
    )
    .bind(&request.actor.admin_id)
    .bind(&scope.world)
    .bind(&scope.channel)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if !allowed {
        return Err(refused(E::AdmForbidden));
    }
    check_step_up(tx, request).await
}

async fn check_step_up(tx: &mut PgConnection, request: &Request) -> Result<(), Reply> {
    let step = request
        .actor
        .step_up_at
        .as_deref()
        .ok_or_else(|| refused(E::AdmControlMissing))?;
    let fresh: bool = sqlx::query_scalar(
        "SELECT $1::text::timestamptz <= LEAST($2::text::timestamptz, clock_timestamp())
            AND $1::text::timestamptz > clock_timestamp() - interval '5 minutes'",
    )
    .bind(step)
    .bind(&request.issued_at)
    .fetch_one(tx)
    .await
    .map_err(read_error)?;
    fresh
        .then_some(())
        .ok_or_else(|| refused(E::AdmControlMissing))
}

async fn retained(
    tx: &mut PgConnection,
    request: &Request,
    binding: &str,
) -> Result<Option<Reply>, Reply> {
    let claims: Vec<(String, String, Option<sqlx::types::Json<NodeReceipt>>, bool)> =
        sqlx::query_as(
            "SELECT c.operation_id::text, c.binding, r.receipt, p.operation_id IS NOT NULL
           FROM admin_command_claims c
           LEFT JOIN admin_node_receipts r USING (operation_id)
           LEFT JOIN game_admin_disconnect_pending p USING (operation_id)
          WHERE c.operation_id = $1::text::uuid OR c.request_id = $2::text::uuid LIMIT 2",
        )
        .bind(&request.admin_operation_id)
        .bind(&request.request_id)
        .fetch_all(tx)
        .await
        .map_err(read_error)?;
    match claims.as_slice() {
        [] => Ok(None),
        [(operation, prior, receipt, pending)]
            if operation == &request.admin_operation_id && prior == binding =>
        {
            if let Some(sqlx::types::Json(receipt)) = receipt {
                Ok(Some(Reply::Completed {
                    receipt: Box::new(receipt.clone()),
                }))
            } else if *pending {
                Ok(Some(Reply::CharacterDisconnectPending))
            } else {
                Err(Reply::ReadFailed)
            }
        }
        _ => Err(refused(E::AdmIdempotencyConflict)),
    }
}

fn session_identity(
    request: &Request,
    params: &CharacterDisconnectParams,
) -> Result<DisconnectedSession, E> {
    let uuid = |value: &Option<String>| {
        value
            .clone()
            .ok_or(E::AdmInvalidParams)?
            .try_into()
            .map_err(|_| E::AdmInvalidParams)
    };
    Ok(DisconnectedSession {
        world_id: uuid(&request.target.world_id)?,
        channel_id: params.channel_id.clone(),
        character_id: uuid(&request.target.character_id)?,
        active_session_id: params.active_session_id.clone(),
        session_generation: params.session_generation.clone(),
    })
}

#[derive(Serialize, sqlx::FromRow)]
struct SessionFacts {
    generation: String,
    lease: String,
    owner_generation: String,
    control_loss_epoch: Option<String>,
    proof_generation: Option<String>,
    proof_expiry: Option<i64>,
    state: i16,
    security_revoked: bool,
    current_holder: bool,
    offline_confirmed: bool,
}

async fn load_session(
    tx: &mut PgConnection,
    request: &Request,
    session: &DisconnectedSession,
) -> Result<SessionFacts, Reply> {
    sqlx::query_as(
        "SELECT s.current_generation::text AS generation, s.character_lease_generation::text AS lease,
                s.scope_ownership_generation::text AS owner_generation,
                s.control_loss_epoch::text, s.reconnect_proof_generation::text AS proof_generation,
                s.reconnect_proof_expires_at AS proof_expiry, s.session_state AS state, s.security_revoked,
                COALESCE(c.holder_game_session_id = s.game_session_id
                  AND c.lease_generation = s.character_lease_generation
                  AND a.holder_game_session_id = s.game_session_id
                  AND a.presence_character_id = s.character_id
                  AND (s.session_state = 2) = (s.current_transport_ref IS NOT NULL),
                  false) AS current_holder,
                (s.session_state = 3 AND s.current_transport_ref IS NULL AND s.prepared_attempt_ref IS NULL
                  AND c.holder_game_session_id IS NULL
                  AND a.holder_game_session_id IS DISTINCT FROM s.game_session_id
                  AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions live
                                   WHERE live.character_id = s.character_id AND live.session_state IN (1, 2))
                  AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_attempts p
                                   WHERE p.game_session_id = s.game_session_id AND p.state IN (1, 5))
                ) AS offline_confirmed
           FROM game_durability_reconnect_sessions s
           JOIN game_character_roots r USING (character_id, world_id, account_id)
           LEFT JOIN game_durability_admission_character_guards c USING (character_id, world_id, account_id)
           LEFT JOIN game_durability_admission_account_guards a USING (account_id)
          WHERE s.game_session_id = $1::text::uuid AND s.character_id = $2::text::uuid
            AND s.account_id = $3::text::uuid AND s.world_id = $4::text::uuid
            AND s.runtime_scope_kind = 1 AND s.runtime_scope_world_id = s.world_id
            AND s.runtime_scope_channel_id = $5::text::uuid
          FOR SHARE OF r",
    )
    .bind(session.active_session_id.as_str()).bind(session.character_id.as_str())
    .bind(&request.target.account_ref).bind(session.world_id.as_str()).bind(session.channel_id.as_str())
    .fetch_optional(tx).await.map_err(read_error)?
    .ok_or_else(|| refused(E::SessionNotActive))
}

fn snapshot_digest(
    request: &Request,
    scope: &Scope<'_>,
    session: &DisconnectedSession,
    facts: &SessionFacts,
) -> Result<String, Reply> {
    digest(&(
        Operation::CharacterSessionDisconnect.name(),
        request.operation_version,
        &request.target,
        &request.actor.admin_id,
        &request.reason,
        session,
        facts,
        scope.generation,
        scope.registration.registration_revision(),
    ))
    .map_err(|_| refused(E::AdmInternal))
}

async fn retained_preview(
    tx: &mut PgConnection,
    request: &Request,
    binding: &str,
) -> Result<Option<Preview>, Reply> {
    let issued: Vec<(String, String, String, bool, sqlx::types::Json<Preview>)> = sqlx::query_as(
        "SELECT operation_id::text, request_id::text, binding, expires_at > clock_timestamp(), preview
           FROM game_admin_disconnect_previews
          WHERE operation_id = $1::text::uuid OR request_id = $2::text::uuid LIMIT 2",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_all(tx)
    .await
    .map_err(read_error)?;
    match issued.as_slice() {
        [] => Ok(None),
        [(operation, delivery, prior, fresh, preview)]
            if request.dry_run
                && operation == &request.admin_operation_id
                && delivery == &request.request_id
                && prior == binding =>
        {
            if !fresh {
                return Err(refused(E::AdmPreviewStale));
            }
            Ok(Some(preview.0.clone()))
        }
        _ => Err(refused(E::AdmIdempotencyConflict)),
    }
}

// GPO-0 can supply shared preview evidence here. Until then use an
// expiring, single-use Game record for this operation's snapshot.
async fn record_preview(
    tx: &mut PgConnection,
    request: &Request,
    binding: &str,
    snapshot: &str,
    effects: Vec<Effect>,
) -> Result<Preview, Reply> {
    let preview = Preview {
        digest: digest(&(snapshot, &request.admin_operation_id))
            .map_err(|_| refused(E::AdmInternal))?,
        effects,
    };
    // Keep the projection through the delivery journal's 24-hour grace,
    // including the request's allowed clock lead beyond the five-minute TTL.
    sqlx::query(
        "DELETE FROM game_admin_disconnect_previews WHERE operation_id IN (
            SELECT operation_id FROM game_admin_disconnect_previews
            WHERE expires_at <= clock_timestamp() - interval '24 hours 1 minute'
            ORDER BY expires_at LIMIT 32
        )",
    )
    .execute(&mut *tx)
    .await
    .map_err(write_error)?;
    sqlx::query(
        "INSERT INTO game_admin_disconnect_previews
            (operation_id, request_id, binding, token, snapshot_digest, preview)
         VALUES ($1::text::uuid, $2::text::uuid, $3, $4, $5, $6)",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .bind(binding)
    .bind(&preview.digest)
    .bind(snapshot)
    .bind(sqlx::types::Json(&preview))
    .execute(tx)
    .await
    .map_err(write_error)?;
    Ok(preview)
}

async fn consume_preview(
    tx: &mut PgConnection,
    params: &CharacterDisconnectParams,
    snapshot: &str,
) -> Result<(), Reply> {
    let consumed = sqlx::query(
        "UPDATE game_admin_disconnect_previews SET consumed = true
          WHERE token = $1 AND snapshot_digest = $2 AND expires_at > clock_timestamp() AND NOT consumed",
    ).bind(&params.preview_digest).bind(snapshot).execute(tx).await.map_err(write_error)?;
    if consumed.rows_affected() != 1 {
        return Err(refused(E::AdmPreviewStale));
    }
    Ok(())
}

async fn record_offline(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    binding: &str,
    session: DisconnectedSession,
) -> Result<Reply, Reply> {
    let r = &envelope.request;
    let result =
        NodeResult::CharacterSessionDisconnect(CharacterDisconnectResult::AlreadyOffline {
            session,
        });
    let (ledger_id, completed_at) = append_ledger(tx, envelope, &result).await?;
    let receipt = NodeReceipt {
        ledger_id,
        completed_at,
        preview_revision: None,
        result,
        preview: None,
        operation_id: r.admin_operation_id.clone(),
        request_id: r.request_id.clone(),
    };
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
         VALUES($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(&receipt.operation_id)
    .bind(&receipt.request_id)
    .bind(binding)
    .bind(sqlx::types::Json(&receipt))
    .execute(tx)
    .await
    .map_err(write_error)?;
    Ok(Reply::Completed {
        receipt: Box::new(receipt),
    })
}

async fn capture_live(
    tx: &mut PgTransaction<'_>,
    envelope: &NodeAdminRequest,
    binding: &str,
    session: &DisconnectedSession,
) -> Result<(), Reply> {
    let r = &envelope.request;
    let canonical = signed_bytes(r).map_err(|_| refused(E::AdmInvalidParams))?;
    let params_digest = digest(&r.params).map_err(|_| refused(E::AdmInvalidParams))?;
    sqlx::query(
        "INSERT INTO game_admin_disconnect_pending
            (operation_id, request_id, session_id, session_generation, binding, params_digest, canonical_request, agent_id)
         VALUES ($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::numeric,$5,$6,$7,$8)",
    )
    .bind(&r.admin_operation_id).bind(&r.request_id).bind(session.active_session_id.as_str())
    .bind(session.session_generation.as_str()).bind(binding).bind(params_digest).bind(canonical)
    .bind(&envelope.agent_id).execute(&mut **tx).await.map_err(write_error)?;
    let changed = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
            SET security_revoked = true, reconnect_proof_hash = NULL, reconnect_proof_expires_at = NULL,
                reconnect_proof_generation = NULL, reconnect_proof_channel_id = NULL
          WHERE game_session_id = $1::text::uuid AND current_generation = $2::text::numeric
            AND session_state IN (1, 2) AND NOT security_revoked",
    )
    .bind(session.active_session_id.as_str()).bind(session.session_generation.as_str())
    .execute(&mut **tx).await.map_err(write_error)?;
    if changed.rows_affected() != 1 {
        return Err(refused(E::AdmPreviewStale));
    }
    Ok(())
}
