//! Explicit save-scoped authored missions; the durable writer supplies current authority.
use super::{BoundQuest, QuestTransition, RewardCallback};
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

/// Personal mission policy from Crystal 201189f8. Shared event recurrence never
/// invents a personal requirement or turns an absent donor mission into an offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonalEventProfile {
    Unavailable { source: &'static str, line: u32 },
    SharedWorldOnly { source: &'static str, line: u32 },
    Counter { helper: &'static str },
}
const STORAGES: &str =
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/lib/core/storages.lua";

/// All eighteen M55 event identities. Empty donor entries are typed unavailable;
/// unrelated Item/taming cooldowns never manufacture personal event missions.
pub fn personal_event_profile(quest: &str) -> Option<PersonalEventProfile> {
    use PersonalEventProfile as P;
    let unavailable = |line| P::Unavailable {
        source: STORAGES,
        line,
    };
    Some(match quest {
        "oteryn:quest.awash_world_change" => P::SharedWorldOnly {
            source: "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/dronk.lua",
            line: 53,
        },
        "oteryn:quest.authored.bank_robbery_mini_world_change" => unavailable(1881),
        // Only the independently bound Wyda exchange may use this event occurrence.
        "oteryn:quest.bored_mini_world_change" => unavailable(1882),
        "oteryn:quest.authored.chakoya_iceberg_mini_world_change" => unavailable(2263),
        // Tinder Box actions_reward.lua:11-16 is a separate Item cooldown.
        "oteryn:quest.chyllfroest_mini_world_change" => unavailable(2149),
        "oteryn:quest.deeplings_worldchange" => P::Counter {
            helper: crate::quest::shared_world_progress::DEEPLING_QUEST,
        },
        "oteryn:quest.authored.demon_wars_world_change" => P::SharedWorldOnly {
            source: STORAGES,
            line: 1821,
        },
        "oteryn:quest.authored.devovorga_s_essence_mini_world_change" => unavailable(1963),
        // Crystal has no personal NPC offer. The native reset-bound journal and
        // sealed spawn deaths are admitted separately by the canonical writer.
        "oteryn:quest.authored.down_the_drain_mini_world_change" => unavailable(1884),
        "oteryn:quest.authored.fire_from_the_earth_mini_world_change" => unavailable(1885),
        "oteryn:quest.fury_gates_mini_world_change" => P::SharedWorldOnly {
            source: "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/world_changes/fury_gates.lua",
            line: 18,
        },
        // Orockle's mission dialogue is commented out: npc/orockle.lua:56-70.
        "oteryn:quest.authored.hive_born_world_change" => unavailable(1886),
        "oteryn:quest.authored.hive_outpost_mini_world_change" => unavailable(2271),
        HORSE_STATION_QUEST => P::SharedWorldOnly {
            source: "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/globalevents/spawn/horse_station_world_change.lua",
            line: 58,
        },
        "oteryn:quest.authored.insectoid_invasion_world_change" => P::SharedWorldOnly {
            source: STORAGES,
            line: 1880,
        },
        "oteryn:quest.authored.jungle_camp_mini_world_change" => unavailable(2272),
        "oteryn:quest.authored.kingsday_mini_world_change" => unavailable(1888),
        "oteryn:quest.authored.lumberjack_mini_world_change" => unavailable(1893),
        _ => return None,
    })
}

/// Helpers retain their durable identity; only their guarded completion can
/// complete the corresponding canonical quest. This mapping grants no progress.
pub fn counter_canonical_quest(helper: &str) -> Option<&'static str> {
    match helper {
        crate::quest::shared_world_progress::HIVE_QUEST => {
            Some("oteryn:quest.authored.hive_born_world_change")
        }
        crate::quest::shared_world_progress::DEEPLING_QUEST => {
            Some("oteryn:quest.deeplings_worldchange")
        }
        _ => None,
    }
}

/// The current source-cycle snapshot backs both helper and canonical observers.
pub fn counter_helper_quest(quest: &str) -> Option<&'static str> {
    use crate::quest::shared_world_progress::{DEEPLING_QUEST, HIVE_QUEST};
    match quest {
        HIVE_QUEST | "oteryn:quest.authored.hive_born_world_change" => Some(HIVE_QUEST),
        DEEPLING_QUEST | "oteryn:quest.deeplings_worldchange" => Some(DEEPLING_QUEST),
        _ => None,
    }
}

/// Match Wyda's authored Blood Herb opening while keeping the event mission unavailable.
pub fn wyda_blood_herb_opening(callback: &RewardCallback) -> bool {
    const KEY: &str = "oteryn:quest-reward/r4-d06-bored-wyda-mission";
    if callback.quest != "oteryn:quest.bored_mini_world_change"
        || callback.npc != "oteryn:npc.wyda"
        || callback.key != KEY
    {
        return false;
    }
    static OPENING: OnceLock<Option<RewardCallback>> = OnceLock::new();
    OPENING
        .get_or_init(|| {
            let (_, document) = crate::r4_entries::R4_AUTHORED_BINDINGS
                .iter()
                .find(|(name, _)| *name == "r4_d06_bored_mini_world_change.json")?;
            let bindings = super::Bindings::parse(document.as_bytes()).ok()?;
            bindings
                .reward_callbacks()
                .find(|row| row.key == KEY)
                .cloned()
        })
        .as_ref()
        == Some(callback)
}

/// Wyda's Blood Herb prompt, paid turn-in and decline under the Bored event quest.
pub fn bored_witch_exchange(callback: &RewardCallback) -> bool {
    callback.quest == "oteryn:quest.bored_mini_world_change"
        && callback.npc == "oteryn:npc.wyda"
        && match callback.key.as_str() {
            "oteryn:quest-reward/r4-d06-bored-wyda-herb-exchange" => {
                callback
                    .weighted_exchange
                    .as_ref()
                    .and_then(|exchange| exchange.world_change.as_deref())
                    == Some("bored")
            }
            "oteryn:quest-reward/r4-d06-bored-wyda-herb-prompt"
            | "oteryn:quest-reward/r4-d06-bored-wyda-herb-decline" => {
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
    {
        return true;
    }
    if callback.quest == "oteryn:quest.authored.demon_wars_world_change"
        && matches!(
            callback.key.as_str(),
            "oteryn:quest-reward/demon-wars/briefing" | "oteryn:quest-reward/demon-wars/report"
        )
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
pub const HORSE_STATION_QUEST: &str = "oteryn:quest.horse_station_world_change";
pub const HORSE_RENTAL_TRACK: &str = "oteryn:quest-progress/horse-station/rental-start";
pub const HORSE_RENTAL_MOUNTS: [&str; 3] = [
    "oteryn:content.mount.rented_horse",
    "oteryn:content.mount.rented_horse_brown",
    "oteryn:content.mount.rented_horse_gray",
];
pub const HORSE_RENTAL_CALLBACKS: [&str; 2] = [
    "oteryn:quest-reward/horse-station/appaloosa/rent",
    "oteryn:quest-reward/horse-station/palomino/rent",
];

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
