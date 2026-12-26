//! Copied creature scripts that add, move or heal creatures of the Channel. Crystal 201189f8
//! data-global/scripts/quests: forgotten_knowledge/creaturescripts_thorn_knight_death.lua:12-28,
//! heart_of_destruction/creaturescripts_charging_out_death.lua:3-12,
//! heart_of_destruction/creaturescripts_charged_anomaly_death.lua:6-30,
//! heart_of_destruction/creaturescripts_anomaly_transform.lua and the ferumbras_ascension
//! disgusting_ooze_death, bone_capsule and possessed_tree scripts. Their say lines are not copied.
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;

use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::death_scripts::CHARGED_ANOMALY;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::death_scripts::DeathScripts;

pub(in crate::gameplay_transport) fn is_death_script(event: &str) -> bool {
    matches!(
        event,
        "ThornKnightDeath"
            | "ChargingOutDeath"
            | "ChargedAnomalyDeath"
            | "DisgustingOozeDeath"
            | "BoneCapsule"
            | "PossessedTree"
    )
}

/// The fixed donor tiles of a script that does not only spawn where its creature died.
pub(in crate::gameplay_transport) fn donor_positions(
    creature: &str,
) -> Option<(PinnedActivitySourceRoom, &'static [[i32; 3]])> {
    match creature {
        "oteryn:creature.charging_outburst" => Some((
            PinnedActivitySourceRoom::CallbackOutburst,
            &[[32234, 31285, 14]],
        )),
        CHARGED_ANOMALY => Some((
            PinnedActivitySourceRoom::CallbackAnomaly,
            &[[32271, 31249, 14]],
        )),
        // The new capsule, then the tile of Ragiaz.
        "oteryn:creature.bone_capsule" => Some((
            PinnedActivitySourceRoom::CallbackRagiaz,
            &[[33485, 32333, 14], [33487, 32333, 14]],
        )),
        _ => None,
    }
}
