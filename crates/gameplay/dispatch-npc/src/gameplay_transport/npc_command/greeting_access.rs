//! Check both directed greetings and the first greeting from local chat.
use super::*;
use crate::durability::quest_state::greeting_access::for_npc;

pub(super) async fn allowed<H: NpcHost>(
    admission: &host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &NpcTalkIntent,
) -> bool {
    let rule = {
        let runtime = admission.runtime.lock().await;
        let Some(npc) =
            service_context::npc_in_talk_range(&runtime, actor, session, intent.npc_actor)
        else {
            return true;
        };
        let Some(rule) = for_npc(&npc.key) else {
            return true;
        };
        if !admission
            .host
            .chat()
            .npc_talk()
            .and_then(|book| book.get(&npc.key))
            .is_some_and(|entry| entry.matches_greeting(&intent.text))
        {
            return true;
        }
        rule
    };
    let Ok(Some(fence)) = admission.current_quest_fence(session).await else {
        return false;
    };
    admission
        .root
        .admits_quest_greeting(admission.character, fence.character_id, rule)
        .await
        .unwrap_or(false)
}
