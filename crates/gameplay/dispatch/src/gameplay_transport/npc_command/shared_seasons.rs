use super::*;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::UseCommand};
use oteryn_gameplay_world_change::owner::seasonal::{Season, seasons};

pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &NpcTalkIntent,
) -> Option<(&'static Season, bool)> {
    let claim = match intent.text.trim().to_ascii_lowercase().as_str() {
        "reward" => true,
        "mission" => false,
        _ => return None,
    };
    let (_, _, npc) = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        session,
        intent,
    )?;
    seasons()
        .iter()
        .find(|season| season.claim_npc == npc)
        .map(|season| (season, claim))
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    (season, claim): (&'static Season, bool),
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let Some(fence) = command.item_fence else {
        return rejected();
    };
    let _revision = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    let Ok(Some(current)) = admission.current_quest_fence(command.game_session_id).await else {
        return rejected();
    };
    if current.item_fence() != fence {
        return rejected();
    }
    {
        let runtime = admission.runtime.lock().await;
        if !prepare(admission, &runtime, actor, command.game_session_id, intent)
            .is_some_and(|(current, action)| current.key == season.key && action == claim)
        {
            return rejected();
        }
    }
    let outcome = admission
        .root
        .seasonal_journal(admission.character, admission.holder, fence, season, claim)
        .await;
    let Ok(outcome) = outcome else {
        return rejected();
    };
    NpcConversations::bank_reply(intent, outcome.text().into())
}
