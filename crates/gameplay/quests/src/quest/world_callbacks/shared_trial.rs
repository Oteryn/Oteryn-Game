//! Bounded data for a shared trial driven by native USE, STEP and creature deaths.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SharedTrial {
    Machine { group: String, active_ms: u32 },
    Entry { group: String, trial: Box<Trial> },
    Exit { group: String },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    pub quorum: u8,
    pub join_ms: u32,
    pub timeout_ms: u32,
    pub victory_ms: u32,
    pub arrival: Position,
    pub failure: Position,
    pub waves: Vec<TrialWave>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrialWave {
    pub delay_ms: u32,
    /// The first `required` exact spawns must die to advance this wave.
    pub required: usize,
    pub clear_within_ms: Option<u32>,
    pub arrival: Option<Position>,
    pub monsters: Vec<EncounterMonster>,
}

impl SharedTrial {
    pub fn group(&self) -> &str {
        match self {
            Self::Machine { group, .. } | Self::Entry { group, .. } | Self::Exit { group } => group,
        }
    }

    pub(super) fn valid(&self, callback: &Callback) -> bool {
        let mut effects = callback.effects.clone();
        effects.shared_trial = None;
        if !effects.is_empty()
            || !super::super::valid_quest_key(self.group())
            || callback.selector.position.is_none()
            || callback.actor_kind != ActorKind::Player
            || callback.lever.is_some()
            || callback.reversible
            || callback.native_rule.is_some()
            || callback.item_on_target.is_some()
            || !callback.offerings.is_empty()
            || !callback.passages.is_empty()
            || callback.item_reward().is_some()
            || callback.completes
            || callback.experience.is_some()
            || callback.monk_reward.is_some()
        {
            return false;
        }
        match self {
            Self::Machine { active_ms, .. } => {
                callback.trigger == Trigger::Use
                    && !callback.has_state()
                    && callback.teleport.is_none()
                    && (1..=3_600_000).contains(active_ms)
            }
            Self::Entry { trial, .. } => {
                callback.trigger == Trigger::StepIn
                    && (callback.storage.is_empty() || callback.is_read_only())
                    && callback.teleport.is_none()
                    && trial.valid()
            }
            Self::Exit { .. } => callback.trigger == Trigger::StepIn && callback.teleport.is_some(),
        }
    }
}

impl Trial {
    fn valid(&self) -> bool {
        let pos = |p: Position| (-15..=0).contains(&p.floor);
        (1..=16).contains(&self.quorum)
            && (1..=180_000).contains(&self.join_ms)
            && (self.join_ms + 1..=3_600_000).contains(&self.timeout_ms)
            && (1..=180_000).contains(&self.victory_ms)
            && pos(self.arrival)
            && pos(self.failure)
            && self
                .waves
                .first()
                .is_some_and(|wave| wave.delay_ms == 0 && wave.arrival.is_none())
            && self.waves.last().is_some_and(|wave| wave.required > 0)
            && self.waves.len() <= 24
            && self.waves.iter().all(|wave| {
                wave.delay_ms <= 180_000
                    && wave.arrival.is_none_or(pos)
                    && wave
                        .clear_within_ms
                        .is_none_or(|ms| wave.required > 0 && (1..=self.timeout_ms).contains(&ms))
                    && (1..=32).contains(&wave.monsters.len())
                    && wave.required <= wave.monsters.len()
                    && wave
                        .monsters
                        .iter()
                        .map(|m| m.position)
                        .collect::<BTreeSet<_>>()
                        .len()
                        == wave.monsters.len()
                    && wave.monsters.iter().all(|m| {
                        pos(m.position)
                            && m.creature.starts_with("oteryn:creature.")
                            && super::super::valid_quest_key(&m.creature)
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hero_shared_trials_load_and_have_distinct_reachable_quorums() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let mut entries = 0;
        for callback in &callbacks {
            let Some(SharedTrial::Entry { group, trial }) = &callback.effects.shared_trial else {
                continue;
            };
            entries += 1;
            let machines: BTreeSet<_> = callbacks
                .iter()
                .filter_map(|candidate| match &candidate.effects.shared_trial {
                    Some(SharedTrial::Machine { group: owner, .. }) if owner == group => {
                        candidate.selector.position
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(machines.len(), usize::from(trial.quorum));
            assert_eq!(
                callbacks
                    .iter()
                    .filter(|candidate| matches!(
                        &candidate.effects.shared_trial,
                        Some(SharedTrial::Exit { group: owner }) if owner == group
                    ))
                    .count(),
                1
            );
            let mut bad = callback.clone();
            let Some(SharedTrial::Entry { trial, .. }) = &mut bad.effects.shared_trial else {
                return Err("entry clone changed type".into());
            };
            trial.quorum = 0;
            assert!(super::super::validate_callbacks(&[bad]).is_err());
        }
        assert_eq!(entries, 4);
        Ok(())
    }

    #[test]
    fn hero_shared_trials_preserve_published_progress() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.hero_of_rathleton_quest";
        let previous = crate::quest::published_quest_pins::hash(
            b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(catalogue, quest, &previous).is_some(),
            "Hero of Rathleton predecessor for active pin {:02x?}",
            catalogue.definition_hash(quest),
        );
        let callbacks = super::super::load_for(catalogue)?;
        assert!(
            callbacks
                .iter()
                .any(|row| row.key == "oteryn:quest-callback/hero-shared-reward")
        );
        assert!(
            callbacks
                .iter()
                .any(|row| row.key == "oteryn:quest-callback/hero-shared-deep-entry")
        );
        Ok(())
    }
}
