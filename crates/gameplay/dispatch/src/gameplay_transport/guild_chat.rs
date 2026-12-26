//! GUILD-CHAT-1 composition on the existing chat relay and Guild owner.
use super::chat_intent::host::AdmittedSession;
use crate::durability::{
    DurabilityError, DurabilityRoot, guild::GuildError, item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::ChannelRuntimeV1;
use oteryn_protocol_oteryn::chat::guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1;
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntentResult};

mod admission;
mod dequeue;
mod guests;
mod party;
mod send;
pub(super) mod wire;

/// A room line whose membership could not be read this time. It stays queued.
struct LineKept;

/// Only a failure that another turn can pass keeps a line: a busy holder, a pass that ran out of
/// time or a statement PostgreSQL asks to repeat. Every other failure drops the line, so one line
/// cannot block the queue for good.
fn custody_is_transient(error: &GuildError) -> bool {
    matches!(error, GuildError::Unavailable(error)
        if super::chat_intent::host::retryable_pvp(error))
}

/// A chat command is never parked, so a busy holder is waited for here, outside the runtime lock
/// that `step` takes. Only a refused checkout is repeated, before any SQL of this command.
async fn retry_custody<T, F, Fut>(
    root: &DurabilityRoot,
    stage: &'static str,
    step: F,
) -> Result<T, ChatDisposition>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Result<T, ChatDisposition>, DurabilityError>>,
{
    super::chat_intent::host::AdmissionRetryBudget::for_command(root)
        .retry_durability(stage, step)
        .await
        .unwrap_or(Err(ChatDisposition::ChatUnavailable))
}

/// The answer of one custody read, with a failure of the durable root kept for its retry.
fn custody_answer<T>(
    answer: Result<Option<T>, GuildError>,
) -> Result<Result<T, ChatDisposition>, DurabilityError> {
    match answer {
        Ok(Some(accepted)) => Ok(Ok(accepted)),
        Ok(None) => Ok(Err(ChatDisposition::NotAllowed)),
        Err(GuildError::Unavailable(error)) => Err(error),
        Err(_) => Ok(Err(ChatDisposition::ChatUnavailable)),
    }
}

fn result(disposition: ChatDisposition) -> ChatIntentResult {
    ChatIntentResult {
        disposition,
        wait_seconds: 0,
    }
}

fn qualified_fence(
    admitted: &AdmittedSession,
    runtime: &ChannelRuntimeV1,
) -> Option<CurrentCharacterItemFence> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_CHAT_GUILD_ROOM_V1)
    {
        return None;
    }
    qualified_chat_fence(admitted, runtime)
}

fn qualified_chat_fence(
    admitted: &AdmittedSession,
    runtime: &ChannelRuntimeV1,
) -> Option<CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    let binding = runtime.binding();
    let actor = admitted.runtime_actor?;
    if runtime.owner_fence().is_err()
        || !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
        || admitted.world_id != binding.world_id()
        || Some(admitted.channel_id) != binding.channel_id()
        || fence.runtime_scope != binding.runtime_scope()
        || fence.scope_ownership_generation != binding.scope_generation()
    {
        return None;
    }
    Some(fence)
}
