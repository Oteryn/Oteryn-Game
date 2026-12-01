use super::{ComposedFreshAdmission, GameSessionId, quest_dialogue::Context};

pub(super) use oteryn_gameplay_dispatch_npccmd::reward_offers::offer_topic::{
    CYCLOPS, keyword, waiting_reply,
};

/// An admitted service entering at topic zero supersedes the previous quote.
pub(super) fn retire_cyclops_offer(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    context: &Context,
    text: &str,
) -> Option<()> {
    if context.2 != CYCLOPS {
        return Some(());
    }
    if matches!(
        text,
        "forge royal steel"
            | "dragon slayer trial"
            | "dragon slayer report"
            | "forging friendship"
            | "deliver skirts"
    ) {
        let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        let state = &mut sessions.get_mut(&session)?.quest_dialogue;
        if !state.retire_for_source(context) {
            return None;
        }
    }
    Some(())
}
