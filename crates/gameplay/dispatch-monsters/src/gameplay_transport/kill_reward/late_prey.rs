//! Settles the Prey that a kill was taken without; the waits are in the core part.

use crate::foundation::CreatureDeathOccurrenceKey;
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::PreyAtDeath;
use std::time::Instant;

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Before the kill `death` is settled. False: its player's Prey is still being read.
    pub async fn late_prey_is_settled(&self, death: CreatureDeathOccurrenceKey) -> bool {
        let queue = self.states.attack.lock().await.kills().clone();
        if !queue.waits_for_prey(death) {
            return true;
        }
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        queue.settle_late_prey(death, Instant::now(), |entry| {
            let principal = entry.facts.principal;
            if states.prey_is_late(principal.session) {
                return PreyAtDeath::Late;
            }
            let at = entry
                .activity_observed_at
                .map_or(entry.facts.death_at_ms.saturating_mul(1_000), |at| at.get());
            let (actor, session) = (principal.actor, principal.session);
            PreyAtDeath::Known {
                checkpoint: states.prey_kill_checkpoint(
                    &runtime,
                    actor,
                    session,
                    &entry.creature,
                    at,
                ),
                loot_percent: states.prey_percent(&runtime, actor, session, &entry.creature, 4, at),
            }
        })
    }
}
