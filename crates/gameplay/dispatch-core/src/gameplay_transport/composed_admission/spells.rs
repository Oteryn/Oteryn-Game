//! Core part of `gameplay_transport::composed_admission::spells`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// ATTACK-0 §4 (as amended by #2106): a cast that applied `pacified` to its caster clears
    /// the caster's held target before the intent's completion is answered.
    pub async fn settle_pacified_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        self.states.attack.lock().await.settle_pacified_target(
            &runtime,
            &states,
            actor,
            game_session_id,
        );
    }
}
