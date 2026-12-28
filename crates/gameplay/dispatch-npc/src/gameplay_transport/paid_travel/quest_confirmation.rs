//! A pending paid quote retains its existing fenced confirmation owner.
use super::*;

impl<H: NpcHost> NpcOwner<'_, '_, '_, '_, H> {
    pub fn has_pending_paid_confirmation(
        &self,
        command: UseCommand,
        intent: &NpcTalkIntent,
        context: &(u64, u64, String),
        received_at: SemanticTimeMicros,
    ) -> bool {
        let text = intent.text.trim().to_ascii_lowercase();
        let Some(fence) = command.item_fence else {
            return false;
        };
        self.host
            .newhaven_travel()
            .paid_prompts
            .lock()
            .is_ok_and(|prompts| {
                prompts.get(&command.game_session_id).is_some_and(|prompt| {
                    (text == "yes" || prompt.matches_source_confirmation(&text))
                        && prompt.matches_confirmation(
                            intent.npc_actor,
                            context,
                            fence,
                            received_at.get(),
                        )
                })
            })
    }
}
