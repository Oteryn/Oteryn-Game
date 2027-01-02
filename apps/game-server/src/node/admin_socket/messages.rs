//! Operator notices to the live connections of this node's Channels. A message to one player goes
//! to the Channel that holds the session; a broadcast goes to every Channel of the node.
//!
//! The receipt, ledger entry and attempt are written before the notice is
//! enqueued, and the transaction that holds the custody, session and authority
//! fences commits right after it. A refused publication shows nothing and
//! rolls back. A failed commit after a publication is an unknown outcome.
use super::{
    CURRENT_KICK_SESSIONS, Scope, authority_deadline_elapsed, check_channel_custody,
    raid::auth_error, read_error, refused, write_error,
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
    /// The other Channels of this node. Only the one that serves World commands has them.
    others: Vec<Context<'a>>,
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
            others: Vec::new(),
        })
    }

    /// Whether the connection of this session is in this Channel now.
    pub(super) fn holds(&self, session: GameSessionId, generation: u64) -> bool {
        self.owner
            .recipients(&ChannelNotice {
                scope: self.scope,
                generation: self.generation,
                publication_id: [0; 16],
                target: Some((session, generation)),
                text: "",
            })
            .is_ok_and(|connections| connections == 1)
    }

    fn channel_id(&self) -> Option<String> {
        self.scope.channel_id().map(|id| uuid_text(id.as_bytes()))
    }

    fn each(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(&self.others)
    }
}

/// Gives the first Channel the message owners of the others, so that it serves a broadcast for the
/// whole node.
pub(in crate::node) fn join(channels: &mut [super::channels::ChannelAdmin<'_, '_, '_>]) {
    let Some((first, others)) = channels.split_first_mut() else {
        return;
    };
    let others: Option<Vec<_>> = others
        .iter()
        .map(|channel| {
            let context = channel.scope.messages.as_ref()?;
            Some(Context {
                runtime: context.runtime,
                owner: context.owner.clone(),
                scope: context.scope,
                generation: context.generation,
                others: Vec::new(),
            })
        })
        .collect();
    // A Channel without an owner cannot be reached, so then no broadcast is served.
    first.scope.messages = first
        .scope
        .messages
        .take()
        .zip(others)
        .map(|(context, others)| Context { others, ..context });
}

/// A planned notice, published only after its receipt is written.
pub(super) struct Planned {
    publication_id: [u8; 16],
    target: Option<(GameSessionId, u64)>,
    text: String,
    /// The connections that the notice reaches in each Channel, in the order of
    /// [`Context::each`]. A notice to one player has only the Channel of that player.
    recipients: Vec<u32>,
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
    if planned.recipients != [1] {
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
    for other in &context.others {
        let channel = other.channel_id().ok_or_else(|| refused(E::AdmInternal))?;
        check_channel_custody(tx, scope, &channel, other.generation.get()).await?;
    }
    // Without a selected node the target is the whole World, which a part of its Channels
    // cannot satisfy.
    let held: Vec<_> = context.each().filter_map(Context::channel_id).collect();
    if request.target.node_id.is_none() && channels_beside(tx, &scope.world, &held).await? {
        return Err(refused(E::AdmTargetUnavailable));
    }
    let planned = plan(context, request, params, None)?;
    let recipients = planned
        .recipients
        .iter()
        .try_fold(0_u32, |sum, reached| sum.checked_add(*reached))
        .ok_or_else(|| refused(E::AdmInternal))?;
    Ok((
        NodeResult::WorldBroadcast(BroadcastResult { recipients }),
        planned,
    ))
}

/// Whether another Channel of the World runs too.
pub(super) async fn other_channels(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
) -> Result<bool, Reply> {
    channels_beside(tx, &scope.world, std::slice::from_ref(&scope.channel)).await
}

/// Whether a Channel of the World runs that is none of these.
async fn channels_beside(
    tx: &mut PgConnection,
    world: &str,
    channels: &[String],
) -> Result<bool, Reply> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments
          WHERE scope_kind=1 AND state=1 AND world_id=$1::text::uuid
            AND channel_id<>ALL($2::text[]::uuid[]))",
    )
    .bind(world)
    .bind(channels)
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
        recipients: Vec::new(),
    };
    let channels = if target.is_some() { 1 } else { usize::MAX };
    planned.recipients = context
        .each()
        .take(channels)
        .map(|context| context.owner.recipients(&planned.notice(context)))
        .collect::<Result<_, _>>()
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
    enqueue(context, planned)
}

/// Shows the notice in every Channel of the plan. Nothing is shown when the first Channel
/// refuses. A later refusal follows a notice that players see already, so its outcome is unknown:
/// nothing is recorded, and the same operation sent again reaches only the Channels still missing.
fn enqueue(context: &Context<'_>, planned: &Planned) -> Result<(), Reply> {
    // A busy Channel is the usual refusal, so the others are asked before anything is shown.
    if planned.recipients.len() > 1
        && context
            .others
            .iter()
            .any(|other| other.runtime.try_lock().is_err())
    {
        return Err(refused(E::AdmBusy));
    }
    for (index, (context, recipients)) in context.each().zip(&planned.recipients).enumerate() {
        publish_channel_broadcast(
            &context.owner,
            context.runtime,
            &planned.notice(context),
            *recipients,
        )
        .map_err(|error| match index {
            0 => publication_error(error),
            _ => Reply::IssuedUnknown,
        })?;
    }
    Ok(())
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
        for context in context.each() {
            context.owner.forget(publication_id);
        }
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
            others: Vec::new(),
        }),
        saves: None,
    };
    h.root.await_ready().await?;
    Ok(super::execute(&h.root, &scope, envelope).await)
}
