//! Copied creature scripts that add, move or heal creatures of the Channel. Crystal 201189f8
//! data-global/scripts/quests: forgotten_knowledge/creaturescripts_thorn_knight_death.lua:12-28,
//! heart_of_destruction/creaturescripts_charging_out_death.lua:3-12,
//! heart_of_destruction/creaturescripts_charged_anomaly_death.lua:6-30,
//! heart_of_destruction/creaturescripts_anomaly_transform.lua and the ferumbras_ascension
//! disgusting_ooze_death, bone_capsule and possessed_tree scripts. Their say lines are not copied.

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::death_scripts::DeathScripts;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::death_scripts::is_death_script;
