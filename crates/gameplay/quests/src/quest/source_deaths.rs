//! Closed native quest death bindings with qualified source witnesses.
//! HeartBossDeath: creaturescripts_heart_boss_death.lua:26-138 (room players);
//! Court Warlock: court_warlock_fight.lua:323-329 (room players);
//! MagmaBubbleDeath: creaturescripts_magma_bubble_death.lua:12-23 (damage map);
//! GoblinLeaderDeath: creaturescripts_goblin_leader_kill.lua:3-8 (damaging players).
//! Herald: Crystal 9f5a72c creaturescripts_herald_of_fire.lua:43-45, present top-damage player and shared-XP party.
use super::reward_callbacks::OutfitReward;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::{Deserialize, de::IgnoredAny};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
    /// A qualified room death credits only a room player who dealt damage.
    #[serde(default)]
    pub requires_damage: bool,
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
    refine_computed: bool,
    #[serde(default)]
    completes: bool,
    #[serde(default)]
    pub encounter_only: bool,
    /// Only mission-start guards are revision predecessors for cumulative counters.
    /// Counter increments from earlier queued deaths must not invalidate later ones.
    pub epoch_tracks: Option<Vec<String>>,
    // Provenance is carried by the content document and has no runtime effect.
    #[serde(default, rename = "sources")]
    _sources: IgnoredAny,
    #[serde(default, rename = "chosen_stage")]
    _chosen_stage: IgnoredAny,
    #[serde(skip)]
    pub quest: String,
}
impl Rule {
    /// False requires an admitted protected encounter victory, either outcome.
    /// True requires all of the exact protected actors to survive that victory.
    pub fn admits_protected_survivors(&self, observed: Option<bool>) -> bool {
        self.protected_victory
            .is_none_or(|preserved| observed.is_some_and(|survived| !preserved || survived))
    }

    /// True when this rule replaces a SOURCE-computed transition with an exact one.
    pub fn refines_computed(&self) -> bool {
        self.refine_computed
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
            completes: self.completes,
            experience: None,
            world_change: None,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    runtime_enabled: bool,
    quest: String,
    rules: Vec<Rule>,
    tracks: Vec<Track>,
    #[serde(default, rename = "inputs")]
    _inputs: IgnoredAny,
    #[serde(default, rename = "scope")]
    _scope: IgnoredAny,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    key: String,
    initial: i64,
    min: i64,
    max: i64,
}
const DREFIA_SERVANT_TRACK: &str =
    "oteryn:quest-progress/quest/u10_10/the_gravedigger_of_drefia/mission57";
const DREFIA_SERVANT_TRANSITION: &str =
    "oteryn:quest-transition/quest/u10_10/the_gravedigger_of_drefia/mission57/creature_event_1";
const ROOKIE_GUARD_QUEST: &str = "oteryn:quest.the_rookie_guard_quest";
const ROOKIE_GUARD_MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission03";
const ROOKIE_GUARD_RAT_COUNT: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/rat_kills";
const ROOKIE_GUARD_RAT_DEATH: &str =
    "oteryn:quest-transition/rookie-guard/rational-request-rat-death";

const LIBRARY_DEATHS: &[u8] =
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-secret-library.json");
const DOCUMENTS: &[&[u8]] = &[
    include_bytes!("../../../../../content/quests/native-death-bindings/between-the-lines.json"),
    LIBRARY_DEATHS,
    include_bytes!("../../../../../content/quests/native-death-bindings/cradle-of-monsters.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/dream-courts.json"),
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
    include_bytes!("../../../../../content/quests/native-death-bindings/q115-feaster.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/uneasy-alliance.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/royal-bounacean-advisor.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/secret-service.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/the-first-dragon.json"),
    include_bytes!(
        "../../../../../content/quests/native-death-bindings/the-new-frontier-arena.json"
    ),
    include_bytes!("../../../../../content/quests/native-death-bindings/thieves-guild.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/too-hot-finale.json"),
    include_bytes!("../../../../../content/quests/native-death-bindings/threatened-dreams.json"),
];
// The file-backed shared documents are followed by seven built-in shared documents.
const SHARED_DOCUMENT_COUNT: usize = DOCUMENTS.len() + 7;

fn parse_document(bytes: &[u8]) -> Result<Document, String> {
    let doc: Document = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if doc.schema != 1 || !doc.runtime_enabled {
        return Err("source quest death binding disabled".into());
    }
    Ok(doc)
}

fn load_documents(entries: &[(&str, &str)]) -> Result<Vec<Document>, String> {
    let mut documents = DOCUMENTS
        .iter()
        .map(|bytes| parse_document(bytes))
        .collect::<Result<Vec<_>, _>>()?;
    documents.push(dark_trails_deaths());
    // Crystal 9f5a72c and 201189f8, elemental_spheres/creaturescripts_overlord_kill.lua:2-5,24-26.
    // Every damaging player shares BossStorage (storages.lua:1084, numeric key 41652).
    let track = "oteryn:quest-progress/quest/u8_2/elemental_spheres/boss_storage";
    documents.push(Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.elemental_spheres_quest".into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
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
                refine_computed: false,
                completes: false,
                encounter_only: false,
                epoch_tracks: None,
                _sources: IgnoredAny,
                _chosen_stage: IgnoredAny,
                quest: String::new(),
            })
            .collect(),
    });
    documents.push(feaster_of_souls_deaths());
    documents.push(kilmaresh_demon_deaths());
    documents.push(liquid_black_deaths());
    // Reuse the published Mission57 transition for each damaging player.
    documents.push(Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.the_gravedigger_of_drefia_quest".into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules: vec![Rule {
            creature: "oteryn:creature.necromancer_servant".into(),
            creature_aliases: Vec::new(),
            transition: DREFIA_SERVANT_TRANSITION.into(),
            effects: vec![Effect {
                track: DREFIA_SERVANT_TRACK.into(),
                default: 0,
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
            define_transition: false,
            refine_computed: false,
            completes: false,
            encounter_only: false,
            epoch_tracks: None,
            _sources: IgnoredAny,
            _chosen_stage: IgnoredAny,
            quest: String::new(),
        }],
        tracks: Vec::new(),
    });
    documents.push(Document {
        schema: 1,
        runtime_enabled: true,
        quest: ROOKIE_GUARD_QUEST.into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules: vec![Rule {
            creature: "oteryn:creature.rat".into(),
            creature_aliases: Vec::new(),
            transition: ROOKIE_GUARD_RAT_DEATH.into(),
            effects: vec![
                Effect {
                    track: ROOKIE_GUARD_MISSION.into(),
                    default: -1,
                    from: Comparison {
                        kind: "eq".into(),
                        value: 1,
                        maximum: 0,
                    },
                    set: Some(1),
                    add: None,
                    raise_to: None,
                },
                Effect {
                    track: ROOKIE_GUARD_RAT_COUNT.into(),
                    default: 0,
                    from: Comparison {
                        kind: "lt".into(),
                        value: 5,
                        maximum: 0,
                    },
                    set: None,
                    add: Some(1),
                    raise_to: None,
                },
            ],
            outfit_reward: None,
            room: None,
            reward_destination: None,
            encounter_source: None,
            base_outfit: None,
            achievement: None,
            requires_damage: false,
            top_damage_only: false,
            top_damage_party: true,
            protected_victory: None,
            define_transition: true,
            refine_computed: false,
            completes: false,
            encounter_only: false,
            epoch_tracks: Some(vec![ROOKIE_GUARD_MISSION.into()]),
            _sources: IgnoredAny,
            _chosen_stage: IgnoredAny,
            quest: String::new(),
        }],
        tracks: Vec::new(),
    });
    documents.reserve(entries.len());
    for &(name, json) in entries {
        documents
            .push(parse_document(json.as_bytes()).map_err(|error| format!("{name}: {error}"))?);
    }
    Ok(documents)
}

fn dark_trails_deaths() -> Document {
    use super::dark_trails;

    Document {
        schema: 1,
        runtime_enabled: true,
        quest: dark_trails::QUEST.into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules: [
            (
                "death_priest_shargon",
                "death-priest-shargon-death",
                "mission18",
                true,
            ),
            ("the_ravager", "the-ravager-death", "mission11", false),
        ]
        .into_iter()
        .map(|(creature, event, mission, party)| Rule {
            creature: format!("oteryn:creature.{creature}"),
            creature_aliases: Vec::new(),
            transition: dark_trails::transition_key(event),
            effects: vec![Effect {
                track: format!("{}{mission}", dark_trails::TRACK_PREFIX),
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
            top_damage_party: party,
            protected_victory: None,
            define_transition: true,
            refine_computed: false,
            completes: false,
            encounter_only: false,
            epoch_tracks: None,
            _sources: IgnoredAny,
            _chosen_stage: IgnoredAny,
            quest: String::new(),
        })
        .collect(),
        tracks: Vec::new(),
    }
}

fn feaster_of_souls_deaths() -> Document {
    let (tracks, rules) = [
        ("the_dread_maiden", "dread_maiden_killed"),
        ("the_fear_feaster", "fear_feaster_killed"),
        ("the_pale_worm", "pale_worm_killed"),
        ("the_unwelcome", "unwelcome_killed"),
    ]
    .into_iter()
    .map(|(creature, flag)| {
        let track =
            format!("oteryn:quest-progress/crystalserver/quest/u12_30/feaster_of_souls/{flag}");
        (
            Track {
                key: track.clone(),
                initial: -1,
                min: -1,
                max: 1,
            },
            Rule {
                creature: format!("oteryn:creature.{creature}"),
                creature_aliases: Vec::new(),
                transition: format!("oteryn:quest-transition/feaster-of-souls/{creature}-death"),
                effects: vec![Effect {
                    track,
                    default: -1,
                    from: Comparison {
                        kind: "any".into(),
                        value: 0,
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
                refine_computed: false,
                completes: false,
                encounter_only: false,
                epoch_tracks: None,
                _sources: IgnoredAny,
                _chosen_stage: IgnoredAny,
                quest: String::new(),
            },
        )
    })
    .unzip();
    Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.feaster_of_souls_quest".into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules,
        tracks,
    }
}

fn kilmaresh_demon_deaths() -> Document {
    Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.kilmaresh_quest".into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules: ["bragrumol", "mozradek", "xogixath"]
            .into_iter()
            .map(|boss| Rule {
                creature: format!("oteryn:creature.{boss}"),
                creature_aliases: Vec::new(),
                transition: format!(
                    "oteryn:quest-transition/crystalserver/kilmaresh/twelve/{boss}/creature_event_1"
                ),
                effects: vec![Effect {
                    track: format!("oteryn:quest-progress/crystalserver/kilmaresh/twelve/{boss}"),
                    default: 0,
                    from: Comparison {
                        kind: "eq".into(),
                        value: 1,
                        maximum: 0,
                    },
                    set: Some(2),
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
                define_transition: false,
                refine_computed: false,
                completes: false,
                encounter_only: false,
                epoch_tracks: None,
                _sources: IgnoredAny,
                _chosen_stage: IgnoredAny,
                quest: String::new(),
            })
            .collect(),
        tracks: Vec::new(),
    }
}

fn liquid_black_deaths() -> Document {
    const STATUS: &str = "oteryn:quest-progress/deepling_bosses/deepling_status";
    let any = || Comparison {
        kind: "any".into(),
        value: 0,
        maximum: 0,
    };
    let (tracks, rules) = [("jaul", 2), ("obujos", 4), ("tanjis", 3)]
        .into_iter()
        .map(|(boss, status)| {
            let flag = format!("oteryn:quest-progress/deepling_bosses/{boss}");
            (
                Track {
                    key: flag.clone(),
                    initial: -1,
                    min: -1,
                    max: 1,
                },
                Rule {
                    creature: format!("oteryn:creature.{boss}"),
                    creature_aliases: Vec::new(),
                    transition: format!("oteryn:quest-transition/liquid-black/{boss}-death"),
                    effects: vec![
                        Effect {
                            track: STATUS.into(),
                            default: 0,
                            from: any(),
                            set: None,
                            add: None,
                            raise_to: Some(status),
                        },
                        Effect {
                            track: flag.clone(),
                            default: -1,
                            from: any(),
                            set: Some(1),
                            add: None,
                            raise_to: None,
                        },
                    ],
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
                    refine_computed: false,
                    completes: false,
                    encounter_only: false,
                    // Another boss can raise the shared stage while this death is queued.
                    epoch_tracks: Some(vec![flag]),
                    _sources: IgnoredAny,
                    _chosen_stage: IgnoredAny,
                    quest: String::new(),
                },
            )
        })
        .unzip();
    Document {
        schema: 1,
        runtime_enabled: true,
        quest: "oteryn:quest.liquid_black_quest".into(),
        _inputs: IgnoredAny,
        _scope: IgnoredAny,
        rules,
        tracks,
    }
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
        refine_computed: false,
        completes: false,
        encounter_only: false,
        epoch_tracks: None,
        _sources: IgnoredAny,
        _chosen_stage: IgnoredAny,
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
        refine_computed: false,
        completes: false,
        encounter_only: false,
        epoch_tracks: Some(vec![DOOR.into()]),
        _sources: IgnoredAny,
        _chosen_stage: IgnoredAny,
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

struct Registry {
    documents: Vec<Document>,
    rules: Vec<Rule>,
}

fn load_registry(entries: &[(&str, &str)]) -> Result<Registry, String> {
    let documents = load_documents(entries)?;
    let mut rules = Vec::from(arbaziloth_first_clear_rules());
    rules.extend(arbaziloth_hard_rules());
    let mut transitions: BTreeSet<_> = rules.iter().map(|rule| rule.transition.clone()).collect();
    let mut quests = BTreeSet::from([ARBAZILOTH_QUEST]);
    let mut tracks = BTreeSet::from([HARD_KILLS]);
    for (index, doc) in documents.iter().enumerate() {
        let name = index
            .checked_sub(SHARED_DOCUMENT_COUNT)
            .and_then(|index| entries.get(index));
        let entry = name.is_some();
        let named = |error: String| match name {
            Some((name, _)) => format!("{name}: {error}"),
            None => error,
        };
        let new_quest = quests.insert(&doc.quest);
        if entry
            && (!new_quest
                || !doc.quest.starts_with("oteryn:quest.")
                || !super::valid_quest_key(&doc.quest)
                || doc.rules.is_empty())
        {
            return Err(named(format!(
                "invalid or duplicate source death quest: {}",
                doc.quest
            )));
        }
        for track in &doc.tracks {
            if !tracks.insert(&track.key) && entry {
                return Err(named(format!(
                    "duplicate source death track: {}",
                    track.key
                )));
            }
        }
        for source in &doc.rules {
            if entry && source.matches_creature("oteryn:creature.the_primal_menace") {
                return Err(named(format!(
                    "reserved source death rule: {}",
                    source.transition
                )));
            }
            let new_transition = transitions.insert(source.transition.clone());
            // Already owned atomically by character_hazard/primal.rs.
            if source.creature == "oteryn:creature.the_primal_menace" {
                continue;
            }
            let mut rule = source.clone();
            rule.quest.clone_from(&doc.quest);
            validate_rule(&rule).map_err(named)?;
            if !new_transition {
                return Err(named(format!(
                    "duplicate source death transition: {}",
                    rule.transition
                )));
            }
            rules.push(rule);
        }
    }
    Ok(Registry { documents, rules })
}

fn validate_rule(rule: &Rule) -> Result<(), String> {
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
        || rule.encounter_source.as_ref().is_some_and(|source| {
            rule.room.is_none() || !source.starts_with("oteryn:quest-callback/")
        })
        || rule.base_outfit.as_ref().is_some_and(|key| {
            rule.encounter_source.is_none()
                || !key.strip_suffix("/quest-grant/0").is_some_and(|outfit| {
                    outfit.starts_with("oteryn:outfit.") && super::valid_quest_key(outfit)
                })
        })
        || rule.achievement.as_ref().is_some_and(|key| {
            // An exact encounter callback (Feaster), or the arena death of an encounter
            // sequence: Crystal 201189f8 the_new_frontier/creaturescripts_tirecz_kill.lua
            // grants Champion of Chazorai to the arena spectators from Tirecz's own
            // onDeath. Such a rule is encounter-only, defines its transition and names the
            // arena room; world_callbacks binds it to the sequence's last wave creature.
            (rule.encounter_source.is_none()
                && !(rule.encounter_only
                    && rule.define_transition
                    && rule.room.is_some()
                    && rule.reward_destination.is_none()
                    && rule.base_outfit.is_none()
                    && !rule.requires_damage
                    && !rule.top_damage_only
                    && !rule.top_damage_party))
                || !key.starts_with("oteryn:achievement/")
                || !super::valid_quest_key(key)
        })
        || (rule.define_transition && rule.refine_computed)
        || (rule.top_damage_party && (rule.top_damage_only || rule.room.is_some()))
    {
        return Err(format!("invalid source death rule: {}", rule.transition));
    }
    rule.transition()?;
    Ok(())
}

fn registry() -> Result<&'static Registry, &'static str> {
    static REGISTRY: OnceLock<Result<Registry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| load_registry(crate::r4_entries::R4_NATIVE_DEATH_BINDINGS))
        .as_ref()
        .map_err(String::as_str)
}

pub fn rules() -> Result<&'static [Rule], &'static str> {
    Ok(&registry()?.rules)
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
    extend_catalogue(catalogue, registry().map_err(str::to_owned)?)
}

fn extend_catalogue(
    catalogue: QuestStateCatalogue,
    registry: &Registry,
) -> Result<QuestStateCatalogue, String> {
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
    for (index, doc) in registry.documents.iter().enumerate() {
        for track in &doc.tracks {
            let candidate = QuestTrack {
                key: track.key.clone(),
                quest: doc.quest.clone(),
                initial: track.initial,
                min: track.min,
                max: track.max,
            };
            if let Some(current) = tracks.get(&track.key) {
                if index >= SHARED_DOCUMENT_COUNT || current != &candidate {
                    return Err(format!("source death track conflict: {}", track.key));
                }
            } else {
                tracks.insert(track.key.clone(), candidate);
            }
        }
    }
    let entry_rule_count = registry.documents[SHARED_DOCUMENT_COUNT..]
        .iter()
        .map(|doc| doc.rules.len())
        .sum::<usize>();
    let shared_rule_count = registry.rules.len() - entry_rule_count;
    for (index, rule) in registry.rules.iter().enumerate() {
        if rule.refine_computed {
            let candidate = rule.transition()?;
            // A refined transition is idempotent for a catalogue extended earlier.
            let existing = transitions.get(&rule.transition);
            if existing != Some(&candidate)
                && existing != Some(&Rule::computed_predecessor(candidate.clone()))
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
                && (index >= shared_rule_count || existing != candidate)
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
mod r4a4_source_deaths;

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
    fn dark_trails_kill_credit_advances_stage() -> Result<(), String> {
        use crate::quest::dark_trails;
        let book = crate::quest::loader::load_embedded_quest_state("dark-trails-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        for (creature, event, mission, party) in [
            (
                "death_priest_shargon",
                "death-priest-shargon-death",
                "mission18",
                true,
            ),
            ("the_ravager", "the-ravager-death", "mission11", false),
        ] {
            let key = dark_trails::transition_key(event);
            let track = format!("{}{mission}", dark_trails::TRACK_PREFIX);
            let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
            assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
            assert!(rule.recipient_with_party([0, 0, 0], !party, party));
            assert!(!rule.recipient_with_party([0, 0, 0], party, !party));

            let mut tracks = BTreeMap::new();
            assert!(active(&tracks).contains(&key.as_str()));
            let changes = catalogue
                .evaluate(
                    catalogue.transition(&key).ok_or("missing transition")?,
                    &tracks,
                    0,
                )
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].track, track);
            assert_eq!(changes[0].before, -1);
            assert_eq!(changes[0].after, 1);
            tracks.insert(track, changes[0].after);
            assert!(!active(&tracks).contains(&key.as_str()));
        }
        let prior = crate::quest::published_quest_pins::hash(
            b"d5afbe8d80c2deea5f4b932f58c99c7fa9182eb792aa497fb136a36bdab21966",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(catalogue, dark_trails::QUEST, &prior)
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn feaster_of_souls_kill_credit_advances_stage() -> Result<(), String> {
        let book = crate::quest::loader::load_embedded_quest_state("feaster-of-souls-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        let quest = "oteryn:quest.feaster_of_souls_quest";
        let mut tracks = BTreeMap::new();
        for (creature, flag) in [
            ("the_dread_maiden", "dread_maiden_killed"),
            ("the_fear_feaster", "fear_feaster_killed"),
            ("the_pale_worm", "pale_worm_killed"),
            ("the_unwelcome", "unwelcome_killed"),
        ] {
            let key = format!("oteryn:quest-transition/feaster-of-souls/{creature}-death");
            let track =
                format!("oteryn:quest-progress/crystalserver/quest/u12_30/feaster_of_souls/{flag}");
            let rule = rule(&key).ok_or_else(|| format!("missing {creature} death binding"))?;
            assert!(rule.matches_creature(&format!("oteryn:creature.{creature}")));
            assert!(rule.recipient([0, 0, 0], true));
            assert!(!rule.recipient([0, 0, 0], false));
            assert!(active(&tracks).contains(&key.as_str()));
            let changes = catalogue
                .evaluate(
                    catalogue.transition(&key).ok_or("missing transition")?,
                    &tracks,
                    0,
                )
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].track, track);
            assert_eq!(changes[0].before, -1);
            assert_eq!(changes[0].after, 1);
            tracks.insert(track, changes[0].after);
        }
        let prior = crate::quest::published_quest_pins::hash(
            b"8acd6fe89881104501808fa833169fcd09e67d205bb507260ace598c0760fdb5",
        );
        assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
        Ok(())
    }

    #[test]
    fn kilmaresh_kill_credit_advances_stage() -> Result<(), String> {
        let book = crate::quest::loader::load_embedded_quest_state("kilmaresh-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        for boss in ["bragrumol", "mozradek", "xogixath"] {
            let key = format!(
                "oteryn:quest-transition/crystalserver/kilmaresh/twelve/{boss}/creature_event_1"
            );
            let track = format!("oteryn:quest-progress/crystalserver/kilmaresh/twelve/{boss}");
            let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
            assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
            assert!(rule.recipient([0, 0, 0], true));
            assert!(!rule.recipient([0, 0, 0], false));
            assert!(!active(&BTreeMap::new()).contains(&key.as_str()));

            let mut tracks = BTreeMap::from([(track.clone(), 1)]);
            assert!(active(&tracks).contains(&key.as_str()));
            let changes = catalogue
                .evaluate(
                    catalogue.transition(&key).ok_or("missing transition")?,
                    &tracks,
                    0,
                )
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].track, track);
            assert_eq!(changes[0].after, 2);
            tracks.insert(track, changes[0].after);
            assert!(!active(&tracks).contains(&key.as_str()));
        }
        Ok(())
    }

    #[test]
    fn liquid_black_kill_credit_advances_stage() -> Result<(), String> {
        let book = crate::quest::loader::load_embedded_quest_state("liquid-black-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        let quest = "oteryn:quest.liquid_black_quest";
        let progress = "oteryn:quest-progress/deepling_bosses/deepling_status";
        let mut tracks = BTreeMap::new();
        for (boss, status) in [("jaul", 2), ("tanjis", 3), ("obujos", 4), ("jaul", 4)] {
            let key = format!("oteryn:quest-transition/liquid-black/{boss}-death");
            let flag = format!("oteryn:quest-progress/deepling_bosses/{boss}");
            let rule = rule(&key).ok_or_else(|| format!("missing {boss} death binding"))?;
            assert!(rule.matches_creature(&format!("oteryn:creature.{boss}")));
            assert!(rule.recipient([0, 0, 0], true));
            assert!(!rule.recipient([0, 0, 0], false));
            assert!(active(&tracks).contains(&key.as_str()));
            let transition = catalogue.transition(&key).ok_or("missing transition")?;
            for change in catalogue
                .evaluate(transition, &tracks, 0)
                .map_err(|error| format!("{error:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            assert_eq!(tracks[progress], status);
            assert_eq!(tracks[&flag], 1);
        }
        let prior = crate::quest::published_quest_pins::hash(
            b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156",
        );
        assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &prior).is_some());
        Ok(())
    }

    #[test]
    fn the_gravedigger_of_drefia_kill_credit_advances_stage() -> Result<(), String> {
        let book = crate::quest::loader::load_embedded_quest_state("drefia-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        let track = DREFIA_SERVANT_TRACK;
        let key = DREFIA_SERVANT_TRANSITION;
        let rule = rule(key).ok_or("missing Necromancer Servant death binding")?;
        assert!(rule.matches_creature("oteryn:creature.necromancer_servant"));
        assert!(rule.recipient([0, 0, 0], true));
        assert!(!rule.recipient([0, 0, 0], false));

        let mut tracks = BTreeMap::new();
        assert!(active(&tracks).contains(&key));
        let changes = catalogue
            .evaluate(
                catalogue.transition(key).ok_or("missing transition")?,
                &tracks,
                0,
            )
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].track, track);
        assert_eq!(changes[0].after, 1);
        tracks.insert(track.into(), changes[0].after);
        assert!(!active(&tracks).contains(&key));
        Ok(())
    }

    #[test]
    fn the_rookie_guard_kill_credit_advances_stage() -> Result<(), String> {
        let book = crate::quest::loader::load_embedded_quest_state("rookie-guard-death-credit")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = book.catalogue();
        let stage = ROOKIE_GUARD_MISSION;
        let count = ROOKIE_GUARD_RAT_COUNT;
        let key = ROOKIE_GUARD_RAT_DEATH;
        let rule = rule(key).ok_or("missing Rat death binding")?;
        assert!(rule.matches_creature("oteryn:creature.rat"));
        assert!(rule.recipient_with_party([0, 0, 0], false, true));
        assert!(!rule.recipient_with_party([0, 0, 0], true, false));
        assert!(!active(&BTreeMap::new()).contains(&key));

        let transition = catalogue.transition(key).ok_or("missing transition")?;
        let mut tracks = BTreeMap::from([(stage.into(), 1), (count.into(), 0)]);
        for killed in 1..=5 {
            assert!(active(&tracks).contains(&key));
            for change in catalogue
                .evaluate(transition, &tracks, 0)
                .map_err(|error| format!("{error:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            assert_eq!(tracks[stage], 1);
            assert_eq!(tracks[count], killed);
        }
        assert!(!active(&tracks).contains(&key));
        assert!(catalogue.evaluate(transition, &tracks, 0).is_err());
        let prior = crate::quest::published_quest_pins::hash(
            b"3228871815cf661480e977d2f8b776f5983d2a16bc116d3965f1a5d2917dc033",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(catalogue, ROOKIE_GUARD_QUEST, &prior)
                .is_some()
        );
        Ok(())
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

#[cfg(test)]
#[test]
fn q115_feaster_admits_generated_room_rules_and_poltergeist_base() -> Result<(), String> {
    use super::world_callbacks::EncounterPhase;

    let loaded = super::loader::load_embedded_quest_state("q115-feaster")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = super::world_callbacks::load_for(loaded.catalogue())?;
    let room_rules: Vec<_> = rules()?
        .iter()
        .filter(|rule| {
            rule.quest == "oteryn:quest.feaster_of_souls_quest"
                && rule
                    .transition
                    .starts_with("oteryn:quest-transition/native/feaster/")
        })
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
            assert_eq!(base, "oteryn:outfit.poltergeist/quest-grant/0");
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

#[cfg(test)]
#[test]
fn achievement_without_encounter_source_is_only_an_arena_sequence_death() -> Result<(), String> {
    let arena = serde_json::json!({
        "creature": "oteryn:creature.tirecz",
        "transition": "oteryn:quest-transition/new-frontier/mortal-combat-won",
        "define_transition": true,
        "encounter_only": true,
        "room": [33053, 31024, 33073, 31044, -3],
        "achievement": "oteryn:achievement/champion_of_chazorai",
        "effects": [{
            "track": "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline",
            "default": 0,
            "from": {"kind": "between", "value": 15, "maximum": 25},
            "set": 26
        }]
    });
    let parse = |value: serde_json::Value| -> Result<Rule, String> {
        let mut rule: Rule = serde_json::from_value(value).map_err(|error| error.to_string())?;
        rule.quest = "oteryn:quest.the_new_frontier_quest".into();
        Ok(rule)
    };
    validate_rule(&parse(arena.clone())?)?;
    for (field, value) in [
        ("encounter_only", serde_json::json!(false)),
        ("define_transition", serde_json::json!(false)),
        ("room", serde_json::Value::Null),
        ("requires_damage", serde_json::json!(true)),
        ("top_damage_only", serde_json::json!(true)),
        (
            "base_outfit",
            serde_json::json!("oteryn:outfit.x/quest-grant/0"),
        ),
    ] {
        let mut widened = arena.clone();
        widened[field] = value;
        let rule = parse(widened)?;
        assert!(validate_rule(&rule).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn herald_credits_shared_party_and_excludes_unrelated_damage() -> Result<(), &'static str> {
    let mut count = 0;
    for rule in rules()?
        .iter()
        .filter(|r| r.creature == "oteryn:creature.herald_of_fire")
    {
        count += 1;
        assert!(rule.recipient_with_party([32496, 32656, 15], false, true));
        assert!(!rule.recipient_with_party([32496, 32656, 15], true, false));
    }
    assert_eq!(count, 3);
    Ok(())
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

/// True when `transition` is an existing, non-completing PrepareDeath reward
/// transition that only moves `received_track` off its initial value.
pub fn valid_prepare_death_transition(
    catalogue: &QuestStateCatalogue,
    transition: &str,
    received_track: &str,
) -> bool {
    let Some(track) = catalogue.track(received_track) else {
        return false;
    };
    catalogue.transition(transition).is_some_and(|transition| {
        transition.quest == track.quest && !transition.completes
            && transition.experience.is_none() && transition.world_change.is_none()
            && matches!(&transition.effects[..], [effect]
                if effect.track == track.key
                    && effect.from == QuestComparison::Eq(track.initial)
                    && matches!(effect.effect, QuestEffectKind::Set(value) if value != track.initial))
    })
}

#[cfg(test)]
#[test]
fn poltergeist_prepare_death_received_transition_is_valid() -> Result<(), String> {
    // The rule table lives in oteryn-gameplay-content (prepare_death_reward.rs);
    // its durability test checks every row against the embedded catalogue.
    let catalogue = super::loader::load_embedded_quest_state("q115-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = catalogue.catalogue();
    let transition =
        "oteryn:quest-transition/quest/u12_30/poltergeist_outfits/received/creature_event_1";
    let received = "oteryn:quest-progress/quest/u12_30/poltergeist_outfits/received";
    assert!(valid_prepare_death_transition(
        catalogue, transition, received
    ));
    assert!(!valid_prepare_death_transition(
        catalogue,
        transition,
        "oteryn:missing"
    ));
    let transition = catalogue
        .transition(transition)
        .ok_or("Received transition")?;
    let track = catalogue.track(received).ok_or("Received track")?;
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
