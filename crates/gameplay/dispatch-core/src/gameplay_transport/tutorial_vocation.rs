//! Core part of `gameplay_transport::tutorial_vocation`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn tutorial_vocation_in_area(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: &crate::durability::character_progression::CurrentCharacterGameplayFence,
    ) -> Option<bool> {
        if self.states.spell_states.lock().await.is_dead(actor) {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || runtime.player_control_facts(actor, session).is_err()
        {
            return None;
        }
        let at = runtime.read_actor_position(actor).ok()?;
        Some(super::tutorial_session::tutorial_cell(at.position()))
    }
}
