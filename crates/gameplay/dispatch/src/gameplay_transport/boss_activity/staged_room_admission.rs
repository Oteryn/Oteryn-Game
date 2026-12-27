//! Admission policy shared by Crystal 201189f8's two staged levers.
//! See actions/bosses_levers/{magma_bubble,timira_the_many-headed}.lua:2-11,
//! data/libs/functions/boss_lever.lua:63-70 and config.lua.dist:658-659.
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::staged_room_admission::{matches_source_policy};
