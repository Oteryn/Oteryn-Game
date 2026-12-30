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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_exit_ms: Option<u32>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respawn_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children_per_death: Option<usize>,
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
            && self
                .auto_exit_ms
                .is_none_or(|delay| (1..self.victory_ms).contains(&delay))
            && pos(self.arrival)
            && pos(self.failure)
            && self
                .waves
                .first()
                .is_some_and(|wave| wave.delay_ms == 0 && wave.arrival.is_none())
            && self.waves.last().is_some_and(|wave| wave.required > 0)
            && self.waves.len() <= 24
            && self.waves.iter().enumerate().all(|(i, wave)| {
                if let Some(window) = wave.respawn_ms
                    && (wave.required < 2
                        || window == 0
                        || window >= self.timeout_ms
                        || wave.children_per_death.is_some())
                {
                    return false;
                }
                if let Some(count) = wave.children_per_death
                    && (!(2..=8).contains(&count)
                        || wave.required == 0
                        || wave.required > 32
                        || self.waves.get(i + 1).is_none_or(|next| {
                            next.required != count * wave.required
                                || next.required != next.monsters.len()
                                || next.arrival.is_some()
                                || next.delay_ms != 0
                                || next.clear_within_ms.is_some()
                                || next.respawn_ms.is_some()
                        }))
                {
                    return false;
                }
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
#[path = "shared_trial_tests.rs"]
mod tests;
