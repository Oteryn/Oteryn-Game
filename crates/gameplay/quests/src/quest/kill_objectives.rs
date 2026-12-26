//! Character-owned native kill objectives, composed with the existing Quest catalogue.
//! The rows are in `content/quests/kill-objectives/r4_<name>.json`.
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};

mod table;
use table::Kind;
pub(super) use table::check;

crate::quest::native_facts::objects::facts!("kill-objectives.json",
    quest: &'static str => text,
    phase: &'static str => text,
    phase_maximum: i64 => i64,
);

pub const QUEST: &str = FACTS.quest;
pub const PHASE: &str = FACTS.phase;

#[derive(Clone, Copy, Debug)]
pub struct KillObjective {
    pub transition: &'static str,
    pub quest: &'static str,
    pub phase_track: &'static str,
    pub phase_before: i64,
    pub phase_after: i64,
    pub creature: &'static str,
    pub counter: Option<(&'static str, i64)>,
    pub minimum: (i32, i32, i16),
    pub maximum: (i32, i32, i16),
}

impl KillObjective {
    pub fn contains(self, x: i32, y: i32, floor: i16) -> bool {
        (self.minimum.0..=self.maximum.0).contains(&x)
            && (self.minimum.1..=self.maximum.1).contains(&y)
            && (self.minimum.2..=self.maximum.2).contains(&floor)
    }

    fn effects(self) -> Vec<QuestEffect> {
        let mut effects = Vec::new();
        if self.quest == QUEST {
            effects.push(QuestEffect {
                track: self.phase_track.into(),
                from: QuestComparison::Eq(self.phase_before),
                effect: QuestEffectKind::Set(self.phase_after),
            });
        }
        // The party kill writer checks the acceptance revision. A kill must
        // not advance that revision for other deaths already queued.
        if let Some((track, maximum)) = self.counter {
            effects.push(QuestEffect {
                track: track.into(),
                from: QuestComparison::Between(0, maximum - 1),
                effect: QuestEffectKind::Add(1),
            });
        }
        effects
    }
}

/// The rows of one kind in the kill-objective entry files, in the order written.
#[derive(Clone, Copy, Debug)]
pub struct Objectives(Kind);

/// The `objective` rows.
pub const OBJECTIVES: Objectives = Objectives(Kind::Objective);
/// The `party_hunt` rows.
pub const SPIKE_HUNTS: Objectives = Objectives(Kind::PartyHunt);

impl Objectives {
    fn rows(self) -> &'static [KillObjective] {
        match self.0 {
            Kind::Objective => &table::get().objectives,
            Kind::PartyHunt => &table::get().party_hunts,
        }
    }

    pub fn iter(self) -> std::slice::Iter<'static, KillObjective> {
        self.rows().iter()
    }
}

impl IntoIterator for Objectives {
    type Item = KillObjective;
    type IntoIter = std::iter::Copied<std::slice::Iter<'static, KillObjective>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter().copied()
    }
}

impl IntoIterator for &Objectives {
    type Item = &'static KillObjective;
    type IntoIter = std::slice::Iter<'static, KillObjective>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl std::ops::Index<usize> for Objectives {
    type Output = KillObjective;

    fn index(&self, index: usize) -> &KillObjective {
        &self.rows()[index]
    }
}

pub fn party_hunt(transition: &str) -> Option<&'static KillObjective> {
    SPIKE_HUNTS
        .iter()
        .find(|rule| rule.transition == transition)
}

pub fn binding(transition: &str) -> Option<KillObjective> {
    OBJECTIVES
        .into_iter()
        .find(|rule| rule.transition == transition)
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.into_values().collect::<Vec<_>>();
    let mut transitions = catalogue.transitions.into_values().collect::<Vec<_>>();
    tracks.push(QuestTrack {
        key: PHASE.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: FACTS.phase_maximum,
    });
    for rule in OBJECTIVES.into_iter().chain(SPIKE_HUNTS) {
        if rule.quest != QUEST {
            tracks.push(QuestTrack {
                key: rule.phase_track.into(),
                quest: rule.quest.into(),
                initial: 0,
                min: 0,
                max: rule.phase_after,
            });
        }
        if let Some((key, max)) = rule.counter {
            tracks.push(QuestTrack {
                key: key.into(),
                quest: rule.quest.into(),
                initial: 0,
                min: 0,
                max,
            });
        }
        transitions.push(QuestTransition {
            world_change: None,
            key: rule.transition.into(),
            quest: rule.quest.into(),
            effects: rule.effects(),
            completes: false,
            experience: None,
        });
    }
    QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|error| format!("native kill objective catalogue: {error:?}"))
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "fixtures require the valid embedded catalogue"
)]
#[path = "kill_objectives_tests.rs"]
mod tests;
