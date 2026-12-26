//! Explicit save-scoped authored missions; the durable writer supplies current authority.
use super::{
    BoundQuest, PersonalEventProfile, QuestTransition, RewardCallback, personal_event_profile,
};
use crate::quest::QuestComparison;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Occurrence {
    ServerSave {
        world_change: String,
        restart: Box<RewardCallback>,
    },
}

impl Occurrence {
    pub(super) fn restart(&self) -> &RewardCallback {
        match self {
            Self::ServerSave { restart, .. } => restart,
        }
    }
    pub(super) fn gate(&self) -> &str {
        match self {
            Self::ServerSave { world_change, .. } => world_change,
        }
    }
    pub(super) fn validate(&self, quest: &BoundQuest) -> Result<(), String> {
        let callback = self.restart();
        if self.gate().is_empty()
            || self.gate().len() > 128
            || !self
                .gate()
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_@".contains(&b))
            || callback.storage.is_empty()
            || callback.storage.len() > crate::quest::QUESTSTATE0_RL_02
        {
            return Err("authored save occurrence gate/reset bounds".into());
        }
        let mut tracks = BTreeSet::new();
        for storage in &callback.storage {
            let declared = quest
                .tracks
                .iter()
                .find(|track| track.key == storage.track)
                .ok_or("save reset requires an owned track")?;
            if !tracks.insert(&storage.track)
                || storage.minimum != declared.minimum
                || storage.maximum != declared.maximum
                || storage.set != declared.initial
                || storage.preserve
                || storage.increment
                || storage.at_least
            {
                return Err("save reset must restore declared mission defaults".into());
            }
        }
        if !callback.is_save_restart_only() {
            return Err("authored save restart must be a pure owned NPC reset".into());
        }
        crate::quest::reward_callbacks::validate_callbacks(std::slice::from_ref(callback))
    }
    pub(in crate::quest) fn qualify(&self, transition: &mut QuestTransition) {
        transition.world_change = Some(self.gate().into());
    }
    pub(in crate::quest) fn transition(&self) -> Result<QuestTransition, String> {
        let mut transition = crate::quest::reward_callbacks::primary_transition(self.restart())?;
        for effect in &mut transition.effects {
            effect.from = QuestComparison::Any;
        }
        self.qualify(&mut transition);
        Ok(transition)
    }
}

crate::quest::native_facts::objects::facts!("occurrence.json",
    opening: &'static str => text,
    bored_quest: &'static str => text,
    wyda: &'static str => text,
    exchange: &'static str => text,
    gate: &'static str => text,
    prompt: &'static str => text,
    decline: &'static str => text,
    horse_station: &'static str => text,
    rental_track: &'static str => text,
    horse_rental_mounts: [&'static str; 3] => texts,
    horse_rental_callbacks: [&'static str; 2] => texts,
);

const BLOOD_HERB_KEY: &str = FACTS.opening;

pub(super) fn parse_blood_herb_opening(document: &str) -> Option<RewardCallback> {
    let bindings = super::Bindings::parse(document.as_bytes()).ok()?;
    bindings
        .reward_callbacks()
        .find(|row| row.key == BLOOD_HERB_KEY)
        .cloned()
}

/// Wyda's authored Blood Herb opening; the boot refuses its absence.
pub(in crate::quest) fn blood_herb_opening() -> Option<&'static RewardCallback> {
    static OPENING: OnceLock<Option<RewardCallback>> = OnceLock::new();
    OPENING
        .get_or_init(|| {
            let (_, document) = crate::r4_entries::R4_AUTHORED_BINDINGS
                .iter()
                .find(|(name, _)| *name == "r4_d06_bored_mini_world_change.json")?;
            parse_blood_herb_opening(document)
        })
        .as_ref()
}

/// Match Wyda's authored Blood Herb opening while keeping the event mission unavailable.
pub fn wyda_blood_herb_opening(callback: &RewardCallback) -> bool {
    if callback.quest != FACTS.bored_quest
        || callback.npc != FACTS.wyda
        || callback.key != BLOOD_HERB_KEY
    {
        return false;
    }
    blood_herb_opening() == Some(callback)
}

/// Wyda's Blood Herb prompt, paid turn-in and decline under the Bored event quest.
pub fn bored_witch_exchange(callback: &RewardCallback) -> bool {
    callback.quest == FACTS.bored_quest
        && callback.npc == FACTS.wyda
        && match callback.key.as_str() {
            key if key == FACTS.exchange => {
                callback
                    .weighted_exchange
                    .as_ref()
                    .and_then(|exchange| exchange.world_change.as_deref())
                    == Some(FACTS.gate)
            }
            key if key == FACTS.prompt || key == FACTS.decline => {
                callback.take.is_empty() && callback.give.is_none()
            }
            _ => false,
        }
}

/// Do not advertise absent donor missions through the native NPC adapter.
pub fn personal_event_offered(callback: &RewardCallback) -> bool {
    if crate::quest::world_change_journals::lumberjack_dialogue(callback)
        || wyda_blood_herb_opening(callback)
        || bored_witch_exchange(callback)
        || super::personal_events::offers(callback)
    {
        return true;
    }
    !matches!(
        personal_event_profile(&callback.quest),
        Some(
            PersonalEventProfile::Unavailable { .. } | PersonalEventProfile::SharedWorldOnly { .. }
        )
    ) && crate::quest::shared_world_progress::accepted_task(&callback.key).is_none()
}

/// Shared World phase owns the station. The character track records a paid
/// rental start only, and never acts as a World transition by itself.
pub const HORSE_STATION_QUEST: &str = FACTS.horse_station;
pub const HORSE_RENTAL_TRACK: &str = FACTS.rental_track;
pub const HORSE_RENTAL_MOUNTS: [&str; 3] = FACTS.horse_rental_mounts;
pub const HORSE_RENTAL_CALLBACKS: [&str; 2] = FACTS.horse_rental_callbacks;

/// The installed landmark journey predates the two rental callbacks. Preserve
/// its exact definition hash and the new track's canonical zero default.
pub(in crate::quest) fn retain_horse_station_predecessor(
    catalogue: &mut super::QuestStateCatalogue,
) {
    use crate::quest::{NpcDefinitionPredecessor, definition_hash};
    if !HORSE_RENTAL_CALLBACKS
        .iter()
        .all(|key| catalogue.transition(key).is_some())
    {
        return;
    }
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(_, track)| track.quest == HORSE_STATION_QUEST && track.key != HORSE_RENTAL_TRACK)
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| {
            transition.quest == HORSE_STATION_QUEST
                && !transition
                    .effects
                    .iter()
                    .any(|effect| effect.track == HORSE_RENTAL_TRACK)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let hash = definition_hash(HORSE_STATION_QUEST, &tracks, &transitions);
    catalogue
        .predecessors
        .entry(HORSE_STATION_QUEST.into())
        .or_default()
        .push(NpcDefinitionPredecessor {
            hash,
            defaults: [(HORSE_RENTAL_TRACK.into(), 0)].into(),
        });
}
