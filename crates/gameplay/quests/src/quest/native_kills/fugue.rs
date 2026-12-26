//! Crystal 201189f, creaturescripts_fugue_kill.lua:4-9.
//! Uses the existing most-damage principal and observed source PartySnapshot.
use super::{Counter, QuestComparison, QuestEffect, QuestEffectKind};
use crate::quest::rule_bindings::KILLS;

pub(super) const MISSION: &str = KILLS.mission;
pub(super) const SPAWNED: &str = KILLS.spawned;
pub(super) fn counters() -> &'static [Counter] {
    &super::table::get().fugue
}
pub(super) fn matches(counter: &Counter) -> bool {
    counters()
        .iter()
        .any(|entry| entry.transition == counter.transition)
}
pub(super) fn effects() -> Vec<QuestEffect> {
    vec![
        QuestEffect {
            track: MISSION.into(),
            from: QuestComparison::Eq(KILLS.fugue_from),
            effect: QuestEffectKind::Set(KILLS.fugue_to),
        },
        QuestEffect {
            track: SPAWNED.into(),
            from: QuestComparison::Any,
            effect: QuestEffectKind::Set(KILLS.spawn_reset),
        },
    ]
}
