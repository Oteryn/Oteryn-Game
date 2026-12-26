//! Owner qualification, spatial facts, preview and live native combat phases.
use super::*;
#[cfg(test)]
use crate::spell::native::CompiledNativeSpellPlanExt;
#[cfg(test)]
use oteryn_gameplay_spell_rules::native_actor_states::EquipmentFacts;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{native_aim, qualify_magnitude};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{paid_combat, wheel_combat_footprint};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{prepare_from_owners};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::preparation::{prepare_strike_due};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "aim_tests.rs"]
mod aim_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "weapon_damage_tests.rs"]
mod weapon_damage_tests;
