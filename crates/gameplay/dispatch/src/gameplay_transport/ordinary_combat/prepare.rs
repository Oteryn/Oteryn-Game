//! Source, spatial, legality and payment phases of ordinary cast preparation.
#[cfg(test)]
use super::*;

#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::cursor_point;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::Aim;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::{aim, aimed_origin};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "aim_tests.rs"]
mod aim_tests;
