//! Closed native quest death bindings with qualified source witnesses.
//! HeartBossDeath: creaturescripts_heart_boss_death.lua:26-138 (room players);
//! Court Warlock: court_warlock_fight.lua:323-329 (room players);
//! MagmaBubbleDeath: creaturescripts_magma_bubble_death.lua:12-23 (damage map);
//! GoblinLeaderDeath: creaturescripts_goblin_leader_kill.lua:3-8 (damaging players).
//! Herald: Crystal 9f5a72c creaturescripts_herald_of_fire.lua:43-45, local top-damage recipient.
use super::reward_callbacks::OutfitReward;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Debug, Clone, Deserialize)]
pub struct Effect {
    pub track: String,
    pub default: i64,
    pub from: Comparison,
    #[serde(default)]
    pub set: Option<i64>,
    #[serde(default)]
    pub add: Option<i64>,
    #[serde(default)]
    pub raise_to: Option<i64>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct Comparison {
    kind: String,
    #[serde(default)]
    value: i64,
    #[serde(default)]
    maximum: i64,
}
impl Comparison {
    fn comparison(&self) -> Result<QuestComparison, String> {
        match self.kind.as_str() {
            "any" => Ok(QuestComparison::Any),
            "eq" => Ok(QuestComparison::Eq(self.value)),
            "ne" => Ok(QuestComparison::Ne(self.value)),
            "lt" => Ok(QuestComparison::Lt(self.value)),
            "le" => Ok(QuestComparison::Le(self.value)),
            "ge" => Ok(QuestComparison::Ge(self.value)),
            "between" if self.value <= self.maximum => {
                Ok(QuestComparison::Between(self.value, self.maximum))
            }
            _ => Err("unknown source death comparison".into()),
        }
    }
    fn accepts(&self, value: i64) -> bool {
        match self.kind.as_str() {
            "any" => true,
            "eq" => value == self.value,
            "ne" => value != self.value,
            "lt" => value < self.value,
            "le" => value <= self.value,
            "ge" => value >= self.value,
            "between" => (self.value..=self.maximum).contains(&value),
            _ => false,
        }
    }
}
#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub creature: String,
    #[serde(default)]
    creature_aliases: Vec<String>,
    pub transition: String,
    pub effects: Vec<Effect>,
    /// Account appearance granted in the same transaction as the death transition.
    #[serde(default)]
    pub outfit_reward: Option<OutfitReward>,
    pub room: Option<[i32; 5]>,
    #[serde(default)]
    pub reward_destination: Option<super::world_callbacks::Position>,
    /// Credit only an exact terminal from this admitted encounter callback.
    #[serde(default)]
    pub encounter_source: Option<String>,
    /// Canonical account outfit grant for this qualified room death.
    #[serde(default)]
    pub base_outfit: Option<String>,
    #[serde(default)]
    pub achievement: Option<String>,
    #[serde(default)]
    requires_damage: bool,
    /// A qualified local source rule may require the present most-damage player.
    #[serde(default)]
    pub top_damage_only: bool,
    /// Crystal onDeathForParty uses the present top-damage player's shared-XP roster.
    #[serde(default)]
    pub top_damage_party: bool,
    #[serde(default)]
    pub protected_victory: Option<bool>,
    define_transition: bool,
    #[serde(default)]
    pub encounter_only: bool,
    #[serde(default)]
    refine_computed: bool,
    /// Only mission-start guards are revision predecessors for cumulative counters.
    /// Counter increments from earlier queued deaths must not invalidate later ones.
    pub epoch_tracks: Option<Vec<String>>,
    #[serde(skip)]
    pub quest: String,
}
impl Rule {
    pub fn room_reward(&self) -> Option<&'static PrepareDeathReward> {
        prepare_death_reward(&self.creature).filter(|reward| {
            self.base_outfit.as_deref() == Some(reward.outfit_grant)
                && self.achievement.as_deref() == Some(reward.achievement)
        })
    }

    /// False requires an admitted protected encounter victory, either outcome.
    /// True requires all of the exact protected actors to survive that victory.
    pub fn admits_protected_survivors(&self, observed: Option<bool>) -> bool {
        self.protected_victory
            .is_none_or(|preserved| observed.is_some_and(|survived| !preserved || survived))
    }

    pub fn matches_creature(&self, creature: &str) -> bool {
        self.creature == creature || self.creature_aliases.iter().any(|alias| alias == creature)
    }

    pub fn active(&self, tracks: &BTreeMap<String, i64>) -> bool {
        self.effects.iter().all(|e| {
            e.from
                .accepts(tracks.get(&e.track).copied().unwrap_or(e.default))
        })
    }
    /// Room or damage evidence without a qualified party observation.
    pub fn recipient(&self, position: [i32; 3], dealt_damage: bool) -> bool {
        self.recipient_with_party(position, dealt_damage, false)
    }

    pub fn recipient_with_party(
        &self,
        position: [i32; 3],
        dealt_damage: bool,
        in_top_damage_party: bool,
    ) -> bool {
        if self.requires_damage && !dealt_damage {
            return false;
        }
        if self.top_damage_party {
            return in_top_damage_party;
        }
        match self.room {
            Some([x1, y1, x2, y2, z]) => {
                position[2] == z
                    && (x1..=x2).contains(&position[0])
                    && (y1..=y2).contains(&position[1])
            }
            None => dealt_damage,
        }
    }
    fn computed_predecessor(mut transition: QuestTransition) -> QuestTransition {
        for effect in &mut transition.effects {
            effect.effect = QuestEffectKind::Computed;
        }
        transition
    }

    pub(super) fn transition(&self) -> Result<QuestTransition, String> {
        Ok(QuestTransition {
            key: self.transition.clone(),
            quest: self.quest.clone(),
            effects: self
                .effects
                .iter()
                .map(|e| {
                    Ok(QuestEffect {
                        track: e.track.clone(),
                        from: e.from.comparison()?,
                        effect: match (e.set, e.add, e.raise_to) {
                            (Some(value), None, None) => QuestEffectKind::Set(value),
                            (None, Some(value), None) => QuestEffectKind::Add(value),
                            (None, None, Some(value)) => QuestEffectKind::RaiseTo(value),
                            _ => return Err("ambiguous source death effect".into()),
                        },
                    })
                })
                .collect::<Result<_, String>>()?,
            completes: false,
            experience: None,
            world_change: None,
        })
    }
}
#[derive(Deserialize)]
struct Document {
    schema: u8,
    runtime_enabled: bool,
    quest: String,
    rules: Vec<Rule>,
    tracks: Vec<Track>,
}
#[derive(Deserialize)]
struct Track {
    key: String,
    initial: i64,
    min: i64,
    max: i64,
}
const LIBRARY_DEATHS: &[u8] =
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-secret-library.json");
const DOCUMENTS: &[&[u8]] = &[
    LIBRARY_DEATHS,
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-a_piece_of_cake.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-ancient_tombs.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/qmech-m24-targuna-herald.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-heart_of_destruction.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-rascoohan_outfits_quest.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-the_order_of_the_stag.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-tower_defence_quest.json"
    ),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/quest-batch3-c-the_primal_ordeal.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/uneasy-alliance.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/royal-bounacean-advisor.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-feaster.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/secret-service.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/the-first-dragon.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/the-new-frontier-arena.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/thieves-guild.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/too-hot-finale.json"),
];
fn documents() -> Result<Vec<Document>, String> {
    let mut documents: Vec<Document> = DOCUMENTS
        .iter()
        .map(|bytes| {
            let doc: Document = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            if doc.schema != 1 || !doc.runtime_enabled {
                return Err("source quest death binding disabled".into());
            }
            Ok(doc)
        })
        .collect::<Result<_, String>>()?;
    // Crystal 9f5a72c and 201189f8, elemental_spheres/creaturescripts_overlord_kill.lua:2-5,24-26.
    // Every damaging player shares BossStorage (storages.lua:1084, numeric key 41652).
    let track = "oteryn:quest-progress/quest/u8_2/elemental_spheres/boss_storage";
    documents.push(Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.elemental_spheres_quest".into(),
        tracks: vec![Track {
            key: track.into(),
            initial: -1,
            min: -1,
            max: 1,
        }],
        rules: ["earth", "energy", "fire", "ice"]
            .into_iter()
            .map(|element| Rule {
                creature: format!("oteryn:creature.{element}_overlord"),
                creature_aliases: Vec::new(),
                transition: format!(
                    "oteryn:quest-transition/elemental-spheres/{element}-overlord-death"
                ),
                effects: vec![Effect {
                    track: track.into(),
                    default: -1,
                    from: Comparison {
                        kind: "lt".into(),
                        value: 1,
                        maximum: 0,
                    },
                    set: Some(1),
                    add: None,
                    raise_to: None,
                }],
                outfit_reward: None,
                room: None,
                reward_destination: None,
                encounter_source: None,
                base_outfit: None,
                achievement: None,
                requires_damage: false,
                top_damage_only: false,
                top_damage_party: false,
                protected_victory: None,
                define_transition: true,
                encounter_only: false,
                refine_computed: false,
                epoch_tracks: None,
                quest: String::new(),
            })
            .collect(),
    });
    Ok(documents)
}
pub const ARBAZILOTH_ENRAGED: &str = "oteryn:creature.enraged_arbaziloth";
const ARBAZILOTH_QUEST: &str = "oteryn:quest.no_rest_for_the_wicked_quest";
const HARD_KILLS: &str =
    "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked/hard_kills";
const DOOR: &str = "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked/forgemaster_door/questline";
pub const HARD_UNLOCK: &str = "oteryn:quest-transition/native/no_rest_for_the_wicked/hard_unlock";
pub const HARD_INCREMENT: &str =
    "oteryn:quest-transition/native/no_rest_for_the_wicked/hard_increment";
const HARD_FIRST_CLEAR: &str =
    "oteryn:quest-transition/native/no_rest_for_the_wicked/hard_first_clear";
const HARD_FIRST_CLEAR_WITH_DOOR_PROGRESS: &str =
    "oteryn:quest-transition/native/no_rest_for_the_wicked/hard_first_clear_with_door_progress";

const ARBAZILOTH_FIRST_CLEAR: &str =
    "oteryn:quest-transition/native/no_rest_for_the_wicked/first_clear";
const ARBAZILOTH_FIRST_CLEAR_WITH_DOOR_PROGRESS: &str =
    "oteryn:quest-transition/native/no_rest_for_the_wicked/first_clear_with_door_progress";

pub fn is_arbaziloth_first_clear(transition: &str) -> bool {
    matches!(
        transition,
        ARBAZILOTH_FIRST_CLEAR
            | ARBAZILOTH_FIRST_CLEAR_WITH_DOOR_PROGRESS
            | HARD_FIRST_CLEAR
            | HARD_FIRST_CLEAR_WITH_DOOR_PROGRESS
    )
}

// Crystal 201189f8 arbaziloth_death.lua:27-39. The first kill raises the
// door stage only when it is still below one, including for imported saves.
fn arbaziloth_first_clear_rules() -> [Rule; 3] {
    const TRACK: &str = "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked";
    let effect = |track, kind: &str, value, set| Effect {
        track: format!("{TRACK}/{track}"),
        default: 0,
        from: Comparison {
            kind: kind.into(),
            value,
            maximum: 0,
        },
        set: Some(set),
        add: None,
        raise_to: None,
    };
    let rule = |name, effects| Rule {
        creature: "oteryn:creature.arbaziloth".into(),
        creature_aliases: Vec::new(),
        transition: String::from(name),
        effects,
        outfit_reward: None,
        room: None,
        reward_destination: None,
        encounter_source: None,
        base_outfit: None,
        achievement: None,
        requires_damage: false,
        top_damage_only: false,
        top_damage_party: false,
        protected_victory: None,
        define_transition: true,
        encounter_only: false,
        refine_computed: false,
        epoch_tracks: None,
        quest: ARBAZILOTH_QUEST.into(),
    };
    [
        rule(
            ARBAZILOTH_FIRST_CLEAR,
            vec![
                effect("kill_arbaziloth/questline", "lt", 2, 2),
                effect("forgemaster_door/questline", "lt", 1, 1),
            ],
        ),
        rule(
            ARBAZILOTH_FIRST_CLEAR_WITH_DOOR_PROGRESS,
            vec![
                effect("kill_arbaziloth/questline", "lt", 2, 2),
                Effect {
                    set: None,
                    add: Some(0),
                    ..effect("forgemaster_door/questline", "ge", 1, 0)
                },
            ],
        ),
        rule(
            "oteryn:quest-transition/native/no_rest_for_the_wicked/start_questlog",
            vec![effect("questlog", "lt", 1, 1)],
        ),
    ]
}

fn arbaziloth_hard_rules() -> Vec<Rule> {
    let effect = |track: &str, kind: &str, value, set, add| Effect {
        track: track.into(),
        default: 0,
        from: Comparison {
            kind: kind.into(),
            value,
            maximum: 0,
        },
        set,
        add,
        raise_to: None,
    };
    let hard_rule = |suffix: &str, effects| Rule {
        creature: ARBAZILOTH_ENRAGED.into(),
        creature_aliases: Vec::new(),
        transition: format!("oteryn:quest-transition/native/no_rest_for_the_wicked/{suffix}"),
        effects,
        outfit_reward: None,
        room: None,
        reward_destination: None,
        encounter_source: None,
        base_outfit: None,
        achievement: None,
        requires_damage: false,
        top_damage_only: false,
        top_damage_party: false,
        protected_victory: None,
        define_transition: true,
        encounter_only: false,
        refine_computed: false,
        epoch_tracks: Some(vec![DOOR.into()]),
        quest: ARBAZILOTH_QUEST.into(),
    };
    // Crystal 201189f8 arbaziloth_death.lua:45-55. Try the tenth-win
    // transition before the increment so a ninth win cannot advance both.
    let mut rules = vec![
        hard_rule(
            "hard_unlock",
            vec![
                effect(HARD_KILLS, "eq", 9, Some(10), None),
                effect(DOOR, "lt", 2, Some(2), None),
            ],
        ),
        hard_rule(
            "hard_increment",
            vec![
                effect(HARD_KILLS, "lt", 9, None, Some(1)),
                effect(DOOR, "lt", 2, None, Some(0)),
            ],
        ),
    ];
    let first = arbaziloth_first_clear_rules();
    rules.extend(
        first
            .into_iter()
            .zip([
                HARD_FIRST_CLEAR,
                HARD_FIRST_CLEAR_WITH_DOOR_PROGRESS,
                "oteryn:quest-transition/native/no_rest_for_the_wicked/hard_start_questlog",
            ])
            .map(|(mut rule, key)| {
                rule.creature = ARBAZILOTH_ENRAGED.into();
                rule.transition = key.into();
                rule
            }),
    );
    // Apply first-clear changes after the hard count, using the durable stage
    // from the same death. Door progress never regresses.
    for rule in &mut rules[2..4] {
        rule.epoch_tracks = Some(vec![rule.effects[0].track.clone()]);
    }
    rules
}

pub fn arbaziloth_hard_transitions() -> impl Iterator<Item = &'static str> {
    rules()
        .into_iter()
        .flatten()
        .filter(|rule| rule.creature == ARBAZILOTH_ENRAGED)
        .map(|rule| rule.transition.as_str())
}

/// Choose the operation from the saved tracks while holding the Character lock.
pub fn arbaziloth_hard_counter(tracks: &BTreeMap<String, i64>) -> Option<&'static str> {
    [HARD_UNLOCK, HARD_INCREMENT]
        .into_iter()
        .find(|key| rule(key).is_some_and(|rule| rule.active(tracks)))
}

pub const ARBAZILOTH_HARD_COUNTER_TRACKS: [&str; 2] = [HARD_KILLS, DOOR];

pub fn is_arbaziloth_hard_counter(key: &str) -> bool {
    matches!(key, HARD_UNLOCK | HARD_INCREMENT)
}

pub fn rules() -> Result<&'static [Rule], &'static str> {
    static RULES: OnceLock<Result<Vec<Rule>, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let mut rules = Vec::from(arbaziloth_first_clear_rules());
            rules.extend(arbaziloth_hard_rules());
            for doc in documents()? {
                for mut rule in doc.rules {
                    // Already owned atomically by character_hazard/primal.rs; never issue it twice.
                    if rule.creature == "oteryn:creature.the_primal_menace" {
                        continue;
                    }
                    rule.quest.clone_from(&doc.quest);
                    if rule.epoch_tracks.as_ref().is_some_and(|guards| {
                        guards.is_empty()
                            || guards
                                .iter()
                                .any(|key| !rule.effects.iter().any(|e| &e.track == key))
                    }) {
                        return Err("invalid source death mission guards".into());
                    }
                    if rule.effects.is_empty()
                        || (rule.reward_destination.is_some() && rule.room.is_none())
                        || (rule.define_transition && rule.refine_computed)
                        || rule.encounter_source.as_ref().is_some_and(|source| {
                            rule.room.is_none() || !source.starts_with("oteryn:quest-callback/")
                        })
                        || ((rule.base_outfit.is_some()
                            || (rule.achievement.is_some()
                                && (!rule.encounter_only || rule.encounter_source.is_some())))
                            && (rule.encounter_source.is_none() || rule.room_reward().is_none()))
                        || (rule.top_damage_party && (rule.top_damage_only || rule.room.is_some()))
                        || rule.effects.iter().any(|e| e.from.comparison().is_err())
                        || rules.iter().any(|r: &Rule| r.transition == rule.transition)
                    {
                        return Err("invalid source death rule".into());
                    }
                    rules.push(rule);
                }
            }
            Ok(rules)
        })
        .as_deref()
        .map_err(String::as_str)
}
pub fn rule(key: &str) -> Option<&'static Rule> {
    rules().ok()?.iter().find(|rule| rule.transition == key)
}
pub fn tracks_creature(creature: &str) -> bool {
    rules().is_ok_and(|rules| {
        rules
            .iter()
            .any(|rule| !rule.encounter_only && rule.matches_creature(creature))
    })
}

#[cfg(test)]
#[test]
fn black_knight_loads_the_avin_damage_objective() -> Result<(), String> {
    let catalogue = super::loader::load_embedded_quest_state("cq16-test")
        .map_err(|error| format!("{error:?}"))?;
    let track = "oteryn:quest-progress/quest/u8_1/secret_service/avinmission04";
    let transition =
        "oteryn:quest-transition/quest/u8_1/secret_service/avinmission04/creature_event_1";
    assert!(catalogue.catalogue().transition(transition).is_some());
    let binding = rule(transition).ok_or("Black Knight native death binding")?;
    assert_eq!(binding.creature, "oteryn:creature.black_knight");
    assert!(!binding.top_damage_only);
    assert!(binding.recipient([0, 0, -7], true));
    assert!(!binding.recipient([0, 0, -7], false));
    for value in [0, 1, 2, 3] {
        assert_eq!(
            binding.active(&BTreeMap::from([(track.into(), value)])),
            value == 1
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn ratmiral_source_death_binds_the_existing_damage_credit_transition() -> Result<(), String> {
    let catalogue = super::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let rule = rules()?
        .iter()
        .find(|rule| rule.matches_creature("oteryn:creature.ratmiral_blackwhiskers"))
        .ok_or("Ratmiral source death rule")?;
    assert_eq!(
        catalogue.catalogue().transition(&rule.transition),
        Some(&rule.transition()?)
    );
    let mut previous = catalogue.catalogue().transitions.clone();
    previous.insert(
        rule.transition.clone(),
        Rule::computed_predecessor(rule.transition()?),
    );
    let hash = super::definition_hash(&rule.quest, &catalogue.catalogue().tracks, &previous);
    assert!(super::npc_rules::legacy_defaults(catalogue.catalogue(), &rule.quest, &hash).is_some());
    let reward = rule.outfit_reward.as_ref().ok_or("Rascoohan base reward")?;
    assert_eq!(reward.grant_key(0), "oteryn:outfit.rascoohan/quest-grant/0");
    assert_eq!(reward.addons, 0);
    assert_eq!(reward.sex, None);
    assert!(rule.recipient([0, 0, -7], true));
    assert!(!rule.recipient([0, 0, -7], false));
    assert!(rule.active(&BTreeMap::new()));
    assert!(rule.active(&BTreeMap::from([(rule.effects[0].track.clone(), 1)])));
    Ok(())
}

pub fn active(tracks: &BTreeMap<String, i64>) -> Vec<&'static str> {
    rules().map_or_else(
        |_| Vec::new(),
        |rules| {
            rules
                .iter()
                .filter(|r| {
                    !r.encounter_only
                        && r.reward_destination.is_none()
                        && r.creature != ARBAZILOTH_ENRAGED
                        && r.active(tracks)
                })
                .map(|r| r.transition.as_str())
                .collect()
        },
    )
}
/// Preserve the selected-route definition while adding the Library encounter and report tracks.
pub(super) fn retain_secret_library_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.the_secret_library_quest";
    let library: Document =
        serde_json::from_slice(LIBRARY_DEATHS).map_err(|error| error.to_string())?;
    let tracks: BTreeMap<_, _> = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| {
            track.quest == QUEST && !library.tracks.iter().any(|new| &new.key == *key)
        })
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let rewards = super::reward_callbacks::load()?;
    let new_reward_keys: Vec<_> = rewards
        .iter()
        .filter(|row| row.key.starts_with("oteryn:quest-reward/secret-library/"))
        .map(super::reward_callbacks::reward_rule_key)
        .collect::<Result<_, _>>()?;
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, value)| {
            value.quest == QUEST
                && value
                    .effects
                    .iter()
                    .all(|effect| tracks.contains_key(&effect.track))
                && !key.starts_with("oteryn:quest-reward/secret-library/")
                && !key.starts_with("oteryn:quest-transition/secret-library/")
                && !new_reward_keys.contains(key)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let hash = super::definition_hash(QUEST, &tracks, &transitions);
    let defaults = tracks
        .values()
        .map(|track| (track.key.clone(), track.initial))
        .collect();
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor { hash, defaults });
    Ok(())
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks;
    let mut transitions = catalogue.transitions;
    tracks.insert(
        HARD_KILLS.into(),
        QuestTrack {
            key: HARD_KILLS.into(),
            quest: ARBAZILOTH_QUEST.into(),
            initial: 0,
            min: 0,
            max: 10,
        },
    );
    for doc in documents()? {
        for track in doc.tracks {
            let candidate = QuestTrack {
                key: track.key.clone(),
                quest: doc.quest.clone(),
                initial: track.initial,
                min: track.min,
                max: track.max,
            };
            if let Some(current) = tracks.get(&track.key) {
                if current != &candidate {
                    return Err(format!("source death track conflict: {}", track.key));
                }
            } else {
                tracks.insert(track.key, candidate);
            }
        }
    }
    for rule in rules().map_err(str::to_owned)? {
        if rule.refine_computed {
            let candidate = rule.transition()?;
            if transitions.get(&rule.transition)
                != Some(&Rule::computed_predecessor(candidate.clone()))
            {
                return Err(format!(
                    "source death computed predecessor missing: {}",
                    rule.transition
                ));
            }
            transitions.insert(rule.transition.clone(), candidate);
        } else if rule.define_transition {
            let candidate = rule.transition()?;
            if let Some(existing) = transitions.insert(rule.transition.clone(), candidate.clone())
                && existing != candidate
            {
                return Err(format!(
                    "source death transition conflict: {}",
                    rule.transition
                ));
            }
        } else if transitions.get(&rule.transition) != Some(&rule.transition()?) {
            return Err(format!(
                "source death transition missing: {}",
                rule.transition
            ));
        }
    }
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

/// Keep the exact prior definition for saves pinned before source qualification.
pub(super) fn retain_computed_predecessors(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let mut previous = BTreeMap::new();
    for rule in rules()?.iter().filter(|rule| rule.refine_computed) {
        let Some(current) = catalogue.transition(&rule.transition) else {
            continue;
        };
        let transitions = previous.entry(&rule.quest).or_insert_with(|| {
            catalogue
                .transitions
                .iter()
                .filter(|(_, transition)| transition.quest == rule.quest)
                .map(|(key, transition)| (key.clone(), transition.clone()))
                .collect::<BTreeMap<_, _>>()
        });
        transitions.insert(
            rule.transition.clone(),
            Rule::computed_predecessor(current.clone()),
        );
    }
    for (quest, transitions) in previous {
        let hash = super::definition_hash(quest, &catalogue.tracks, &transitions);
        catalogue
            .predecessors
            .entry(quest.clone())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash,
                defaults: Default::default(),
            });
    }
    Ok(())
}

/// Closed donor callback owned atomically by the native death settlement.
pub fn overlord(creature: &str) -> Option<&'static Rule> {
    if !matches!(
        creature,
        "oteryn:creature.earth_overlord"
            | "oteryn:creature.energy_overlord"
            | "oteryn:creature.fire_overlord"
            | "oteryn:creature.ice_overlord"
    ) {
        return None;
    }
    rules().ok()?.iter().find(|rule| rule.creature == creature)
}

/// Exact predecessor of the additive Elemental Spheres death callback. Existing
/// tracks and transitions are unchanged; only the four callbacks and flag are new.
pub fn overlord_predecessor(
    catalogue: &QuestStateCatalogue,
) -> Result<QuestStateCatalogue, String> {
    let quest = "oteryn:quest.elemental_spheres_quest";
    let flag = "oteryn:quest-progress/quest/u8_2/elemental_spheres/boss_storage";
    QuestStateCatalogue::new(
        catalogue.content_revision.clone(),
        catalogue
            .tracks
            .values()
            .filter(|track| track.quest == quest && track.key != flag)
            .cloned()
            .collect(),
        catalogue
            .transitions
            .values()
            .filter(|transition| {
                transition.quest == quest
                    && !matches!(
                        transition.key.as_str(),
                        "oteryn:quest-transition/elemental-spheres/earth-overlord-death"
                            | "oteryn:quest-transition/elemental-spheres/energy-overlord-death"
                            | "oteryn:quest-transition/elemental-spheres/fire-overlord-death"
                            | "oteryn:quest-transition/elemental-spheres/ice-overlord-death"
                    )
            })
            .cloned()
            .collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

pub(super) fn retain_overlord_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let quest = "oteryn:quest.elemental_spheres_quest";
    let previous = overlord_predecessor(catalogue)?;
    let hash = previous
        .definition_hash(quest)
        .ok_or("Elemental Spheres predecessor missing")?;
    let defaults = previous
        .declared_tracks()
        .map(|track| (track.key.clone(), track.initial))
        .collect();
    let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
    if !predecessors
        .iter()
        .any(|predecessor| predecessor.hash == hash)
    {
        predecessors.push(super::NpcDefinitionPredecessor { hash, defaults });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renegade_orc_credit_depends_only_on_quest_door() {
        let door = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/quest_door";
        let questline = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/questline";
        let transition = "oteryn:quest-transition/uneasy-alliance/renegade-orc-death";
        let mut tracks = BTreeMap::from([(questline.into(), 2), (door.into(), 0)]);
        assert!(active(&tracks).contains(&transition));
        tracks.insert(door.into(), 1);
        assert!(!active(&tracks).contains(&transition));
    }

    #[test]
    fn arbaziloth_hard_win_selects_one_counter_operation() {
        let mut tracks = BTreeMap::from([(HARD_KILLS.into(), 8), (DOOR.into(), 1)]);
        assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_INCREMENT));
        tracks.insert(HARD_KILLS.into(), 9);
        assert_eq!(arbaziloth_hard_counter(&tracks), Some(HARD_UNLOCK));
        assert!(!active(&tracks).contains(&HARD_UNLOCK));
        tracks.insert(DOOR.into(), 2);
        assert_eq!(arbaziloth_hard_counter(&tracks), None);
        tracks.insert(HARD_KILLS.into(), 10);
        assert_eq!(arbaziloth_hard_counter(&tracks), None);
    }
}

#[test]
fn royal_bounacean_victories_require_room_proof_and_second_win_preservation() -> Result<(), String>
{
    let prefix = "oteryn:quest-transition/royal-bounacean-advisor/";
    let first = rule(&format!("{prefix}first-victory")).ok_or("base victory")?;
    let preserved = rule(&format!("{prefix}preserved-victory")).ok_or("preserved victory")?;
    assert!(first.admits_protected_survivors(Some(false)));
    assert!(!first.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(None));
    assert!(!preserved.admits_protected_survivors(Some(false)));
    assert!(preserved.admits_protected_survivors(Some(true)));
    assert!(!preserved.active(&BTreeMap::new()));
    let catalogue = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        catalogue
            .catalogue()
            .transition(&preserved.transition)
            .is_some()
    );
    super::log::loader::load_embedded_quest_log(&catalogue)?;
    Ok(())
}

/// A non-vetoing PrepareDeath callback. Room coordinates use the published
/// world's source frame and eligibility is frozen at lethal HP publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareDeathReward {
    pub creature: &'static str,
    pub event: &'static str,
    pub corpse_item: &'static str,
    pub source_path: &'static str,
    pub source_sha256: [u8; 32],
    pub room: [i32; 5],
    pub transition: &'static str,
    pub received_track: &'static str,
    pub outfit: &'static str,
    pub outfit_grant: &'static str,
    pub outfit_provenance: &'static str,
    pub achievement: &'static str,
    pub notification: &'static str,
}

impl PrepareDeathReward {
    pub fn valid_transition(&self, catalogue: &QuestStateCatalogue) -> bool {
        let Some(track) = catalogue.track(self.received_track) else {
            return false;
        };
        catalogue.transition(self.transition).is_some_and(|transition| {
            transition.quest == track.quest && !transition.completes
                && transition.experience.is_none() && transition.world_change.is_none()
                && matches!(&transition.effects[..], [effect]
                    if effect.track == track.key
                        && effect.from == QuestComparison::Eq(track.initial)
                        && matches!(effect.effect, QuestEffectKind::Set(value) if value != track.initial))
        })
    }

    pub fn includes(&self, [x, y, z]: [i32; 3]) -> bool {
        let [x1, y1, x2, y2, floor] = self.room;
        z == floor && (x1..=x2).contains(&x) && (y1..=y2).contains(&y)
    }
}

// Crystal 201189f8 and Canary 47dfd51f, paleWormDeath:1–26.
// The generated quest-state catalogue already owns the Received transition.
const PREPARE_DEATH_REWARDS: &[PrepareDeathReward] = &[PrepareDeathReward {
    creature: "oteryn:creature.the_pale_worm",
    event: "paleWormDeath",
    corpse_item: "oteryn:item.tibia.i32702",
    source_path: "data-global/scripts/quests/feaster_of_souls/creaturescripts_pale_worm_death.lua",
    source_sha256: [
        0x3e, 0x49, 0x46, 0xec, 0x86, 0x1f, 0x34, 0x76, 0xc8, 0x43, 0x97, 0x6b, 0x29, 0x6f, 0x51,
        0x06, 0x89, 0x23, 0x89, 0x14, 0x54, 0xa7, 0x5f, 0x63, 0x70, 0x8c, 0x6f, 0x9b, 0x53, 0xc5,
        0x50, 0xa1,
    ],
    room: [33794, 31493, 33816, 31515, 14],
    transition: "oteryn:quest-transition/quest/u12_30/poltergeist_outfits/received/creature_event_1",
    received_track: "oteryn:quest-progress/quest/u12_30/poltergeist_outfits/received",
    outfit: "oteryn:outfit.poltergeist",
    outfit_grant: "oteryn:item-grant.outfit.1270-1271.base",
    outfit_provenance: "crystal-item-cosmetics-201189f-v1",
    achievement: "oteryn:achievement/beyonder",
    notification: "You unlocked the Poltergeist Outfit.",
}];

pub fn prepare_death_reward(creature: &str) -> Option<&'static PrepareDeathReward> {
    PREPARE_DEATH_REWARDS
        .iter()
        .find(|rule| rule.creature == creature)
}

pub fn is_prepare_death_transition(transition: &str) -> bool {
    PREPARE_DEATH_REWARDS
        .iter()
        .any(|rule| rule.transition == transition)
}

#[cfg(test)]
#[test]
fn poltergeist_prepare_death_uses_inclusive_room_and_existing_received_transition()
-> Result<(), String> {
    let rule = prepare_death_reward("oteryn:creature.the_pale_worm").ok_or("Pale Worm")?;
    let [x1, y1, x2, y2, floor] = rule.room;
    assert!(rule.includes([x1, y1, floor]));
    assert!(rule.includes([x2, y2, floor]));
    assert!(!rule.includes([x1 - 1, y1, floor]));
    assert!(!rule.includes([x2, y2, floor + 1]));
    assert!(prepare_death_reward("oteryn:creature.the_unwelcome").is_none());
    let catalogue = super::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = catalogue.catalogue();
    assert!(rule.valid_transition(catalogue));
    let transition = catalogue
        .transition(rule.transition)
        .ok_or("Received transition")?;
    let track = catalogue
        .track(rule.received_track)
        .ok_or("Received track")?;
    assert!(!transition.completes);
    assert_eq!(transition.effects.len(), 1);
    assert_eq!(transition.effects[0].track, track.key);
    assert_eq!(
        transition.effects[0].from,
        QuestComparison::Eq(track.initial)
    );
    assert_eq!(transition.effects[0].effect, QuestEffectKind::Set(1));
    Ok(())
}

#[cfg(test)]
#[test]
fn q115_feaster_admits_generated_room_rules_and_poltergeist_base() -> Result<(), String> {
    use super::world_callbacks::EncounterPhase;

    let loaded = super::loader::load_embedded_quest_state("q115-feaster")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = super::world_callbacks::load_for(loaded.catalogue())?;
    let room_rules: Vec<_> = rules()?
        .iter()
        .filter(|rule| rule.quest == "oteryn:quest.feaster_of_souls_quest")
        .collect();
    assert_eq!(room_rules.len(), 8);
    for rule in room_rules {
        let source = rule.encounter_source.as_deref().ok_or("room source")?;
        let callback = callbacks
            .iter()
            .find(|row| row.key == source)
            .ok_or(source)?;
        let encounter = callback.effects.encounter.as_ref().ok_or(source)?;
        assert!(matches!(
            encounter.phase,
            Some(EncounterPhase::RoomDeaths { .. })
        ));
        assert_eq!(encounter.monsters[0].creature, rule.creature);
        assert!(loaded.catalogue().transition(&rule.transition).is_some());
        if let Some(base) = &rule.base_outfit {
            assert_eq!(base, "oteryn:item-grant.outfit.1270-1271.base");
            assert!(rule.recipient([33805, 31504, -14], false));
            assert!(!rule.recipient([33805, 31504, -13], true));
            assert!(!rule.recipient([33817, 31504, -14], true));
        }
        if let Some(delay) = encounter.delayed_link_ms() {
            assert_eq!(delay, 20_000);
            assert_eq!(
                encounter.monsters[1].creature,
                "oteryn:creature.brother_worm"
            );
        }
    }
    Ok(())
}
