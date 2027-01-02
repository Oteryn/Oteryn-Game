//! Source death counters, consumed by the existing lethal queue and quest writer.
//! Engine reused from questpc3 5e72a3f0b; the selected trial bindings stay in this lane.
use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition};
use crate::quest::rule_bindings::KILLS;
use std::collections::BTreeMap;

mod registry;
pub use registry::{CounterRef, active_for, counter_for, tracks_creature_for};

mod claim;
pub use claim::claim_counter;
mod fugue;
pub(crate) mod great_dragon_hunt;
mod phase_settlements;
mod repeat;
pub use repeat::{charges_at_death, death_cooldown};
mod table;
pub(super) use table::check;

/// Area-bound deaths require an observed victim tile inside the authored bounds.
pub fn death_position_matches(
    _transition: &str,
    area: Option<super::authored_bindings::kills::DeathArea>,
    position: Option<[i32; 3]>,
) -> bool {
    area.is_none_or(|area| position.is_some_and(|cell| area.contains(cell)))
}

pub fn spike_task(transition: &str) -> Option<(&'static str, &'static str)> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Hunt {
        transition: &'static str,
        task: &'static str,
        npc: &'static str,
    }

    static HUNTS: std::sync::LazyLock<[Hunt; 3]> = std::sync::LazyLock::new(|| {
        // The infallible lookup must never publish a partial table.
        #[allow(clippy::expect_used)]
        let rows: [Hunt; 3] = serde_json::from_str(include_str!(
            "../../../../../content/quests/spike-hunts.json"
        ))
        .expect("invalid Spike hunts");
        let mut keys = std::collections::BTreeSet::new();
        assert!(rows.iter().all(|row| row.transition.starts_with(PREFIX)
            && keys.insert(row.transition)
            && !row.task.is_empty()
            && !row.npc.is_empty()));
        rows
    });
    HUNTS
        .iter()
        .find(|row| row.transition == transition)
        .map(|row| (row.task, row.npc))
}

pub const ORGANISMS: &str = KILLS.organisms;

pub fn organisms_task(transition: &str) -> bool {
    table::get().organisms_tasks.contains(&transition)
}

pub const PREFIX: &str = KILLS.prefix;

/// Crystal awards these hunts to the eligible roster at the moment of death.
#[must_use]
pub fn credits_party_at_death(transition: &str) -> bool {
    super::kill_objectives::party_hunt(transition).is_some()
        || table::get().credits_party.contains(&transition)
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counter {
    pub transition: &'static str,
    pub creature: &'static str,
    pub quest: &'static str,
    pub track: &'static str,
    pub gate: &'static str,
    pub maximum: i64,
    /// Preserve the selected authored stage's exact no-op gate and LT bound.
    #[serde(default)]
    pub authored_stage: bool,
    pub world_change: Option<&'static str>,
    #[serde(skip)]
    pub death_area: Option<super::authored_bindings::kills::DeathArea>,
}

impl Counter {
    #[must_use]
    pub fn gate_bounds(self) -> (i64, i64) {
        if fugue::matches(&self) {
            (KILLS.fugue_from, KILLS.fugue_from)
        } else if great_dragon_hunt::owns(self.transition) {
            // Crystal credits the party even before the explorer is searched.
            (0, KILLS.hunt_gate_max)
        } else {
            phase_settlements::gate_bounds(&self).unwrap_or((self.gate_value(), self.gate_value()))
        }
    }

    /// The selected First Dragon recipe requires both s4 exploration occurrences.
    #[must_use]
    pub fn gate_value(&self) -> i64 {
        if claim::automatic(self.transition) {
            0
        } else if self.transition == KILLS.selected {
            KILLS.explorations
        } else {
            1
        }
    }

    /// Its selected access reward is the canonical quest completion, not an Item MINT.
    #[must_use]
    pub fn completion_track(&self) -> Option<&'static str> {
        (self.transition == KILLS.selected).then_some(KILLS.completion)
    }

    pub(crate) fn transition(self) -> QuestTransition {
        let settlement = if fugue::matches(&self) {
            Some(fugue::effects())
        } else {
            phase_settlements::effects(&self)
        };
        if let Some(effects) = settlement {
            return QuestTransition {
                world_change: None,
                key: self.transition.into(),
                quest: self.quest.into(),
                effects,
                completes: false,
                experience: None,
            };
        }
        if claim::automatic(self.transition) || great_dragon_hunt::owns(self.transition) {
            // The native writer fences the skeleton revision so an older kill
            // cannot cross the explorer's reset. A kill only changes the count.
            return QuestTransition {
                world_change: None,
                key: self.transition.into(),
                quest: self.quest.into(),
                effects: vec![QuestEffect {
                    track: self.track.into(),
                    from: QuestComparison::Between(0, self.maximum - 1),
                    effect: QuestEffectKind::Add(1),
                }],
                completes: false,
                experience: None,
            };
        }
        let mut effects = vec![
            QuestEffect {
                track: self.gate.into(),
                from: QuestComparison::Eq(self.gate_value()),
                effect: if self.authored_stage {
                    QuestEffectKind::Set(1)
                } else {
                    QuestEffectKind::Add(0)
                },
            },
            QuestEffect {
                track: self.track.into(),
                from: if self.authored_stage {
                    QuestComparison::Lt(self.maximum)
                } else {
                    QuestComparison::Between(0, self.maximum - 1)
                },
                effect: QuestEffectKind::Add(1),
            },
        ];
        if let Some(track) = self.completion_track() {
            effects.push(QuestEffect {
                track: track.into(),
                from: QuestComparison::Eq(0),
                effect: QuestEffectKind::Set(KILLS.completed),
            });
        }
        QuestTransition {
            world_change: self.world_change.map(str::to_owned),
            key: self.transition.into(),
            quest: self.quest.into(),
            effects,
            completes: self.completion_track().is_some()
                || super::world_change_journals::completes(self.transition),
            experience: None,
        }
    }
}

#[cfg(test)]
#[path = "native_kills/ownership_tests.rs"]
mod ownership_tests;

#[path = "native_kills/qworld.rs"]
mod qworld;

/// The fixed counters that are neither settlements nor hunts: the `counter` rows of the
/// kill-counter entry files, in the order written.
#[derive(Clone, Copy, Debug)]
pub struct Counters;

pub const COUNTERS: Counters = Counters;

impl Counters {
    pub fn iter(self) -> std::slice::Iter<'static, Counter> {
        table::get().counters.iter()
    }
}

impl IntoIterator for Counters {
    type Item = &'static Counter;
    type IntoIter = std::slice::Iter<'static, Counter>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl std::ops::Index<usize> for Counters {
    type Output = Counter;

    fn index(&self, index: usize) -> &Counter {
        &table::get().counters[index]
    }
}

#[must_use]
pub fn counter(transition: &str) -> Option<&'static Counter> {
    counters()
        .chain(phase_settlements::counters())
        .find(|counter| counter.transition == transition)
}

#[must_use]
pub fn tracks_creature(creature: &str) -> bool {
    counters().any(|counter| counter.creature == creature)
}

#[must_use]
pub fn active(tracks: &BTreeMap<String, i64>) -> Vec<&'static str> {
    counters()
        .filter(|counter| {
            if spike_task(counter.transition).is_some() {
                return tracks
                    .get(counter.track)
                    .is_some_and(|value| (0..counter.maximum).contains(value));
            }
            let (minimum, maximum) = counter.gate_bounds();
            (minimum..=maximum).contains(&tracks.get(counter.gate).copied().unwrap_or(0))
                && counter
                    .completion_track()
                    .is_none_or(|track| tracks.get(track).copied().unwrap_or(0) == 0)
                && (0..counter.maximum).contains(&tracks.get(counter.track).copied().unwrap_or(0))
        })
        .map(|counter| counter.transition)
        .collect()
}

/// Only a matching gated fight may admit the terminal settlement for this room.
#[must_use]
pub fn boss_settlement(room: &super::world_callbacks::boss_room::BossRoom) -> Option<&'static str> {
    let gate = room.gate.as_ref()?;
    let fight = room.current()?;
    phase_settlements::counters()
        .iter()
        .find(|row| row.creature == fight.boss && row.quest == gate.quest && row.gate == gate.track)
        .map(|row| row.transition)
}

/// Only the shared encounter admission may capture terminal phase settlement.
#[must_use]
pub fn active_encounter(tracks: &BTreeMap<String, i64>) -> Vec<&'static str> {
    phase_settlements::counters()
        .iter()
        .filter(|counter| {
            let (minimum, maximum) = counter.gate_bounds();
            (minimum..=maximum).contains(&tracks.get(counter.gate).copied().unwrap_or(0))
        })
        .map(|counter| counter.transition)
        .collect()
}

// Ordinary lethal counters exclude terminal settlements: only an admitted
// encounter may capture those through active_encounter. The complete registry
// below still owns their canonical transition and definition hash.
pub(crate) fn counters() -> impl Iterator<Item = &'static Counter> {
    COUNTERS
        .iter()
        .chain(qworld::counters().unwrap_or_default())
        .chain(fugue::counters())
        .chain(super::grizzly_adams::regional_tasks::counters())
        .chain(great_dragon_hunt::counters())
        .chain(
            super::world_change_journals::counters()
                .into_iter()
                .flatten(),
        )
}

/// Fail closed when a file-authored counter registry cannot be loaded.
pub(super) fn registered_counters() -> Result<impl Iterator<Item = &'static Counter>, String> {
    check()?;
    Ok(COUNTERS
        .iter()
        .chain(fugue::counters())
        .chain(super::grizzly_adams::regional_tasks::counters())
        .chain(great_dragon_hunt::counters())
        .chain(phase_settlements::counters())
        .chain(qworld::counters()?)
        .chain(super::world_change_journals::counters()?))
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.clone();
    let quest = KILLS.first_dragon;
    for (key, maximum) in [
        (KILLS.explore, KILLS.explorations),
        (KILLS.kill, KILLS.kills),
        (KILLS.completion, KILLS.completed),
    ] {
        let expected = super::QuestTrack {
            key: key.into(),
            quest: quest.into(),
            initial: 0,
            min: 0,
            max: maximum,
        };
        if let Some(current) = tracks.get(key) {
            if current != &expected {
                return Err(format!("selected First Dragon track conflict: {key}"));
            }
        } else {
            tracks.insert(key.into(), expected);
        }
    }
    let mut tracks: Vec<_> = tracks.into_values().collect();
    claim::extend_tracks(&mut tracks)?;
    qworld::extend_tracks(&mut tracks)?;
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    for counter in registered_counters()? {
        let exact = counter.transition();
        if let Some(existing) = transitions
            .iter()
            .find(|transition| transition.key == exact.key)
        {
            if existing != &exact {
                return Err(format!("native kill transition changed: {}", exact.key));
            }
        } else if counter.authored_stage {
            // Selected authored stages must come from their authoring source,
            // never from a fallback fabricated catalogue entry.
            return Err(format!(
                "authored native kill transition missing: {}",
                exact.key
            ));
        } else {
            transitions.push(exact);
        }
    }
    let dream_courts = phase_settlements::DREAM_COURTS;
    let prior_dream_courts = catalogue.definition_hash(dream_courts);
    let mut extended = QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|error| format!("{error:?}"))?;
    for (quest, hash) in &catalogue.hashes {
        let unchanged_tracks = extended
            .tracks
            .values()
            .filter(|t| &t.quest == quest)
            .all(|track| catalogue.tracks.get(&track.key) == Some(track));
        let unchanged_transitions = extended
            .transitions
            .values()
            .filter(|t| &t.quest == quest)
            .all(|transition| catalogue.transitions.get(&transition.key) == Some(transition));
        if unchanged_tracks && unchanged_transitions {
            extended.hashes.insert(quest.clone(), *hash);
        }
    }
    extended.npc_legacy = catalogue.npc_legacy;
    extended.predecessors = catalogue.predecessors;
    // The two encounter-only transitions use existing tracks and defaults.
    // Stricken Soul and previously written donor progress can resume on the additive catalogue.
    if let Some(hash) = prior_dream_courts
        && extended.definition_hash(dream_courts) != Some(hash)
    {
        extended
            .predecessors
            .entry(dream_courts.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            });
    }
    extended.authored_bindings = catalogue.authored_bindings;
    extended.native_recipe_evidence = catalogue.native_recipe_evidence;
    extended.completion_sets = catalogue.completion_sets;
    Ok(extended)
}
#[cfg(test)]
#[path = "native_kills_tests.rs"]
mod tests;

#[cfg(test)]
mod qworld_tests {
    use super::*;
    #[test]
    fn qworld_death_objectives_bind_their_native_world_condition() -> Result<(), String> {
        for (creature, world, maximum) in [
            ("oteryn:creature.fury", "fury_gates", 10),
            ("oteryn:creature.werewolf", "grimvale", 10),
        ] {
            let counter = counters()
                .find(|c| c.creature == creature)
                .ok_or_else(|| format!("missing native objective {creature}"))?;
            assert_eq!(counter.maximum, maximum);
            assert!(
                !counter.authored_stage,
                "incoming JSON objectives retain ordinary gate semantics"
            );
            assert_eq!(counter.transition().world_change.as_deref(), Some(world));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "native_kills_hunt_tests.rs"]
mod hunt_tests;
