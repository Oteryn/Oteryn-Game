//! Operator notices to the live connections of this node's Channel.
//!
//! The receipt, ledger entry and attempt are written before the notice is
//! enqueued, and the transaction that holds the custody, session and authority
//! fences commits right after it. A refused publication shows nothing and
//! rolls back. A failed commit after a publication is an unknown outcome.
use super::{
    CURRENT_KICK_SESSIONS, Scope, authority_deadline_elapsed, raid::auth_error, read_error,
    refused, write_error,
};
use crate::foundation::{
    ChannelRuntimeV1, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::gameplay_transport::gameplay_drain::GameplayDrain;
use crate::gameplay_transport::{ChannelBroadcastRefusal, ChannelMessages, ChannelNotice};
use crate::node::broadcast::publish_channel_broadcast;
use crate::node::{config::AdminConfig, raid_scheduler::RaidScheduler, uuid_bytes, uuid_text};
use oteryn_admin_contracts::{
    BroadcastResult, ErrorCode as E, MessageParams, MessageResult, NodeAdminReply as Reply,
    NodeReceipt, NodeResult, Operation, Request,
};
use oteryn_gameplay_durability::admin_effects::{Attempt, authorize_effect};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgTransaction};
use tokio::sync::Mutex;

/// The client's server-message text limit in UTF-8 bytes.
const MAX_TEXT_BYTES: usize = 255;

pub(in crate::node) struct Context<'a> {
    runtime: &'a Mutex<ChannelRuntimeV1>,
    owner: ChannelMessages,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
}

impl<'a> Context<'a> {
    pub(in crate::node) fn from_config(
        scheduler: &RaidScheduler<'a, '_, '_>,
        config: Option<&AdminConfig>,
        drain: &GameplayDrain,
    ) -> Option<Self> {
        config?;
        Some(Self {
            runtime: scheduler.runtime,
            owner: drain.messages().clone(),
            scope: RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel),
            generation: ScopeOwnershipGeneration::new(scheduler.generation).ok()?,
        })
    }
}

/// A planned notice, published only after its receipt is written.
pub(super) struct Planned {
    publication_id: [u8; 16],
    target: Option<(GameSessionId, u64)>,
    text: String,
    recipients: u32,
}

impl Planned {
    fn notice<'t>(&'t self, context: &Context<'_>) -> ChannelNotice<'t> {
        ChannelNotice {
            scope: context.scope,
            generation: context.generation,
            publication_id: self.publication_id,
            target: self.target,
            text: &self.text,
        }
    }
}

pub(super) async fn plan_player(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: MessageParams,
    attempt: Attempt,
) -> Result<(NodeResult, Planned), Reply> {
    let context = admit(scope, request, &params, Operation::PlayerMessage, attempt)?;
    let character = request
        .target
        .character_id
        .as_deref()
        .filter(|id| uuid_bytes(id).is_some())
        .ok_or_else(|| refused(E::AdmInvalidParams))?;
    let node = uuid_text(scope.registration.node_id().as_bytes());
    let mut target = serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
    target["node_id"] = json!(node);
    target["channel_id"] = json!(scope.channel);
    authorize_effect(tx, request_json, &[target])
        .await
        .map_err(auth_error)?;
    // The row lock keeps this session and connection generation current until
    // the commit, so no replacement can take the message.
    let current: Vec<(String, String)> = sqlx::query_as(CURRENT_KICK_SESSIONS)
        .bind(character)
        .bind(&scope.world)
        .bind(&scope.channel)
        .bind(node)
        .bind(scope.registration.registration_revision().to_string())
        .fetch_all(tx)
        .await
        .map_err(read_error)?;
    let (session, generation) = match current.as_slice() {
        [] => return Err(refused(E::AdmTargetNotFound)),
        [current] => current,
        _ => return Err(refused(E::AdmPreconditionFailed)),
    };
    let session = uuid_bytes(session)
        .and_then(|bytes| GameSessionId::decode(&bytes).ok())
        .ok_or(Reply::ReadFailed)?;
    let generation: u64 = generation.parse().map_err(|_| Reply::ReadFailed)?;
    let planned = plan(context, request, params, Some((session, generation)))?;
    if planned.recipients != 1 {
        return Err(refused(E::AdmTargetUnavailable));
    }
    Ok((
        NodeResult::PlayerMessage(MessageResult { delivered: true }),
        planned,
    ))
}

pub(super) async fn plan_world(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: MessageParams,
    attempt: Attempt,
) -> Result<(NodeResult, Planned), Reply> {
    let context = admit(scope, request, &params, Operation::WorldBroadcast, attempt)?;
    let target = serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
    authorize_effect(tx, request_json, &[target])
        .await
        .map_err(auth_error)?;
    // This node owns one Channel. Without a selected node the target is the
    // whole World, which a part of its Channels cannot satisfy.
    if request.target.node_id.is_none() && other_channels(tx, scope).await? {
        return Err(refused(E::AdmTargetUnavailable));
    }
    let planned = plan(context, request, params, None)?;
    Ok((
        NodeResult::WorldBroadcast(BroadcastResult {
            recipients: planned.recipients,
        }),
        planned,
    ))
}

/// Whether another Channel of the World runs too.
pub(super) async fn other_channels(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
) -> Result<bool, Reply> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments
          WHERE scope_kind=1 AND state=1 AND world_id=$1::text::uuid
            AND channel_id<>$2::text::uuid)",
    )
    .bind(&scope.world)
    .bind(&scope.channel)
    .fetch_one(tx)
    .await
    .map_err(read_error)
}

fn admit<'s, 'a>(
    scope: &'s Scope<'a>,
    request: &Request,
    params: &MessageParams,
    operation: Operation,
    attempt: Attempt,
) -> Result<&'s Context<'a>, Reply> {
    if attempt == Attempt::ConflictRecorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    if attempt != Attempt::Registered || request.actor.permission != operation.permission() {
        return Err(refused(E::AdmForbidden));
    }
    if request.reason.is_none() {
        return Err(refused(E::AdmControlMissing));
    }
    // ADM-G4 has not qualified a dry run or a preview for these commands.
    if request.dry_run || params.preview_digest.is_some() {
        return Err(refused(E::AdmPreconditionFailed));
    }
    if params.text.as_str().len() > MAX_TEXT_BYTES {
        return Err(refused(E::AdmInvalidParams));
    }
    scope
        .messages
        .as_ref()
        .ok_or_else(|| refused(E::AdmTargetUnavailable))
}

fn plan(
    context: &Context<'_>,
    request: &Request,
    params: MessageParams,
    target: Option<(GameSessionId, u64)>,
) -> Result<Planned, Reply> {
    let mut planned = Planned {
        publication_id: uuid_bytes(&request.admin_operation_id)
            .ok_or_else(|| refused(E::AdmInvalidParams))?,
        target,
        text: params.text.as_str().to_owned(),
        recipients: 0,
    };
    planned.recipients = context
        .owner
        .recipients(&planned.notice(context))
        .map_err(publication_error)?;
    Ok(planned)
}

/// The last step before the commit. The deferred authority deadline is checked
/// first, so an expired command shows nothing.
pub(super) async fn publish(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    planned: &Planned,
) -> Result<(), Reply> {
    let context = scope
        .messages
        .as_ref()
        .ok_or_else(|| refused(E::AdmTargetUnavailable))?;
    sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut **tx)
        .await
        .map_err(|error| {
            if authority_deadline_elapsed(&error) {
                refused(E::AdmExpired)
            } else {
                write_error(error)
            }
        })?;
    publish_channel_broadcast(
        &context.owner,
        context.runtime,
        &planned.notice(context),
        planned.recipients,
    )
    .map_err(publication_error)
}

fn publication_error(error: ChannelBroadcastRefusal) -> Reply {
    refused(match error {
        ChannelBroadcastRefusal::Busy => E::AdmBusy,
        ChannelBroadcastRefusal::StaleScope | ChannelBroadcastRefusal::PublicationRefused => {
            E::AdmTargetUnavailable
        }
    })
}

/// Whether this receipt belongs to a notice that is visible before its commit.
pub(super) fn shown(receipt: &NodeReceipt) -> bool {
    matches!(
        receipt.result,
        NodeResult::PlayerMessage(_) | NodeResult::WorldBroadcast(_)
    )
}

/// Release the in-memory replay guard of a notice whose receipt is durable.
pub(super) fn settle(scope: &Scope<'_>, receipt: &NodeReceipt) {
    if shown(receipt)
        && let Some(context) = &scope.messages
        && let Some(publication_id) = uuid_bytes(&receipt.operation_id)
    {
        context.owner.forget(publication_id);
    }
}

#[cfg(test)]
pub(crate) async fn dispatch_messages_fixture(
    h: &crate::bestiary_postgres_harness::Harness,
    runtime: &Mutex<ChannelRuntimeV1>,
    owner: &ChannelMessages,
    envelope: oteryn_admin_contracts::NodeAdminRequest,
) -> crate::bestiary_postgres_harness::TestResult<Reply> {
    let assignment = crate::bestiary_postgres_harness::scope()?;
    let channel = assignment.channel_id().ok_or("test channel missing")?;
    let scope = Scope {
        raid: None,
        spawn: None,
        world: uuid_text(assignment.world_id().as_bytes()),
        channel: uuid_text(channel.as_bytes()),
        registration: h.node.fact(),
        generation: 1,
        staff_rename_recovery: None,
        value_changes: None,
        messages: Some(Context {
            runtime,
            owner: owner.clone(),
            scope: assignment,
            generation: ScopeOwnershipGeneration::new(1)?,
        }),
        saves: None,
    };
    h.root.await_ready().await?;
    Ok(super::execute(&h.root, &scope, envelope).await)
}
