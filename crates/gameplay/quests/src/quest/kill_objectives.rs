//! Character-owned native kill objectives, composed with the existing Quest catalogue.
//! The rows are in `content/quests/kill-objectives/r4_<name>.json`.
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};

mod table;
use table::Kind;
pub(super) use table::check;

pub const QUEST: &str = "oteryn:quest.authored.elvenbane_quest";
pub const PHASE: &str = "oteryn:quest-progress/elvenbane/phase";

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
        max: 4,
    });
    for rule in OBJECTIVES.into_iter().chain(SPIKE_HUNTS) {
        if rule.quest != QUEST {
            tracks.push(QuestTrack {
                key: rule.phase_track.into(),
                quest: rule.quest.into(),
                initial: 0,
                min: 0,
                max: 1,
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
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn lower_spike_counts_only_deaths_inside_the_source_bounds() {
        let lower = party_hunt("oteryn:quest-transition/spike/lower/kill").expect("lower Spike");
        assert!(lower.contains(32120, 32470, 13));
        assert!(lower.contains(32345, 32710, 15));
        assert!(!lower.contains(32539, 32000, 15));
        assert!(!lower.contains(32539, 32000, 14));
        assert!(!lower.contains(32539, 32400, 15));
        assert!(!SPIKE_HUNTS[1].contains(32539, 32000, 15));
    }

    #[test]
    fn exact_native_tower_floors_and_defender_multiplicity() {
        let catalogue =
            super::super::loader::load_embedded_quest_state("content-1").expect("catalogue");
        let catalogue = catalogue.catalogue();
        let mut state = BTreeMap::from([(PHASE.to_owned(), 2)]);
        for rule in OBJECTIVES.into_iter().filter(|rule| rule.quest == QUEST) {
            if let Some((track, _)) = rule.counter {
                state.insert(track.into(), 0);
            }
        }
        let dragon = OBJECTIVES[0];
        assert!(dragon.contains(32590, 31645, 5));
        assert!(!dragon.contains(32590, 31645, -5));
        assert!(!dragon.contains(32799, 31559, 5));
        for rule in OBJECTIVES
            .into_iter()
            .filter(|rule| rule.quest == QUEST)
            .skip(1)
        {
            let transition = catalogue
                .transition(rule.transition)
                .expect("bound transition");
            assert!(
                catalogue.evaluate(transition, &state, 0).is_err(),
                "upper defenders require the actual Dragon stage"
            );
        }
        let advance = |state: &mut BTreeMap<String, i64>, rule: KillObjective| {
            for change in catalogue
                .evaluate(
                    catalogue.transition(rule.transition).expect("transition"),
                    state,
                    0,
                )
                .expect("earned stage")
            {
                state.insert(change.track, change.after);
            }
        };
        advance(&mut state, dragon);
        assert_eq!(state[PHASE], 3);
        assert!(
            catalogue
                .evaluate(
                    catalogue.transition(dragon.transition).expect("dragon"),
                    &state,
                    0
                )
                .is_err()
        );
        for rule in OBJECTIVES
            .into_iter()
            .filter(|rule| rule.quest == QUEST)
            .skip(1)
        {
            let (counter, maximum) = rule.counter.expect("counter");
            for _ in 0..maximum {
                advance(&mut state, rule);
            }
            assert_eq!(state[counter], maximum);
            assert!(
                catalogue
                    .evaluate(
                        catalogue.transition(rule.transition).expect("transition"),
                        &state,
                        0
                    )
                    .is_err(),
                "excess kills grant nothing"
            );
        }
    }
}
