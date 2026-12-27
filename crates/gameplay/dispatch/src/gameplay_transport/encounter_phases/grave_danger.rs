//! Grave Danger boss mechanics on the source boss lever (Crystal grave_danger scripts).
#[cfg(test)]
#[allow(unused_imports)]
use super::stage::Cue;
use super::*;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::world_callbacks::GraveDanger;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::{FREE, Feedback, boss_health, opposed_pairs};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::Grave;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::{Hit, mix};

#[cfg(test)]
pub(in crate::gameplay_transport) async fn use_relic(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    map: &BundleMap,
    pos: TilePos,
    placement_key: u64,
) -> Option<()> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::grave_danger::use_relic(
        &owner.quests(),
        actor,
        session,
        map,
        pos,
        placement_key,
    )
    .await
}

#[cfg(test)]
#[path = "grave_danger_tests.rs"]
mod tests;
