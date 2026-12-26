//! PAR-M10: underwater ground drowns a character who steps onto it.
//!
//! Crystal `data/scripts/movements/drowning.lua` at
//! `201189f871d23597b82caf88fd611454a2ddefb8` (Canary
//! `47dfd51f45280a59a1d3e50ba7edd573d7234446` holds the same script) registers StepIn and
//! StepOut on twelve ground ids. StepIn adds a drown condition unless the head slot holds a
//! diving helmet; StepOut removes drown and haste. The damage and the interval follow Global, not
//! Crystal: TibiaWiki `Helmet_of_the_Deep` revision 1148766 states "5 times 20 Drowning
//! damage kicking in after four seconds", and `Drowning` revision 854368 states 20 damage
//! every 4 seconds. The helmet protection is the equipment `SUPPRESS_DROWN` suppression,
//! which the condition store answers with `Immune`.
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
#[allow(unused_imports)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_domain::domain::condition::{
    ConditionType, ConditionValues, ConflictKey, DotElement,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::Digest;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::is_environment_drown;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::{DROWN_DEFINITION_KEY, DROWN_SOURCE, drown_definition};

/// The ground ids Crystal `drowning.lua` registers (5404-5409, 5743, 5764, 8755-8757, 9291).
pub(in crate::gameplay_transport) const UNDERWATER_GROUND_IDS: [u16; 12] = [
    5404, 5405, 5406, 5407, 5408, 5409, 5743, 5764, 8755, 8756, 8757, 9291,
];

/// Whether the bundle ground of `position` is one of [`UNDERWATER_GROUND_IDS`].
pub(in crate::gameplay_transport) fn underwater(
    map: &BundleMap,
    position: MovementLocalPosition,
) -> bool {
    let Some(pos) = (|| {
        Some(TilePos {
            x: position.x.try_into().ok()?,
            y: position.y.try_into().ok()?,
            floor: i8::try_from(position.floor).ok()?.checked_neg()?,
        })
    })() else {
        return false;
    };
    map.overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|tile| tile.ground())
        .and_then(|(ordinal, id)| map.facts.base_entry(pos, ordinal, id))
        .is_some_and(|entry| UNDERWATER_GROUND_IDS.contains(&entry.appearance_id))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "underwater_drown_tests.rs"]
mod tests;
