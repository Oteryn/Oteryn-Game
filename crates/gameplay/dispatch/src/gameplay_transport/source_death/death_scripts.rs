//! Copied creature scripts that add, move or heal creatures of the Channel. Crystal 201189f8
//! data-global/scripts/quests: forgotten_knowledge/creaturescripts_thorn_knight_death.lua:12-28,
//! heart_of_destruction/creaturescripts_charging_out_death.lua:3-12,
//! heart_of_destruction/creaturescripts_charged_anomaly_death.lua:6-30,
//! heart_of_destruction/creaturescripts_anomaly_transform.lua and the ferumbras_ascension
//! disgusting_ooze_death, bone_capsule and possessed_tree scripts. Their say lines are not copied.
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::death_scripts::DeathScripts;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::death_scripts::SCRIPTS;

pub(in crate::gameplay_transport) fn is_death_script(event: &str) -> bool {
    SCRIPTS.events.contains(&event)
}

/// The fixed donor tiles of a script that does not only spawn where its creature died.
pub(in crate::gameplay_transport) fn donor_positions(
    creature: &str,
) -> Option<(PinnedActivitySourceRoom, &'static [[i32; 3]])> {
    match creature {
        key if key == SCRIPTS.charging_outburst => Some((
            PinnedActivitySourceRoom::CallbackOutburst,
            &SCRIPTS.outburst_tile,
        )),
        key if key == SCRIPTS.charged_anomaly => Some((
            PinnedActivitySourceRoom::CallbackAnomaly,
            &SCRIPTS.anomaly_transform_tiles[4..],
        )),
        // The new capsule, then the tile of Ragiaz.
        key if key == SCRIPTS.bone_capsule => Some((
            PinnedActivitySourceRoom::CallbackRagiaz,
            &SCRIPTS.ragiaz_tiles,
        )),
        _ => None,
    }
}
