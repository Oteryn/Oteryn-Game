//! Catalogue-scoped counter views; retained counter declarations keep their existing bytes.
use super::Counter;
use crate::quest::{
    QuestStateCatalogue,
    authored_bindings::{Trigger, kills::DeathArea},
    kill_objectives::{KillObjective, SPIKE_HUNTS, party_hunt},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterRef<'a> {
    pub transition: &'a str,
    pub creature: &'a str,
    pub quest: &'a str,
    pub track: &'a str,
    pub gate: &'a str,
    pub gate_value: i64,
    pub minimum: i64,
    pub maximum: i64,
    pub death_area: Option<crate::quest::authored_bindings::kills::DeathArea>,
    pub encounter_source: Option<&'a str>,
    pub prerequisite_checkpoint: bool,
    pub outfit_reward: Option<&'a crate::quest::authored_bindings::kills::KillOutfitReward>,
}

impl Counter {
    fn view(&self) -> CounterRef<'_> {
        CounterRef {
            transition: self.transition,
            creature: self.creature,
            quest: self.quest,
            track: self.track,
            gate: self.gate,
            gate_value: self.gate_value(),
            minimum: 0,
            maximum: self.maximum,
            death_area: self.death_area,
            encounter_source: None,
            outfit_reward: None,
            prerequisite_checkpoint: false,
        }
    }
}

fn spike_counter(rule: &KillObjective) -> Option<CounterRef<'static>> {
    let (track, maximum) = rule.counter?;
    let (x0, y0, z0) = rule.minimum;
    let (x1, y1, z1) = rule.maximum;
    Some(CounterRef {
        transition: rule.transition,
        creature: rule.creature,
        quest: rule.quest,
        track,
        gate: rule.phase_track,
        gate_value: rule.phase_before,
        minimum: 0,
        maximum,
        death_area: Some(DeathArea {
            minimum: [x0, y0, i32::from(z0)],
            maximum: [x1, y1, i32::from(z1)],
        }),
        encounter_source: None,
        outfit_reward: None,
        prerequisite_checkpoint: false,
    })
}

pub fn counter_for<'a>(catalogue: &'a QuestStateCatalogue, key: &str) -> Option<CounterRef<'a>> {
    let transition = catalogue.transition(key)?;
    if let Some(counter) = super::counter(key) {
        return (counter.quest == transition.quest).then(|| counter.view());
    }
    if let Some(rule) = party_hunt(key) {
        return spike_counter(rule).filter(|counter| counter.quest == transition.quest);
    }
    for quest in &catalogue.authored_bindings()?.quests {
        for stage in &quest.stages {
            if let Trigger::Kill { counter } = &stage.trigger
                && counter.key == key
                && quest.quest == transition.quest
            {
                return Some(counter.counter(&quest.quest));
            }
        }
    }
    None
}

pub fn active_for(catalogue: &QuestStateCatalogue, tracks: &BTreeMap<String, i64>) -> Vec<String> {
    let mut active: Vec<_> = super::active(tracks)
        .into_iter()
        .filter(|key| counter_for(catalogue, key).is_some())
        .map(str::to_owned)
        .collect();
    for rule in &SPIKE_HUNTS {
        let Some(counter) = counter_for(catalogue, rule.transition) else {
            continue;
        };
        if tracks.get(counter.gate).copied() == Some(counter.gate_value)
            && (counter.minimum..counter.maximum)
                .contains(&tracks.get(counter.track).copied().unwrap_or(0))
        {
            active.push(rule.transition.into());
        }
    }
    if let Some(bindings) = catalogue.authored_bindings() {
        for quest in &bindings.quests {
            for stage in &quest.stages {
                let Trigger::Kill { counter } = &stage.trigger else {
                    continue;
                };
                let (Some(gate), Some(count)) = (
                    catalogue.track(&counter.gate),
                    catalogue.track(&counter.track),
                ) else {
                    continue;
                };
                let observed_gate = tracks.get(&counter.gate).copied().unwrap_or(gate.initial);
                let observed_count = tracks.get(&counter.track).copied().unwrap_or(count.initial);
                if observed_gate == counter.gate_value
                    && (counter.minimum..counter.maximum).contains(&observed_count)
                {
                    active.push(counter.key.clone());
                }
            }
        }
    }
    active
}

pub fn tracks_creature_for(catalogue: &QuestStateCatalogue, creature: &str) -> bool {
    super::counters().any(|counter|counter.creature==creature && catalogue.transition(counter.transition).is_some())
        || SPIKE_HUNTS.iter().any(|rule| rule.creature == creature && catalogue.transition(rule.transition).is_some())
        || catalogue.authored_bindings().is_some_and(|bindings|bindings.quests.iter().any(|quest|
            quest.stages.iter().any(|stage|matches!(&stage.trigger,Trigger::Kill {counter} if counter.creature==creature))))
}

impl QuestStateCatalogue {
    /// A kill stage completes at its declared goal, not on its first credited occurrence.
    pub fn completes_after(
        &self,
        transition: &crate::quest::QuestTransition,
        changes: &[crate::quest::QuestTrackChange],
    ) -> bool {
        transition.completes
            && counter_for(self, &transition.key).is_none_or(|counter| {
                changes
                    .iter()
                    .any(|change| change.track == counter.track && change.after == counter.maximum)
            })
    }
}

#[cfg(test)]
#[path = "registry_daily_tests.rs"]
mod daily_tests;
