//! Core part of `gameplay_transport::equipment_reflection::amount`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelRuntimeV1;
use super::ChannelSpellStates;
use super::ExactActorRef;
use super::GameSessionId;
use super::SemanticTimeMicros;
use crate::gameplay_transport::prey;
use oteryn_gameplay_combat_rules::elite_bounty;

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
        let amount = u32::try_from(prey::damage(i64::from(reflected), percent)).unwrap_or(u32::MAX);
        if self.elite_bounty(runtime, target, session, race) {
            elite_bounty::outgoing(amount)
        } else {
            amount
        }
    }
}
