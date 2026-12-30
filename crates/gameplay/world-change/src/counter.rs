//! Credited World progress. Persistence, current authority and native source eligibility
//! stay with the existing World-event owner and its consumers.
pub mod feedback;
mod opening;

type Key = &'static str;
crate::content_constants! {
    "../../../../content/encounters/world-changes/counter-goals.json",
    mages_tower_world_kills: u64,
    mageslayer: Key,
    mageslayer_goal: u32,
    roshamuul_goals: [u64; 2],
    voice_ms: u64,
    tower_ms: u64,
    tower_center: (i32,i32,i16),
    tower_exit: (i32,i32,i16),
    tower_minimum: u64,
    tower_radius: u32,
    trapped_weight: u64,
    serpent_final: u64,
    serpent_middle: u64,
    serpent_reset: u64,
    demon_step: i128,
    demon_jump: u128,
    voice_slots: u8,
    voice_goal: u64,
    hive_goal: u64,
    voice_waves: u64,
    hive_first_tasks: u8,
    hive_later_task_weight: u64,
    hive_second_stage_days: u64,
    hive_third_stage_days: u64,
}

use serde::{Deserialize, Serialize};

/// Whether a finished Hive Outpost task counts in this stage: the first tasks in stage 1,
/// the later ones in stage 2, all of them in stage 3.
pub const fn hive_task_counts(stage: u8, task: u8) -> bool {
    match stage {
        1 => task < FACTS.hive_first_tasks,
        2 => task >= FACTS.hive_first_tasks,
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterKind {
    Deeplings,
    DemonWars,
    FireEarth,
    HiveBorn,
    Overhunting,
    FireFeathered,
    MagesTower,
    TheirMastersVoice,
    // Append to preserve the positions in previously sealed credit receipts.
    PoacherCaves,
    Thornfire,
    Roshamuul,
    Nimmersatt,
}
pub const COUNTER_COUNT: usize = 12;

impl CounterKind {
    pub const COUNT: usize = COUNTER_COUNT;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Deeplings,
        Self::DemonWars,
        Self::FireEarth,
        Self::HiveBorn,
        Self::Overhunting,
        Self::FireFeathered,
        Self::MagesTower,
        Self::TheirMastersVoice,
        Self::PoacherCaves,
        Self::Thornfire,
        Self::Roshamuul,
        Self::Nimmersatt,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Deeplings => "deeplings",
            Self::DemonWars => "demon_wars",
            Self::FireEarth => "fire_from_the_earth",
            Self::HiveBorn => "hive_born",
            Self::Overhunting => "overhunting",
            Self::FireFeathered => "the_fire_feathered_serpent",
            Self::MagesTower => "the_mage_s_tower",
            Self::TheirMastersVoice => "their_masters_voice",
            Self::Roshamuul => "roshamuul",
            Self::PoacherCaves => "poacher_caves",
            Self::Thornfire => "thornfire",
            Self::Nimmersatt => "nimmersatts_lair",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
    /// Shared phases accumulate across saves, then open the next route permanently.
    pub const fn cooperative_goals(self) -> Option<[u64; 2]> {
        match self {
            // BR revision 428136 omits both gates' counts. Use its documented
            // 20-task shared access threshold for Roshamuul Mountains.
            Self::Roshamuul => Some(FACTS.roshamuul_goals),
            _ => None,
        }
    }
    pub const fn index(self) -> usize {
        self as usize
    }
}
/// Unspecified reference numbers require explicit authored bindings; zero is invalid
/// for the corresponding mechanic. There is no implicit production balance preset.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Parameters {
    pub deepling_points: u64,
    pub deer_kills: u64,
    pub wolf_recovery: u64,
    #[serde(default)]
    pub poacher_caves: PopulationCycle,
}
/// One population at a time. A phase advances at server save once its
/// current population has the required credited deaths. Zero is time-only.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PopulationCycle {
    pub kills_to_advance: [u64; 3],
}

impl PopulationCycle {
    fn goal(self, stage: u8) -> u64 {
        self.kills_to_advance[usize::from(stage - 1)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Credit {
    Kill(u8),
    Task(u8),
    TrappedWolves(u32),
    HeartDestroyed,
    SoulNetDestroyed,
    CoralPathCompleted,
    StairPathCompleted,
    MissionComplete,
    /// The native phase producer proves this exact current wave/home-slot cohort.
    VoiceServant {
        wave: u8,
        ordinal: u8,
    },
    VoiceMage,
    BreachHit,
    Extinguished,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterError {
    InvalidState,
    InvalidCredit,
    MissingParameter,
    Overflow,
    StaleEpoch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterState {
    pub epoch: u64,
    pub entered_epoch: u64,
    pub stage: u8,
    pub phase_version: u64,
    pub credit_generation: u64,
    /// Personal quest lifetime; Hive/Deepling cycles can span several saves.
    #[serde(default = "initial_occurrence_generation")]
    pub occurrence_generation: u64,
    pub revision: u64,
    pub counts: [u64; 3],
    pub condition: bool,
    pub deadline_ms: Option<u64>,
}
impl CounterState {
    pub const fn new(kind: CounterKind, epoch: u64, earth_active: bool) -> Self {
        Self {
            epoch,
            entered_epoch: epoch,
            stage: match kind {
                CounterKind::DemonWars => 3,
                CounterKind::FireEarth => earth_active as u8,
                CounterKind::Nimmersatt => crate::breach::NIMMERSATT.stage_at_reset(epoch),
                _ => 1,
            },
            phase_version: 1,
            credit_generation: 1,
            occurrence_generation: 1,
            revision: 1,
            counts: [0; 3],
            condition: false,
            deadline_ms: None,
        }
    }
    pub fn validate(self, kind: CounterKind) -> Result<(), CounterError> {
        let valid = match kind {
            CounterKind::Nimmersatt => {
                crate::breach::NIMMERSATT.valid(self.stage, self.counts[0])
                    && self.counts[1..] == [0, 0]
            }
            CounterKind::DemonWars => (1..=5).contains(&self.stage),
            CounterKind::MagesTower => (1..=4).contains(&self.stage),
            CounterKind::TheirMastersVoice => {
                (1..=4).contains(&self.stage)
                    && self.counts[2] < (1 << FACTS.voice_slots)
                    && match self.stage {
                        1 => {
                            self.counts[0] < FACTS.voice_goal
                                && self.counts[1] == 0
                                && self.counts[2] == 0
                        }
                        2 => {
                            self.counts[0] >= FACTS.voice_goal
                                && (1..=FACTS.voice_waves).contains(&self.counts[1])
                                && self.counts[2] != (1 << FACTS.voice_slots) - 1
                        }
                        _ => {
                            self.counts[0] >= FACTS.voice_goal
                                && self.counts[1] == FACTS.voice_waves
                                && self.counts[2] == (1 << FACTS.voice_slots) - 1
                        }
                    }
            }
            CounterKind::Thornfire => crate::phase::valid_progress(self.stage, self.counts),
            CounterKind::Overhunting => (1..=2).contains(&self.stage),
            CounterKind::FireEarth => self.stage <= 1,
            _ => (1..=3).contains(&self.stage),
        };
        let valid_cooperative = kind.cooperative_goals().is_none_or(|goals| {
            self.counts[2] == 0
                && !self.condition
                && goals.iter().enumerate().all(|(lane, goal)| {
                    let phase = lane + 1;
                    let stage = usize::from(self.stage);
                    (stage <= phase || self.counts[lane] >= *goal)
                        && (stage >= phase || self.counts[lane] == 0)
                })
        });
        if !valid
            || !valid_cooperative
            || self.entered_epoch > self.epoch
            || self.phase_version == 0
            || self.credit_generation == 0
            || self.occurrence_generation == 0
            || self.revision == 0
            || (self.deadline_ms.is_some()
                != ((kind == CounterKind::MagesTower
                    && (self.stage == 3 || (self.stage == 4 && self.deadline_ms.is_some())))
                    || (kind == CounterKind::TheirMastersVoice && self.counts[0] > 0)))
        {
            return Err(CounterError::InvalidState);
        }
        Ok(())
    }
    pub const fn is_active(self, kind: CounterKind) -> bool {
        match kind {
            CounterKind::FireEarth => self.stage == 1,
            CounterKind::FireFeathered => self.stage == 3,
            CounterKind::MagesTower => self.stage < 4,
            _ => self.stage > 0,
        }
    }
    /// Whether the gobble that led to this state called the first servant wave. Crystal
    /// their_masters_voice.lua starts it at the hundredth removed fungus of a period.
    pub fn voice_wave_called(self) -> bool {
        self.stage == 2 && self.counts[0] == FACTS.voice_goal
    }
    fn finish(self, mut next: Self, kind: CounterKind) -> Result<Self, CounterError> {
        if next.stage != self.stage
            || (kind == CounterKind::TheirMastersVoice && next.counts[1] != self.counts[1])
        {
            next.phase_version = self
                .phase_version
                .checked_add(1)
                .ok_or(CounterError::Overflow)?;
            next.entered_epoch = next.epoch;
        }
        if (kind == CounterKind::Nimmersatt && next.epoch != self.epoch)
            || (kind == CounterKind::PoacherCaves && next.stage != self.stage)
            || (kind == CounterKind::FireFeathered && self.stage == 3 && next.stage == 1)
            || (kind == CounterKind::TheirMastersVoice
                && (next.stage != self.stage || next.counts[1] != self.counts[1]))
            || (kind.cooperative_goals().is_some() && next.stage != self.stage)
        {
            next.credit_generation = self
                .credit_generation
                .checked_add(1)
                .ok_or(CounterError::Overflow)?;
        }
        // These source lifecycles reset on a downgrade, not on daily epoch changes
        // or forward access stages. Other counter kinds remain unbound for quests.
        let new_occurrence = match kind {
            CounterKind::HiveBorn => next.stage < self.stage,
            CounterKind::Deeplings => self.stage == 3 && next.stage == 1,
            _ => false,
        };
        if new_occurrence {
            next.occurrence_generation = self
                .occurrence_generation
                .checked_add(1)
                .ok_or(CounterError::Overflow)?;
        }
        if next != self {
            next.revision = self.revision.checked_add(1).ok_or(CounterError::Overflow)?;
        }
        next.validate(kind)?;
        Ok(next)
    }
    pub fn credit(
        self,
        kind: CounterKind,
        credit: Credit,
        parameters: &Parameters,
        now_ms: u64,
    ) -> Result<Self, CounterError> {
        self.validate(kind)?;
        if kind == CounterKind::MagesTower && self.stage == 4 {
            return Err(CounterError::InvalidCredit);
        }
        if kind == CounterKind::TheirMastersVoice
            && self.deadline_ms.is_some_and(|deadline| now_ms >= deadline)
        {
            return Err(CounterError::InvalidCredit);
        }
        let mut next = self;
        match (kind, credit) {
            (CounterKind::Nimmersatt, Credit::BreachHit) => {
                (next.stage, next.counts[0]) = crate::breach::NIMMERSATT
                    .hit(self.stage, self.counts[0])
                    .ok_or(CounterError::InvalidCredit)?;
            }
            (kind, Credit::Task(lane)) if kind.cooperative_goals().is_some() => {
                if lane > 1 || lane >= next.stage {
                    return Err(CounterError::InvalidCredit);
                }
                if lane == next.stage - 1 {
                    add(&mut next.counts[usize::from(lane)], 1)?;
                }
            }
            // Crystal their_masters_voice.lua:1-6,59-83,111-163. Twenty-five uses
            // qualify a Character; they do not cap extraction. The durable observer
            // tracks that separately. Each current home-slot dies once across Channels.
            (CounterKind::TheirMastersVoice, Credit::Task(0)) => {
                if next.deadline_ms.is_none() {
                    next.deadline_ms = Some(
                        now_ms
                            .checked_add(FACTS.voice_ms)
                            .ok_or(CounterError::Overflow)?,
                    );
                }
                add(&mut next.counts[0], 1)?;
                if next.stage == 1 && next.counts[0] >= FACTS.voice_goal {
                    next.stage = 2;
                    next.counts[1] = 1;
                }
            }
            (CounterKind::TheirMastersVoice, Credit::VoiceServant { wave, ordinal })
                if next.stage == 2
                    && u64::from(wave) == next.counts[1]
                    && ordinal < FACTS.voice_slots =>
            {
                next.counts[2] |= 1_u64 << ordinal;
                if next.counts[2] == (1_u64 << FACTS.voice_slots) - 1 {
                    if next.counts[1] == FACTS.voice_waves {
                        next.stage = 3;
                    } else {
                        next.counts[1] += 1;
                        next.counts[2] = 0;
                    }
                }
            }
            (CounterKind::TheirMastersVoice, Credit::VoiceMage) if next.stage == 3 => {
                next.stage = 4;
            }
            (CounterKind::Thornfire, Credit::Kill(home)) if next.stage == 1 => {
                next.counts[0] |=
                    crate::phase::home_bit(home).ok_or(CounterError::InvalidCredit)?;
            }
            (CounterKind::Thornfire, Credit::Extinguished) if next.stage == 2 => {
                add(&mut next.counts[1], 1)?;
            }
            // The prince lanes preserve their faction's shared count and also
            // identify the eligible death to the personal achievement owner.
            (CounterKind::DemonWars, Credit::Kill(lane @ 0..=3)) => {
                add(&mut next.counts[usize::from(lane % 2)], 1)?
            }
            (CounterKind::FireFeathered, Credit::Kill(0)) if next.stage < 3 => {
                add(&mut next.counts[0], 1)?;
                next.stage = if next.counts[0] >= FACTS.serpent_final {
                    3
                } else if next.counts[0] >= FACTS.serpent_middle {
                    2
                } else {
                    1
                };
            }
            (CounterKind::FireFeathered, Credit::Kill(1)) if next.stage == 3 => {
                add(&mut next.counts[1], 1)?
            }
            (CounterKind::FireFeathered, Credit::MissionComplete) if next.stage == 3 => {
                next.condition = true
            }
            (CounterKind::FireFeathered, Credit::Kill(0..=1) | Credit::MissionComplete) => {}
            (CounterKind::MagesTower, Credit::Kill(0)) => add(&mut next.counts[0], 1)?,
            (CounterKind::MagesTower, Credit::Kill(1))
                if next.stage == 1 && next.counts[0] >= MAGES_TOWER_WORLD_KILLS =>
            {
                next.stage = 2;
                next.counts[0] = 0;
            }
            (CounterKind::MagesTower, Credit::Kill(2)) if next.stage == 2 => {
                next.stage = 3;
                next.deadline_ms = Some(
                    now_ms
                        .checked_add(FACTS.tower_ms)
                        .ok_or(CounterError::Overflow)?,
                );
            }
            (CounterKind::MagesTower, Credit::Kill(1..=2)) => {}
            (CounterKind::HiveBorn, Credit::Task(task @ 0..=5)) => {
                if hive_task_counts(next.stage, task) {
                    let first = task < FACTS.hive_first_tasks;
                    let weight = if first {
                        1
                    } else {
                        FACTS.hive_later_task_weight
                    };
                    add(&mut next.counts[0], weight)?;
                    add(&mut next.counts[1], 1)?;
                }
            }
            (CounterKind::Overhunting, Credit::Kill(0)) if next.stage == 1 => {
                add(&mut next.counts[0], 1)?
            }
            (CounterKind::Overhunting, Credit::Kill(1)) if next.stage == 2 => {
                add(&mut next.counts[1], 1)?
            }
            (CounterKind::Overhunting, Credit::TrappedWolves(units))
                if units > 0 && next.stage == 2 =>
            {
                add(&mut next.counts[1], u64::from(units) * FACTS.trapped_weight)?
            }
            (CounterKind::Overhunting, Credit::Kill(0..=1)) => {}
            (CounterKind::Deeplings, Credit::HeartDestroyed) if next.stage == 1 => {
                add(&mut next.counts[0], 2)?
            }
            (CounterKind::Deeplings, Credit::SoulNetDestroyed) if next.stage == 1 => {
                add(&mut next.counts[0], 5)?
            }
            (CounterKind::Deeplings, Credit::CoralPathCompleted | Credit::StairPathCompleted)
                if next.stage == 2 =>
            {
                next.condition = true
            }
            (
                CounterKind::Deeplings,
                Credit::HeartDestroyed
                | Credit::SoulNetDestroyed
                | Credit::CoralPathCompleted
                | Credit::StairPathCompleted,
            ) => {}
            (CounterKind::FireEarth, Credit::Kill(0)) if next.stage == 1 => {
                add(&mut next.counts[0], 1)?
            }
            (CounterKind::FireEarth, Credit::Kill(0)) => {}
            (CounterKind::PoacherCaves, Credit::Kill(lane))
                if lane == self.stage - 1 && parameters.poacher_caves.goal(self.stage) > 0 =>
            {
                let goal = parameters.poacher_caves.goal(self.stage);
                if next.counts[0] < goal {
                    add(&mut next.counts[0], 1)?;
                }
            }
            _ => return Err(CounterError::InvalidCredit),
        }
        if kind == CounterKind::FireFeathered
            && next.stage == 3
            && next.condition
            && next.counts[1] >= FACTS.serpent_reset
        {
            next.stage = 1;
            next.counts = [0; 3];
            next.condition = false;
        }
        self.finish(next, kind)
    }
    pub fn tick(self, kind: CounterKind, now_ms: u64) -> Result<Self, CounterError> {
        self.validate(kind)?;
        let mut next = self;
        if kind == CounterKind::TheirMastersVoice
            && next.deadline_ms.is_some_and(|deadline| now_ms >= deadline)
        {
            // The donor clears only some local variables. Reset the owned encounter
            // coherently: no retained participants/mageSpawned/current_mage leakage.
            next.stage = 1;
            next.counts = [0; 3];
            next.condition = false;
            next.deadline_ms = None;
            if self.stage == 1 {
                next.phase_version = next
                    .phase_version
                    .checked_add(1)
                    .ok_or(CounterError::Overflow)?;
                next.credit_generation = next
                    .credit_generation
                    .checked_add(1)
                    .ok_or(CounterError::Overflow)?;
            }
        }
        if kind == CounterKind::MagesTower
            && next.deadline_ms.is_some_and(|deadline| now_ms >= deadline)
        {
            next.stage = if self.stage == 4 { 1 } else { 4 };
            next.deadline_ms = None;
        }
        self.finish(next, kind)
    }
    pub fn at_save(
        self,
        kind: CounterKind,
        epoch: u64,
        earth_active: bool,
        p: &Parameters,
        now_ms: u64,
    ) -> Result<Self, CounterError> {
        self.validate(kind)?;
        if epoch < self.epoch {
            return Err(CounterError::StaleEpoch);
        }
        if epoch == self.epoch {
            return Ok(self);
        }
        let mut next = self.tick(kind, now_ms)?;
        next.epoch = epoch;
        if let Some(goals) = kind.cooperative_goals() {
            if let Some(goal) = goals.get(usize::from(next.stage - 1))
                && next.counts[usize::from(next.stage - 1)] >= *goal
            {
                next.stage += 1;
            }
            return self.finish(next, kind);
        }

        match kind {
            CounterKind::Nimmersatt => {
                next.stage = crate::breach::NIMMERSATT.stage_at_reset(epoch);
                next.counts = [0; 3];
            }
            CounterKind::PoacherCaves => {
                if next.counts[0] >= p.poacher_caves.goal(next.stage) {
                    next.stage = next.stage % 3 + 1;
                    next.counts = [0; 3];
                }
            }
            CounterKind::Thornfire => {
                next.stage = crate::phase::at_save(self.stage, self.counts);
                next.counts = [0; 3];
            }
            CounterKind::DemonWars => {
                let difference = i128::from(next.counts[0]) - i128::from(next.counts[1]);
                let step = if difference >= FACTS.demon_step {
                    1_i8
                } else if difference <= -FACTS.demon_step {
                    -1
                } else {
                    0
                };
                if next.stage == 3 && difference.unsigned_abs() >= FACTS.demon_jump {
                    next.stage = if difference > 0 { 5 } else { 1 };
                } else {
                    next.stage = u8::try_from((next.stage as i8 + step).clamp(1, 5))
                        .map_err(|_| CounterError::InvalidState)?;
                }
                next.counts = [0; 3];
            }
            CounterKind::HiveBorn => {
                let age = epoch
                    .checked_sub(next.entered_epoch)
                    .ok_or(CounterError::InvalidState)?;
                next.stage = match next.stage {
                    1 if next.counts[0] >= FACTS.hive_goal => 2,
                    2 if next.counts[1] >= FACTS.hive_goal => 3,
                    2 if age >= FACTS.hive_second_stage_days => 1,
                    3 if age >= FACTS.hive_third_stage_days => {
                        if next.counts[1] >= FACTS.hive_goal {
                            2
                        } else {
                            1
                        }
                    }
                    stage => stage,
                };
                next.counts = [0; 3];
            }
            CounterKind::Deeplings => {
                if p.deepling_points == 0 {
                    return Err(CounterError::MissingParameter);
                }
                if next.stage == 1 && next.counts[0] >= p.deepling_points {
                    next.stage = 2;
                    next.counts = [0; 3];
                } else if next.stage == 2 && next.condition {
                    next.stage = 3;
                    next.condition = false;
                } else if next.stage == 3 && epoch - next.entered_epoch >= 5 {
                    next.stage = 1;
                    next.counts = [0; 3];
                }
            }
            CounterKind::Overhunting => {
                if p.deer_kills == 0 || p.wolf_recovery == 0 {
                    return Err(CounterError::MissingParameter);
                }
                if next.stage == 1 && next.counts[0] >= p.deer_kills {
                    next.stage = 2;
                    next.counts = [0; 3];
                } else if next.stage == 2 && next.counts[1] >= p.wolf_recovery {
                    next.stage = 1;
                    next.counts = [0; 3];
                } else {
                    next.counts = [0; 3];
                }
            }
            CounterKind::MagesTower if next.stage == 4 => {
                next.deadline_ms = None;
                next.stage = 1;
            }
            CounterKind::FireEarth => {
                next.stage = u8::from(earth_active);
                next.counts = [0; 3];
            }
            _ => {}
        }
        self.finish(next, kind)
    }
}
fn initial_occurrence_generation() -> u64 {
    1
}

fn add(counter: &mut u64, amount: u64) -> Result<(), CounterError> {
    *counter = counter.checked_add(amount).ok_or(CounterError::Overflow)?;
    Ok(())
}

pub const BINDINGS_JSON: &str =
    include_str!("../../../../content/encounters/world-changes/credited-kills.json");
#[derive(Debug, Deserialize)]
pub struct Bindings {
    pub schema: String,
    pub parameters: Parameters,
    pub definitions: Vec<Definition>,
    pub spawn_rules: Vec<SpawnRule>,
    pub spawn_sources: Vec<SpawnSource>,
}
#[derive(Debug, Deserialize)]
pub struct Definition {
    pub key: String,
    pub kind: CounterKind,
    pub sources: Vec<KillSource>,
    #[serde(default)]
    pub requires_spawn_cohort: bool,
    #[serde(default)]
    pub personal_kill_rewards: Vec<PersonalKillReward>,
}
#[derive(Debug, Deserialize)]
pub struct KillSource {
    pub creature: String,
    pub lane: u8,
    pub area: [i32; 6],
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonalKillReward {
    pub lane: u8,
    pub achievement: String,
    pub goal: u32,
}
impl Bindings {
    pub fn validate(&self) -> Result<(), CounterError> {
        if self.schema != "OTERYN_WORLD_CREDIT_COUNTERS/v1"
            || self.definitions.len() != COUNTER_COUNT
            || self
                .parameters
                .poacher_caves
                .kills_to_advance
                .iter()
                .all(|&n| n == 0)
            || self
                .parameters
                .poacher_caves
                .kills_to_advance
                .iter()
                .any(|&n| n > 1_000_000_000)
            || self.parameters.deepling_points == 0
            || self.parameters.deer_kills == 0
            || self.parameters.wolf_recovery == 0
            || self.parameters.deepling_points > 1_000_000_000
            || self.parameters.deer_kills > 1_000_000_000
            || self.parameters.wolf_recovery > 1_000_000_000
        {
            return Err(CounterError::MissingParameter);
        }
        if self.spawn_sources.len() > 64
            || self.spawn_sources.iter().any(|source| {
                source.source.is_empty()
                    || source.source.len() > 128
                    || source.evidence.is_empty()
                    || source.point.cell.floor > 15
                    || source.point.respawn_ms == 0
                    || source.point.respawn_ms > 86_400_000
                    || !source.point.creature.starts_with("oteryn:creature.")
                    || source.point.creature.len() > 128
                    || source.point.direction != "north"
            })
        {
            return Err(CounterError::InvalidState);
        }
        if self.spawn_rules.len() > 256 {
            return Err(CounterError::InvalidState);
        }
        for rule in &self.spawn_rules {
            let [x0, x1, y0, y1, z0, z1] = rule.area;
            if !rule.creature.starts_with("oteryn:creature.")
                || rule.creature.len() > 128
                || !(0..=65535).contains(&x0)
                || !(x0..=65535).contains(&x1)
                || !(0..=65535).contains(&y0)
                || !(y0..=65535).contains(&y1)
                || !(0..=15).contains(&z0)
                || !(z0..=15).contains(&z1)
                || rule
                    .stages
                    .iter()
                    .flatten()
                    .any(|key| !key.starts_with("oteryn:creature.") || key.len() > 128)
            {
                return Err(CounterError::InvalidState);
            }
        }
        for (index, definition) in self.definitions.iter().enumerate() {
            if definition.kind != CounterKind::ALL[index]
                || definition.key != definition.kind.key()
                || definition.sources.len() > 64
                || (definition.kind != CounterKind::DemonWars
                    && !definition.personal_kill_rewards.is_empty())
                || definition.personal_kill_rewards.len() > 2
            {
                return Err(CounterError::InvalidState);
            }
            for source in &definition.sources {
                let [x0, x1, y0, y1, z0, z1] = source.area;
                let max_lane = if definition.kind == CounterKind::DemonWars {
                    3
                } else {
                    2
                };
                if source.lane > max_lane
                    || source.creature.len() > 128
                    || !source.creature.starts_with("oteryn:creature.")
                    || !(0..=65535).contains(&x0)
                    || !(x0..=65535).contains(&x1)
                    || !(0..=65535).contains(&y0)
                    || !(y0..=65535).contains(&y1)
                    || !(0..=15).contains(&z0)
                    || !(z0..=15).contains(&z1)
                {
                    return Err(CounterError::InvalidState);
                }
            }
            for (index, reward) in definition.personal_kill_rewards.iter().enumerate() {
                if !(2..=3).contains(&reward.lane)
                    || !(1..=10_000).contains(&reward.goal)
                    || !reward.achievement.starts_with("oteryn:achievement/")
                    || definition.personal_kill_rewards[..index]
                        .iter()
                        .any(|previous| {
                            previous.lane == reward.lane
                                || previous.achievement == reward.achievement
                        })
                    || definition
                        .sources
                        .iter()
                        .filter(|source| source.lane == reward.lane)
                        .count()
                        != 1
                {
                    return Err(CounterError::InvalidState);
                }
            }
        }
        Ok(())
    }
    pub fn candidate(&self, creature: &str) -> bool {
        self.definitions
            .iter()
            .any(|d| d.sources.iter().any(|s| s.creature == creature))
    }
    pub fn personal_kill_reward(
        &self,
        kind: CounterKind,
        credit: Credit,
    ) -> Option<&PersonalKillReward> {
        let Credit::Kill(lane) = credit else {
            return None;
        };
        self.definitions
            .get(kind.index())?
            .personal_kill_rewards
            .iter()
            .find(|reward| reward.lane == lane)
    }
    pub fn credits(&self, creature: &str, position: (i32, i32, i16)) -> Vec<(CounterKind, Credit)> {
        self.definitions
            .iter()
            .filter(|d| !d.requires_spawn_cohort)
            .filter_map(|d| Self::matched_credit(d, creature, position))
            .collect()
    }

    /// Recover credit from the projected point's home, even if the actor moved.
    pub fn cohort_credit(
        &self,
        cohort: &str,
        creature: &str,
        home: (i32, i32, i16),
    ) -> Option<(CounterKind, Credit)> {
        let definition = self
            .definitions
            .get(CounterKind::from_key(cohort)?.index())?;
        definition.requires_spawn_cohort.then_some(())?;
        Self::matched_credit(definition, creature, home)
    }

    fn matched_credit(
        d: &Definition,
        creature: &str,
        position: (i32, i32, i16),
    ) -> Option<(CounterKind, Credit)> {
        d.sources
            .iter()
            .find(|source| {
                let [x0, x1, y0, y1, z0, z1] = source.area;
                source.creature == creature
                    && (x0..=x1).contains(&position.0)
                    && (y0..=y1).contains(&position.1)
                    && (z0..=z1).contains(&i32::from(position.2))
            })
            .map(|source| (d.kind, Credit::Kill(source.lane)))
    }
}

/// Exact native point membership is evaluated against its immutable base creature.
/// A missing target suppresses that point; it never creates a raid or a second spawn owner.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnRule {
    pub kind: CounterKind,
    pub creature: String,
    pub area: [i32; 6],
    pub stages: [Option<String>; 6],
}
impl Bindings {
    pub fn spawn_rule(&self, creature: &str, position: (i32, i32, i16)) -> Option<&SpawnRule> {
        self.spawn_rules.iter().find(|rule| {
            let [x0, x1, y0, y1, z0, z1] = rule.area;
            rule.creature == creature
                && (x0..=x1).contains(&position.0)
                && (y0..=y1).contains(&position.1)
                && (z0..=z1).contains(&i32::from(position.2))
        })
    }

    pub fn spawn_projection<'a>(
        &'a self,
        creature: &str,
        position: (i32, i32, i16),
        stages: [u8; COUNTER_COUNT],
    ) -> Option<Option<&'a str>> {
        let rule = self.spawn_rule(creature, position)?;
        Some(
            rule.stages
                .get(usize::from(stages[rule.kind.index()]))
                .and_then(Option::as_deref),
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnSource {
    pub kind: CounterKind,
    pub source: String,
    pub point: SpawnSourcePoint,
    pub evidence: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnSourcePoint {
    pub cell: SpawnSourceCell,
    pub creature: String,
    pub direction: String,
    pub respawn_ms: u64,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnSourceCell {
    pub x: u16,
    pub y: u16,
    pub floor: u8,
}

#[cfg(test)]
mod tests {
    use super::{CounterError, CounterKind, CounterState, Parameters};

    #[test]
    fn only_the_hundredth_gobble_of_a_period_calls_the_servants()
    -> Result<(), Box<dyn std::error::Error>> {
        let bindings: super::Bindings = serde_json::from_str(super::BINDINGS_JSON)?;
        let kind = CounterKind::TheirMastersVoice;
        let mut state = CounterState::new(kind, 1, false);
        let mut called = Vec::new();
        for gobble in 1..=super::FACTS.voice_goal + 5 {
            state = state
                .credit(kind, super::Credit::Task(0), &bindings.parameters, 1)
                .map_err(|error| format!("{error:?}"))?;
            if state.voice_wave_called() {
                called.push(gobble);
            }
        }
        assert_eq!(called, [super::FACTS.voice_goal]);
        Ok(())
    }

    #[test]
    fn poacher_caves_advances_only_at_save_after_credited_deaths()
    -> Result<(), Box<dyn std::error::Error>> {
        let bindings: super::Bindings = serde_json::from_str(super::BINDINGS_JSON)?;
        let kind = CounterKind::from_key("poacher_caves").ok_or("missing population owner")?;
        let assert_state = |result: Result<CounterState, CounterError>| {
            result.map_err(|error| format!("{error:?}"))
        };
        bindings.validate().map_err(|error| format!("{error:?}"))?;
        let initial = CounterState::new(kind, 1, false);
        let mut state = initial;
        let parameters = &bindings.parameters;
        let goal = parameters.poacher_caves.kills_to_advance[0];
        for n in 1..goal {
            state = assert_state(state.credit(kind, super::Credit::Kill(0), parameters, n))?;
            assert_eq!(state.stage, 1);
        }
        state = assert_state(state.at_save(kind, 2, false, parameters, 0))?;
        assert_eq!(state.stage, 1);
        assert_eq!(state.counts[0], goal - 1);
        state = assert_state(state.credit(kind, super::Credit::Kill(0), parameters, 0))?;
        assert_eq!(
            assert_state(state.at_save(kind, 2, false, parameters, 0))?,
            state
        );
        let game = assert_state(state.at_save(kind, 3, false, parameters, 0))?;
        assert_eq!(game.stage, 2);
        assert!(game.credit_generation > initial.credit_generation);
        assert!(
            game.credit(kind, super::Credit::Kill(0), parameters, 0)
                .is_err()
        );
        let gloomy = assert_state(game.at_save(kind, 4, false, parameters, 0))?;
        assert_eq!(gloomy.stage, 3);
        assert_eq!(
            assert_state(gloomy.at_save(kind, 5, false, parameters, 0))?.stage,
            1
        );
        Ok(())
    }

    #[test]
    fn poacher_caves_uses_only_the_projected_home_for_credit()
    -> Result<(), Box<dyn std::error::Error>> {
        let bindings: super::Bindings = serde_json::from_str(super::BINDINGS_JSON)?;
        let kind = CounterKind::PoacherCaves;
        let definition = &bindings.definitions[kind.index()];
        assert!(!definition.sources.is_empty());
        for source in &definition.sources {
            let [x, _, y, _, floor, _] = source.area;
            let home = (x, y, i16::try_from(floor)?);
            assert!(bindings.credits(&source.creature, home).is_empty());
            assert_eq!(
                bindings.cohort_credit(kind.key(), &source.creature, home),
                Some((kind, super::Credit::Kill(0)))
            );
            assert!(
                bindings
                    .cohort_credit(kind.key(), &source.creature, (x, y, home.2 - 1))
                    .is_none()
            );
            let rule = bindings
                .spawn_rules
                .iter()
                .find(|r| r.kind == kind && r.area == source.area)
                .ok_or("Poacher home")?;
            for stage in 1..=3 {
                let mut stages = [1; super::COUNTER_COUNT];
                stages[kind.index()] = stage;
                assert_eq!(
                    bindings.spawn_projection(&rule.creature, home, stages),
                    Some(rule.stages[usize::from(stage)].as_deref())
                );
            }
        }
        Ok(())
    }

    #[test]
    fn demon_wars_net_balance_prince_threshold() -> Result<(), CounterError> {
        let kind = CounterKind::DemonWars;
        let at_stalemate = CounterState::new(kind, 0, false);
        let parameters = Parameters::default();
        for (counts, stage) in [
            ([400, 1, 0], 4),
            ([401, 1, 0], 5),
            ([402, 1, 0], 5),
            ([1, 400, 0], 2),
            ([1, 401, 0], 1),
            ([1, 402, 0], 1),
        ] {
            let pending = CounterState {
                counts,
                ..at_stalemate
            };
            let saved = pending.at_save(kind, 1, false, &parameters, 0)?;
            assert_eq!(saved.stage, stage, "kill counts {counts:?}");
        }
        Ok(())
    }
}

/// Personal participation required in a projected World phase.
#[derive(Debug, Clone, Copy)]
pub struct PersonalPhaseGate {
    pub kind: CounterKind,
    pub stage: u8,
    pub credit_lane: u8,
    pub minimum: u64,
    pub center: (i32, i32, i16),
    pub radius: u32,
    pub exit: (i32, i32, i16),
}

impl PersonalPhaseGate {
    pub fn contains(self, (x, y, floor): (i32, i32, i16)) -> bool {
        let (cx, cy, z) = self.center;
        floor == z && x.abs_diff(cx) <= self.radius && y.abs_diff(cy) <= self.radius
    }

    pub fn awards_credit(self, kind: CounterKind, credit: Credit) -> bool {
        self.kind == kind && credit == Credit::Kill(self.credit_lane)
    }

    pub fn qualifies(self, count: u64) -> bool {
        count >= self.minimum
    }
}

// Crystal creaturescripts_raging_mage_1.lua:17–28 and BR revision 409775.
// The native projection uses the fixed tower arena around the boss spawn.
pub const PERSONAL_PHASE_GATES: [PersonalPhaseGate; 1] = [PersonalPhaseGate {
    kind: CounterKind::MagesTower,
    stage: 2,
    credit_lane: 0,
    minimum: FACTS.tower_minimum,
    center: FACTS.tower_center,
    radius: FACTS.tower_radius,
    exit: FACTS.tower_exit,
}];

pub const MAGES_TOWER_WORLD_KILLS: u64 = FACTS.mages_tower_world_kills;
pub const MAGESLAYER: &str = FACTS.mageslayer;
pub const MAGESLAYER_GOAL: u32 = FACTS.mageslayer_goal;

impl CounterState {
    /// The death that converts the energized mage begins the final encounter.
    /// Crystal's Mageslayer branch applies to energized defeats before conversion.
    pub fn mageslayer_credit(self, after: Self, credit: Credit) -> bool {
        self.stage == 1 && after.stage == 1 && credit == Credit::Kill(1)
    }
}

#[cfg(test)]
mod personal_phase_tests {
    use super::*;

    #[test]
    fn mages_tower_personal_phase_gate_and_achievement_edges() -> Result<(), CounterError> {
        let [gate] = PERSONAL_PHASE_GATES;
        let (x, y, floor) = gate.center;
        assert!(gate.contains((x + 10, y - 10, floor)));
        assert!(!gate.contains((x + 11, y, floor)));
        assert!(!gate.contains(gate.exit));
        assert!(gate.awards_credit(gate.kind, Credit::Kill(0)));
        assert!(!gate.awards_credit(gate.kind, Credit::Kill(1)));
        assert!(!gate.awards_credit(CounterKind::FireEarth, Credit::Kill(0)));
        assert!(!gate.qualifies(0));
        assert!(!gate.qualifies(249));
        assert!(gate.qualifies(250));
        let mut state = CounterState::new(gate.kind, 1, false);
        let kill = Credit::Kill(1);
        let parameters = Parameters::default();
        assert!(state.mageslayer_credit(state.credit(gate.kind, kill, &parameters, 1)?, kill));
        assert!(!state.mageslayer_credit(state, Credit::Kill(0)));
        state.counts[0] = MAGES_TOWER_WORLD_KILLS;
        let after = state.credit(gate.kind, kill, &parameters, 1)?;
        assert_eq!(after.stage, gate.stage);
        assert!(!state.mageslayer_credit(after, kill));
        assert!(!after.mageslayer_credit(after, kill));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn roshamuul_cooperative_credit_opens_both_routes_at_save() -> Result<(), CounterError> {
    let kind = CounterKind::Roshamuul;
    let [bridge, wall] = kind
        .cooperative_goals()
        .ok_or(CounterError::MissingParameter)?;
    let parameters = Parameters::default();
    let mut state = CounterState::new(kind, 1, false);
    assert_eq!(
        state.credit(kind, Credit::Task(1), &parameters, 0),
        Err(CounterError::InvalidCredit),
    );
    for _ in 1..bridge {
        state = state.credit(kind, Credit::Task(0), &parameters, 0)?;
    }
    state = state.at_save(kind, 2, false, &parameters, 0)?;
    assert_eq!((state.stage, state.counts[0]), (1, bridge - 1));
    state = state.credit(kind, Credit::Task(0), &parameters, 0)?;
    assert_eq!(state.stage, 1);
    state = state.at_save(kind, 3, false, &parameters, 0)?;
    assert_eq!((state.stage, state.credit_generation), (2, 2));
    assert_eq!(state.credit(kind, Credit::Task(0), &parameters, 0)?, state);
    for _ in 0..wall {
        state = state.credit(kind, Credit::Task(1), &parameters, 0)?;
    }
    assert_eq!(state.stage, 2);
    state = state.at_save(kind, 4, false, &parameters, 0)?;
    assert_eq!((state.stage, state.credit_generation), (3, 3));
    assert_eq!(state.at_save(kind, 5, false, &parameters, 0)?.stage, 3);
    Ok(())
}

pub mod ordered_use;
