//! W11 Rotten Blood progression, owned by Quest rather than an encounter engine.
//!
//! Source: Crystal 201189f, `rotten_blood_quest/actions_sacrifice.lua:4-29`,
//! `movements_blood_entrance.lua:20-32`, `bloodshade_rotten.lua:143-151`;
//! Global manual captured in `docs/reference/tibia-manual/characters.md:165`.
//! PR2784 owner answers select persistent distinct boss flags, a 68-hour final
//! cooldown and cleanse cooldown, and the first base Decaying Defender outfit.

pub mod area_icons;
pub mod charges;
pub mod flames;

use super::mechanic_tables::{self, Key, leaked};
use serde::{Deserialize, Serialize};

mod altar_transition;
pub(crate) use altar_transition::transition as altar_transition;

use crate::quest::native_facts::facts;

// Crystal 201189f data-global/lib/core/storages.lua:3069 (access door).
facts! {
    "../../../../../content/quests/native-facts/rotten-blood.json",
    pub REQUIRED_LEVEL: u32,
    pub ACCESS_TRACK: text,
    pub QUEST: text,
    pub ACCESS_DOOR_TRACK: text,
    pub ACCESS_DOOR_STORAGE: u16,
    pub START: text,
    pub RESTORE_DOOR: text,
    pub ACKNOWLEDGE_CHAIN: text,
    pub SACRIFICE: text,
    pub PURCHASE_ACCESS: text,
    pub SACRIFICIAL_PLATE_APPEARANCE: u16,
    pub BLOODY_TEARS_ITEM: u32,
    pub ACCESS_PRICE: u64,
    pub CLEANSE_COOLDOWN_SECONDS: u64,
    pub GLOOM_INITIAL_RANGE_TILES: u16,
    pub GLOOM_JUMP_RANGE_TILES: u16,
    pub GLOOM_BASE_DAMAGE: u32,
    pub GLOOM_JUMP_NUMERATOR: u32,
    pub GLOOM_JUMP_DENOMINATOR: u32,
    pub GLOOM_CASTER_DAMAGE: u32,
    pub GLOOM_CASTER_NUMERATOR: u32,
    pub GLOOM_MAX_TARGETS: u8,
    pub ROTTEN_CHARGE_ROOM_DAMAGE: u32,
    TEARS_KEY: text,
    TEARS_REQUIRED: u16,
    TEARS_MISSING: text,
    UNSTARTED: u8,
    STARTED: u8,
    LAST_PURCHASE_STAGE: u8,
    LAST_SACRIFICE_STAGE: u8,
    ACCESS_GRANTED: u8,
    CHAIN_ACKNOWLEDGED: u8,
    MAX_TAINTS: u8,
    FAILURE_LOSS: u8,
    INACTIVE: i64,
    ACTIVE: i64,
    ICHGAHAL: text,
    MURCION: text,
    VEMIATH: text,
    CHAGORZ: text,
    BAKRAGORE: text,
}

const ALL_CHILDREN: u8 = (1 << RottenBloodBoss::CHILDREN.len()) - 1;

/// Crystal201189f monster/quests/rotten_blood_quest/rottenEssences.lua:1-28.
/// Source Player storage facts share the established Quest track owner.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EssenceSource {
    #[serde(deserialize_with = "leaked")]
    pub item: Key,
    #[serde(deserialize_with = "leaked")]
    pub track: Key,
    #[serde(deserialize_with = "leaked")]
    pub transition: Key,
}
pub fn essences() -> &'static [EssenceSource] {
    &mechanic_tables::get().rotten_essences
}
pub fn essence(item: &str) -> Option<&'static EssenceSource> {
    essences().iter().find(|source| source.item == item)
}

/// Fixed source callback, registered through the existing literal USE owner.
/// Crystal registers item 43891 globally, so the selected native map placement
/// (not client item identity) is the selector. The stateful item rule is applied
/// by the existing quest callback consumption owner under the Character lock.
pub(crate) fn altar_callback() -> super::world_callbacks::Callback {
    use super::world_callbacks::{Callback, ItemOnTarget, Selector, Storage, Trigger};
    Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,
world_change: None,
        actor_kind: Default::default(), opening_only: false, requires_world_admission: false,
        key: SACRIFICE.into(), quest: QUEST.into(), trigger: Trigger::Use,
        selector: Selector { target_definition: None, position_aliases: Vec::new(),ordinal:None, native: None, position: None, unique: None, action: None,
            appearance: Some(SACRIFICIAL_PLATE_APPEARANCE) },
        lever: None, reversible: false, passages: Vec::new(), teleport: None, facing: None, effects: Default::default(),
        state_ops: Vec::new(), world_requirements: Vec::new(),
        storage: vec![Storage {add: None, read_only: false, set_if: None,  track: ACCESS_TRACK.into(), minimum: UNSTARTED.into(), maximum: LAST_SACRIFICE_STAGE.into(), set: STARTED.into(), preserve: false, increment: false, at_least: false }],
        minimum_level: None, character_requirements: None, experience: None, monk_reward: None, offerings: Vec::new(),
        item_on_target: Some(ItemOnTarget { source_fluid_subtype: None,on_step: false, ingredients: Vec::new(), target_remove: false, selected_instance: false, item: TEARS_KEY.into(), count: TEARS_REQUIRED,
            alternatives: Vec::new(), replacement: None, target_replacement: None, reusable: false }),
        return_on_failure: false, failure_teleport: None,
        failure_message: Some(TEARS_MISSING.into()),
        success_message: None, native_rule: None,
        sources: vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/rotten_blood_quest/actions_sacrifice.lua:4-33".into()],
    }
}

/// Extend the existing fixed Quest catalogue, keeping access and resources in
/// its established receipt owner. Paid access cannot use the generic public
/// transition entry point; the paid NPC transaction supplies its fee proof.
pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestTrack, QuestTransition};
    let mut tracks = catalogue.tracks.values().cloned().collect::<Vec<_>>();
    if let Some(track) = tracks.iter_mut().find(|track| track.key == ACCESS_TRACK) {
        *track = QuestTrack {
            key: ACCESS_TRACK.into(),
            quest: QUEST.into(),
            initial: UNSTARTED.into(),
            min: UNSTARTED.into(),
            max: CHAIN_ACKNOWLEDGED.into(),
        };
    } else {
        tracks.push(QuestTrack {
            key: ACCESS_TRACK.into(),
            quest: QUEST.into(),
            initial: UNSTARTED.into(),
            min: UNSTARTED.into(),
            max: CHAIN_ACKNOWLEDGED.into(),
        });
    }
    tracks.push(QuestTrack {
        key: ACCESS_DOOR_TRACK.into(),
        quest: QUEST.into(),
        initial: INACTIVE,
        min: INACTIVE,
        max: ACTIVE,
    });
    let mut transitions = catalogue
        .transitions
        .values()
        .filter(|transition| transition.key != SACRIFICE)
        .cloned()
        .collect::<Vec<_>>();
    let effect = |track: &str, from, effect| QuestEffect {
        track: track.into(),
        from,
        effect,
    };
    for (key, effects) in [
        (
            START,
            vec![
                effect(
                    ACCESS_TRACK,
                    QuestComparison::Eq(UNSTARTED.into()),
                    QuestEffectKind::Set(STARTED.into()),
                ),
                effect(
                    ACCESS_DOOR_TRACK,
                    QuestComparison::Eq(INACTIVE),
                    QuestEffectKind::Set(ACTIVE),
                ),
            ],
        ),
        (
            RESTORE_DOOR,
            vec![
                effect(
                    ACCESS_TRACK,
                    QuestComparison::Between(STARTED.into(), CHAIN_ACKNOWLEDGED.into()),
                    QuestEffectKind::Add(0),
                ),
                effect(
                    ACCESS_DOOR_TRACK,
                    QuestComparison::Eq(INACTIVE),
                    QuestEffectKind::Set(ACTIVE),
                ),
            ],
        ),
        // Crystal bloodshade_rotten.lua:136-142 acknowledges the four-child
        // chain after the entrance's already-earned access prerequisite.
        (
            ACKNOWLEDGE_CHAIN,
            vec![effect(
                ACCESS_TRACK,
                QuestComparison::Eq(ACCESS_GRANTED.into()),
                QuestEffectKind::Set(CHAIN_ACKNOWLEDGED.into()),
            )],
        ),
        (
            PURCHASE_ACCESS,
            vec![effect(
                ACCESS_TRACK,
                QuestComparison::Between(UNSTARTED.into(), LAST_PURCHASE_STAGE.into()),
                QuestEffectKind::Set(ACCESS_GRANTED.into()),
            )],
        ),
    ] {
        transitions.push(QuestTransition {
            world_change: None,
            key: key.into(),
            quest: QUEST.into(),
            effects,
            completes: false,
            experience: None,
        });
    }
    transitions.push(altar_transition());
    for source in essences() {
        if transitions
            .iter()
            .any(|transition| transition.key == source.transition)
        {
            return Err("duplicate source Rotten essence transition".into());
        }
        if let Some(track) = tracks.iter_mut().find(|track| track.key == source.track) {
            if track.quest != QUEST
                || !(-1..=0).contains(&track.initial)
                || !(-1..=0).contains(&track.min)
                || track.max != ACTIVE
            {
                return Err("conflicting source Rotten essence track".into());
            }
            // Generic world callbacks use -1 for absent storage. The existing
            // essence owner normalizes that same inactive state to0.
            track.initial = INACTIVE;
            track.min = INACTIVE;
        } else {
            tracks.push(QuestTrack {
                key: source.track.into(),
                quest: QUEST.into(),
                initial: INACTIVE,
                min: INACTIVE,
                max: ACTIVE,
            });
        }
        transitions.push(QuestTransition {
            world_change: None,
            key: source.transition.into(),
            quest: QUEST.into(),
            effects: vec![effect(
                source.track,
                QuestComparison::Eq(INACTIVE),
                QuestEffectKind::Set(ACTIVE),
            )],
            completes: false,
            experience: None,
        });
    }
    super::QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|error| format!("{error:?}"))
}

/// Each bit names a distinct child. Retry timers belong to the shared encounter
/// owner and must never be used as the lifetime of these Quest flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum RottenBloodBoss {
    Ichgahal = 0,
    Murcion = 1,
    Vemiath = 2,
    Chagorz = 3,
    Bakragore = 4,
}

impl RottenBloodBoss {
    pub const CHILDREN: [Self; 4] = [Self::Ichgahal, Self::Murcion, Self::Vemiath, Self::Chagorz];

    pub fn from_creature_key(key: &str) -> Option<Self> {
        Self::CHILDREN
            .into_iter()
            .chain([Self::Bakragore])
            .find(|boss| boss.creature_key() == key)
    }

    pub const fn creature_key(self) -> &'static str {
        match self {
            Self::Ichgahal => ICHGAHAL,
            Self::Murcion => MURCION,
            Self::Vemiath => VEMIATH,
            Self::Chagorz => CHAGORZ,
            Self::Bakragore => BAKRAGORE,
        }
    }

    const fn flag(self) -> Option<u8> {
        match self {
            Self::Bakragore => None,
            child => Some(1 << child as u8),
        }
    }
}

/// Explicit durable fields; a missing row represents this default state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredRottenBloodState")]
pub struct RottenBloodState {
    access_stage: u8,
    regular_taints: u8,
    child_flags: u8,
    final_taint: bool,
    completed: bool,
    last_cleanse_at: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRottenBloodState {
    access_stage: u8,
    regular_taints: u8,
    child_flags: u8,
    final_taint: bool,
    completed: bool,
    last_cleanse_at: Option<u64>,
}

impl TryFrom<StoredRottenBloodState> for RottenBloodState {
    type Error = &'static str;

    fn try_from(state: StoredRottenBloodState) -> Result<Self, Self::Error> {
        Self::from_stored(
            state.access_stage,
            state.regular_taints,
            state.child_flags,
            state.final_taint,
            state.completed,
            state.last_cleanse_at,
        )
        .map_err(|_| "invalid stored Rotten Blood state")
    }
}

impl RottenBloodState {
    pub fn from_stored(
        access_stage: u8,
        regular_taints: u8,
        child_flags: u8,
        final_taint: bool,
        completed: bool,
        last_cleanse_at: Option<u64>,
    ) -> Result<Self, RottenBloodRefusal> {
        if access_stage > CHAIN_ACKNOWLEDGED
            || regular_taints > MAX_TAINTS
            || child_flags > ALL_CHILDREN
        {
            return Err(RottenBloodRefusal::InvalidState);
        }
        Ok(Self {
            access_stage,
            regular_taints,
            child_flags,
            final_taint,
            completed,
            last_cleanse_at,
        })
    }

    pub const fn access(&self) -> bool {
        self.access_stage >= ACCESS_GRANTED
    }

    pub const fn access_stage(&self) -> u8 {
        self.access_stage
    }

    pub const fn regular_taints(&self) -> u8 {
        self.regular_taints
    }

    pub const fn child_flags(&self) -> u8 {
        self.child_flags
    }

    pub const fn final_taint(&self) -> bool {
        self.final_taint
    }

    pub const fn completed(&self) -> bool {
        self.completed
    }

    pub const fn last_cleanse_at(&self) -> Option<u64> {
        self.last_cleanse_at
    }

    pub const fn chain_ready(&self) -> bool {
        self.child_flags == ALL_CHILDREN
    }

    pub const fn holds_child(&self, boss: RottenBloodBoss) -> bool {
        match boss.flag() {
            Some(flag) => self.child_flags & flag != 0,
            None => false,
        }
    }

    pub fn validate_entry(
        &self,
        level: u32,
        boss: Option<RottenBloodBoss>,
    ) -> Result<(), RottenBloodRefusal> {
        if level < REQUIRED_LEVEL {
            return Err(RottenBloodRefusal::LevelTooLow);
        }
        if !self.access() {
            return Err(RottenBloodRefusal::AccessMissing);
        }
        if boss == Some(RottenBloodBoss::Bakragore) && !self.chain_ready() {
            return Err(RottenBloodRefusal::ChainIncomplete);
        }
        Ok(())
    }

    /// Crystal torkada.lua:58-88. The callback supplies the durable level.
    pub fn begin_mission(self, level: u32) -> Result<Self, RottenBloodRefusal> {
        if level < REQUIRED_LEVEL {
            return Err(RottenBloodRefusal::LevelTooLow);
        }
        if self.access_stage != UNSTARTED {
            return Err(RottenBloodRefusal::WrongStage);
        }
        Ok(Self {
            access_stage: STARTED,
            ..self
        })
    }

    /// Fandom Rotten Blood Quest/Spoiler, Method. A character reaching the plate
    /// before the mission must pay the same two tears as a blessed character.
    /// Only the final two uses in Crystal actions_sacrifice.lua consume tears.
    pub fn sacrifice(self, tears_held: u32) -> Result<AccessChange, RottenBloodRefusal> {
        if self.access() {
            return Err(RottenBloodRefusal::AlreadyHasAccess);
        }
        if tears_held < u32::from(TEARS_REQUIRED) {
            return Err(RottenBloodRefusal::MissingBloodyTear);
        }
        Ok(AccessChange {
            state: Self {
                access_stage: self.access_stage + 1,
                ..self
            },
            tears_consumed: u32::from(self.access_stage > STARTED) * u32::from(TEARS_REQUIRED),
            gold_consumed: 0,
        })
    }

    /// Crystal bloodshade_sacrifice.lua:69-89. Resource consumption is performed
    /// by the existing wallet/item owner in the same transaction as this change.
    pub fn purchase_access(self, available_gold: u64) -> Result<AccessChange, RottenBloodRefusal> {
        if self.access_stage > LAST_PURCHASE_STAGE {
            return Err(RottenBloodRefusal::WrongStage);
        }
        if available_gold < ACCESS_PRICE {
            return Err(RottenBloodRefusal::InsufficientGold);
        }
        Ok(AccessChange {
            state: Self {
                access_stage: ACCESS_GRANTED,
                ..self
            },
            tears_consumed: 0,
            gold_consumed: ACCESS_PRICE,
        })
    }

    /// Only a qualifying, damaging participant receives a taint. The shared
    /// native kill owner determines party membership and contribution; no wire
    /// payload is permitted to assert these facts.
    pub fn defeat_child(
        self,
        boss: RottenBloodBoss,
        party_minimum: u8,
        dealt_damage: bool,
    ) -> Result<Self, RottenBloodRefusal> {
        if !self.access() {
            return Err(RottenBloodRefusal::AccessMissing);
        }
        let flag = boss.flag().ok_or(RottenBloodRefusal::NotChildBoss)?;
        if party_minimum > MAX_TAINTS || party_minimum > self.regular_taints {
            return Err(RottenBloodRefusal::InvalidPartyMinimum);
        }
        if !dealt_damage {
            return Err(RottenBloodRefusal::NoDamageContribution);
        }
        if self.regular_taints != party_minimum {
            return Err(RottenBloodRefusal::PartyMinimumMismatch);
        }
        if self.child_flags & flag != 0 {
            return Err(RottenBloodRefusal::AlreadyHoldsChild);
        }
        if self.regular_taints == MAX_TAINTS {
            return Err(RottenBloodRefusal::TaintLimit);
        }
        Ok(Self {
            regular_taints: self.regular_taints + 1,
            child_flags: self.child_flags | flag,
            ..self
        })
    }

    /// Owner ANSWER6547536027: first verified victory grants the base outfit,
    /// no addon; reset only the regular cycle and retain the final taint.
    pub fn defeat_final(self, dealt_damage: bool) -> Result<FinalVictory, RottenBloodRefusal> {
        if !self.access() {
            return Err(RottenBloodRefusal::AccessMissing);
        }
        if !self.chain_ready() {
            return Err(RottenBloodRefusal::ChainIncomplete);
        }
        if !dealt_damage {
            return Err(RottenBloodRefusal::NoDamageContribution);
        }
        Ok(FinalVictory {
            state: Self {
                regular_taints: 0,
                child_flags: 0,
                final_taint: true,
                completed: true,
                ..self
            },
            grant_base_outfit: !self.completed,
        })
    }

    /// Owner ANSWER6547661530, pending a structured Global transcript: only the
    /// shared owner's unsuccessful terminal outcome may choose this pair once.
    /// A player death or disconnect alone never clears a flag or taint.
    pub fn fail_final(self, removed_child_flags: u8) -> Result<Self, RottenBloodRefusal> {
        if removed_child_flags > ALL_CHILDREN
            || removed_child_flags.count_ones() != u32::from(FAILURE_LOSS)
            || self.child_flags & removed_child_flags != removed_child_flags
        {
            return Err(RottenBloodRefusal::InvalidFailureSelection);
        }
        Ok(Self {
            regular_taints: self.regular_taints.saturating_sub(FAILURE_LOSS),
            child_flags: self.child_flags & !removed_child_flags,
            ..self
        })
    }

    /// Owner ANSWER6547535436: first cleanse is immediate; only a successful
    /// cleanse advances the 68h clock. A regular cleanse keeps the final taint.
    pub fn cleanse(self, mode: CleanseMode, now: u64) -> Result<Self, RottenBloodRefusal> {
        if self.regular_taints == 0
            && self.child_flags == 0
            && (!matches!(mode, CleanseMode::All) || !self.final_taint)
        {
            return Err(RottenBloodRefusal::NothingToCleanse);
        }
        if let Some(last) = self.last_cleanse_at {
            let available = last
                .checked_add(CLEANSE_COOLDOWN_SECONDS)
                .ok_or(RottenBloodRefusal::InvalidTimestamp)?;
            if now < available {
                return Err(RottenBloodRefusal::CleanseCooldown {
                    available_at: available,
                });
            }
        }
        Ok(Self {
            regular_taints: 0,
            child_flags: 0,
            final_taint: self.final_taint && !matches!(mode, CleanseMode::All),
            last_cleanse_at: Some(now),
            ..self
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CleanseMode {
    Regular,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessChange {
    pub state: RottenBloodState,
    pub tears_consumed: u32,
    pub gold_consumed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalVictory {
    pub state: RottenBloodState,
    pub grant_base_outfit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RottenBloodRefusal {
    InvalidState,
    InvalidTimestamp,
    LevelTooLow,
    AccessMissing,
    WrongStage,
    AlreadyHasAccess,
    MissingBloodyTear,
    InsufficientGold,
    NotChildBoss,
    InvalidPartyMinimum,
    NoDamageContribution,
    PartyMinimumMismatch,
    AlreadyHoldsChild,
    TaintLimit,
    ChainIncomplete,
    InvalidFailureSelection,
    NothingToCleanse,
    CleanseCooldown { available_at: u64 },
}

impl std::fmt::Display for RottenBloodRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Rotten Blood progression refused: {self:?}")
    }
}

impl std::error::Error for RottenBloodRefusal {}

#[cfg(test)]
#[path = "rotten_blood_tests.rs"]
mod tests;
