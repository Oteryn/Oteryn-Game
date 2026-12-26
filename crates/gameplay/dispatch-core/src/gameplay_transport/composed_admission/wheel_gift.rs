//! Core part of `gameplay_transport::composed_admission::wheel_gift`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn load_wheel_gift(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.load_wheel_gift_for_transport(actor, session, None)
            .await
    }

    pub async fn load_wheel_gift_for_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(state) = states.get(&runtime, actor, session) else {
                return false;
            };
            if state.wheel_gift_loaded() {
                return true;
            }
        }
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        if generation.is_some_and(|generation| generation != fence.connection_generation.get()) {
            return false;
        }
        let Ok(remaining) = self
            .root
            .read_character_wheel_gift(self.character, fence.character_id)
            .await
        else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if generation.is_some_and(|generation| {
            !states.current_cooldown_transport(actor, session, generation)
        }) {
            return false;
        }
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return false;
        };
        if state.wheel_gift_loaded() {
            return true;
        }
        if !state.restore_wheel_gift(remaining, self.owner_now().get()) {
            return false;
        }
        state.install_wheel_gift_spellbook(self.spells);
        true
    }
}
