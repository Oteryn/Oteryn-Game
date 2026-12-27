//! Live adapter for D.1.3. The planner owns timing/formulas; the existing
//! compositor owns payment, magnitude, presentation and retained timer installation.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::delayed_strikes::combat;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::delayed_strikes::{cues, held_target, paid, requests};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::delayed_strikes::facts;

#[path = "delayed_strikes/grenade.rs"]
pub(super) mod grenade;
