//! Reward-boss participation captured from committed combat receipts, under the runtime lock.
//! Crystal 201189f `data/scripts/systems/reward_chest.lua:141-171` credits damage from the
//! boss and healing another active participant. Damage dealt is frozen from the carrier's
//! existing per-creature ledger, so the reward path cannot invent or reroll damage shares.

#[cfg(test)]
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::boss_reward_contribution::reward_boss;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::boss_reward_contribution::FrozenBossDeath;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::boss_reward_contribution::FrozenBossParticipant;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "boss_reward_contribution_tests.rs"]
mod tests;
