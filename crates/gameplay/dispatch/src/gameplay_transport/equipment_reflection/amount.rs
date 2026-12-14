use super::{
    ChannelRuntimeV1, ChannelSpellStates, ExactActorRef, GameSessionId, SemanticTimeMicros,
};
use crate::gameplay_transport::prey;

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn scale_equipment_reflection(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        race: &str,
        reflected: u32,
        now: SemanticTimeMicros,
    ) -> u32 {
        if reflected == 0 {
            return 0;
        }
        // Crystal game.cpp:7302-7315,7397-7398 and combat.cpp:909-915
        // apply Damage Prey to the already capped reflected hit.
        let percent = self.prey_percent(runtime, target, session, race, 1, now.get());
        let amount = prey::damage(i64::from(reflected), percent);
        let amount = if self.elite_bounty(runtime, target, session, race) {
            oteryn_gameplay_combat_rules::elite_bounty::outgoing_component(amount)
        } else {
            amount
        };
        u32::try_from(amount).unwrap_or(u32::MAX)
    }
}
