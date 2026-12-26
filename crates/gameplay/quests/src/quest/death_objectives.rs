//! Bounded, once-only authored kill objectives over the existing quest writer.
use super::reward_callbacks::StateOperation;
use super::world_callbacks::Position;
use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeathObjective {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardian: Option<GuardianSpawn>,
    pub key: String,
    pub quest: String,
    pub creature: String,
    pub stage: String,
    pub stage_value: i64,
    pub counter: String,
    pub required: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mission_journal: Option<MissionJournal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    state_ops: Vec<StateOperation>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub party_credit: bool,
    /// A personal ingredient drop can use the ordinary creature population.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    allow_any_position: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minimum: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maximum: Option<Position>,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GuardianSpawn {
    pub position: Position,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_positions: Vec<Position>,
    pub respawn_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<GuardianPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_waves: Option<LinkedWaves>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuardianPhase {
    Ferumbras,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WaveSpawn {
    pub creature: String,
    pub position: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LinkedWaves {
    pub thresholds: Vec<u8>,
    pub companions: Vec<WaveSpawn>,
    pub gate: WaveSpawn,
    pub heal: (u32, u32),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct MissionJournal {
    track: String,
    maximum: u16,
}

impl GuardianSpawn {
    pub fn positions(&self) -> impl Iterator<Item = Position> + '_ {
        std::iter::once(self.position).chain(self.additional_positions.iter().copied())
    }

    fn valid_for(&self, objective: &DeathObjective) -> bool {
        self.additional_positions.len() <= 7
            && match self.phase {
                None => true,
                Some(GuardianPhase::Ferumbras) => {
                    self.additional_positions.is_empty()
                        && objective.creature == "oteryn:creature.ferumbras_mortal_shell"
                        && objective.required == 1
                }
            }
            && (60_000..=3_600_000).contains(&self.respawn_ms)
            && self.positions().collect::<BTreeSet<_>>().len()
                == 1 + self.additional_positions.len()
            && self.linked_waves.as_ref().is_none_or(|waves| {
                waves
                    .companions
                    .iter()
                    .chain(std::iter::once(&waves.gate))
                    .all(|spawn| {
                        spawn.creature.starts_with("oteryn:creature.")
                            && super::valid_quest_key(&spawn.creature)
                            && objective.matches(
                                &objective.creature,
                                i32::from(spawn.position.x),
                                i32::from(spawn.position.y),
                                -i16::from(spawn.position.floor),
                            )
                    })
            })
            && self.positions().all(|position| {
                objective.matches(
                    &objective.creature,
                    i32::from(position.x),
                    i32::from(position.y),
                    -i16::from(position.floor),
                )
            })
    }
}

impl DeathObjective {
    pub(crate) fn transition(&self) -> QuestTransition {
        QuestTransition {
            key: self.key.clone(),
            quest: self.quest.clone(),
            completes: false,
            experience: None,
            world_change: None,
            effects: [
                QuestEffect {
                    track: self.stage.clone(),
                    from: QuestComparison::Eq(self.stage_value),
                    effect: QuestEffectKind::Add(0),
                },
                QuestEffect {
                    track: self.counter.clone(),
                    from: QuestComparison::Between(0, i64::from(self.required) - 1),
                    effect: QuestEffectKind::Add(1),
                },
            ]
            .into_iter()
            .chain(self.mission_journal.iter().map(|journal| QuestEffect {
                track: journal.track.clone(),
                from: QuestComparison::Between(0, i64::from(journal.maximum)),
                effect: QuestEffectKind::HuntMissionProgress {
                    kill_counter: 1,
                    maximum: journal.maximum,
                },
            }))
            .chain(self.state_ops.iter().map(StateOperation::quest_effect))
            .collect(),
        }
    }

    pub fn guardian_phase(&self) -> Option<GuardianPhase> {
        self.guardian.as_ref().and_then(|guardian| guardian.phase)
    }

    pub fn active(&self, tracks: &BTreeMap<String, i64>) -> bool {
        tracks.get(&self.stage) == Some(&self.stage_value)
            && tracks
                .get(&self.counter)
                .is_some_and(|count| (0..i64::from(self.required)).contains(count))
    }

    pub fn matches(&self, creature: &str, x: i32, y: i32, floor: i16) -> bool {
        self.creature == creature
            && match (self.minimum, self.maximum) {
                (Some(min), Some(max)) => {
                    floor == -i16::from(min.floor)
                        && (i32::from(min.x)..=i32::from(max.x)).contains(&x)
                        && (i32::from(min.y)..=i32::from(max.y)).contains(&y)
                }
                (None, None) => self.party_credit || self.allow_any_position,
                _ => false,
            }
    }

    #[cfg(test)]
    pub(super) fn area(&self) -> Option<(Position, Position)> {
        self.minimum.zip(self.maximum)
    }

    fn valid_area(&self) -> bool {
        match (self.minimum, self.maximum) {
            (Some(min), Some(max)) => {
                !self.allow_any_position
                    && (-15..=0).contains(&min.floor)
                    && min.floor == max.floor
                    && max.x.checked_sub(min.x).is_some_and(|span| span <= 64)
                    && max.y.checked_sub(min.y).is_some_and(|span| span <= 64)
            }
            (None, None) => {
                (self.party_credit ^ self.allow_any_position) && self.guardian.is_none()
            }
            _ => false,
        }
    }
}

pub fn is_grave_boss(transition: &str) -> bool {
    transition.starts_with("oteryn:quest-death/questpc7-grave-")
}

/// Crystal 201189f sir_nictros.lua: only Baeloc has a reward chest. Nictros is
/// the other half of the passage, whose guard also requires Baeloc's credit.
pub const GRAVE_NICTROS: &str = "oteryn:creature.sir_nictros";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    objectives: Vec<DeathObjective>,
    #[serde(default)]
    shared: Vec<SharedDeathObjective>,
}

/// Static objective descriptions; independent from the native live actor budget.
pub const MAX_OBJECTIVES: usize = 128;

fn parse(text: &str) -> Result<Vec<DeathObjective>, String> {
    let document: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut keys = BTreeSet::new();
    if document.schema != 1 || document.objectives.len() > MAX_OBJECTIVES {
        return Err("death objective bounds".into());
    }
    for objective in &document.objectives {
        if !objective.key.starts_with("oteryn:quest-death/")
            || [
                &objective.key,
                &objective.quest,
                &objective.stage,
                &objective.counter,
            ]
            .iter()
            .any(|key| !super::valid_quest_key(key))
            || !keys.insert(&objective.key)
            || !objective.creature.starts_with("oteryn:creature.")
            || !super::valid_quest_key(&objective.creature)
            || objective
                .creature
                .strip_prefix("oteryn:creature.")
                .is_none_or(str::is_empty)
            || objective.stage == objective.counter
            || objective.required == 0
            || objective.state_ops.len() + usize::from(objective.mission_journal.is_some())
                > super::QUESTSTATE0_RL_02 - 2
            || objective
                .state_ops
                .iter()
                .any(|operation| !operation.valid())
            || !objective.valid_area()
            || objective
                .guardian
                .as_ref()
                .is_some_and(|guardian| !guardian.valid_for(objective))
            || objective.sources.is_empty()
            || objective.sources.len() > 8
            || objective
                .sources
                .iter()
                .any(|source| source.is_empty() || source.len() > 1024)
        {
            return Err(format!("invalid death objective {}", objective.key));
        }
    }
    Ok(document.objectives)
}

pub fn load() -> Result<&'static [DeathObjective], String> {
    static DATA: OnceLock<Result<Vec<DeathObjective>, String>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut objectives: Vec<DeathObjective> = Vec::new();
        let mut keys = BTreeSet::new();
        for source in [
            include_str!("../../../../../content/quests/authored-death-objectives.json"),
            include_str!("../../../../../content/quests/classic-death-objectives.json"),
            include_str!("../../../../../content/quests/questpc7-death-objectives.json"),
            include_str!("../../../../../content/quests/wrath-payback-death-objectives.json"),
        ] {
            for objective in parse(source)? {
                if !keys.insert(objective.key.clone()) {
                    // QuestPC7 explicitly consolidates the existing smith cache.
                    // Only its provenance changes; never replace another plan.
                    let previous = objectives
                        .iter_mut()
                        .find(|row| row.key == objective.key)
                        .ok_or("missing duplicate objective")?;
                    let mut before = previous.clone();
                    let mut after = objective.clone();
                    before.sources.clear();
                    after.sources.clear();
                    if objective.key != "oteryn:quest-death/authored-smith-guardian"
                        || before != after
                        || !objective.sources.iter().any(|source| {
                            source.starts_with(
                                "reused:questpc8:3b315d18dbb0a3a00149a2a14b9a19fcb42053a1:",
                            )
                        })
                    {
                        return Err("conflicting death objective catalogue".into());
                    }
                    *previous = objective;
                    continue;
                }
                if objectives.len() >= MAX_OBJECTIVES {
                    return Err("duplicate or oversized death objective catalogue".into());
                }
                objectives.push(objective);
            }
        }
        Ok(objectives)
    })
    .as_ref()
    .map(Vec::as_slice)
    .map_err(Clone::clone)
}

pub(super) fn plan_key(objective: &DeathObjective) -> Result<String, String> {
    // The linked fight changes how the same terminal guardian enters the
    // world. Its durable event, bounds and track contract are unchanged.
    let mut durable_plan = objective.clone();
    if let Some(guardian) = &mut durable_plan.guardian {
        guardian.phase = None;
    }
    super::published_quest_pins::preserve_plan_citations(&mut durable_plan.sources);
    let digest: String =
        Sha256::digest(serde_json::to_vec(&durable_plan).map_err(|e| e.to_string())?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    Ok(format!("oteryn:quest-death-plan/{digest}"))
}

pub fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks: Vec<_> = catalogue.tracks.values().cloned().collect();
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    for objective in load()? {
        let Some(stage) = tracks.iter().find(|track| track.key == objective.stage) else {
            return Err("missing objective stage".into());
        };
        if stage.quest != objective.quest
            || !(stage.min..=stage.max).contains(&objective.stage_value)
        {
            return Err("foreign objective stage".into());
        }
        // This source approach predates the authored objective and owns only its stage.
        if objective.key == "oteryn:quest-death/berserker-treasure"
            && !tracks.iter().any(|track| track.key == objective.counter)
        {
            tracks.push(super::QuestTrack {
                key: objective.counter.clone(),
                quest: objective.quest.clone(),
                initial: 0,
                min: 0,
                max: i64::from(objective.required),
            });
        }
        let Some(counter) = tracks
            .iter_mut()
            .find(|track| track.key == objective.counter)
        else {
            return Err(format!(
                "{}: missing objective counter {}",
                objective.key, objective.counter
            ));
        };
        if counter.quest != objective.quest {
            return Err("foreign objective counter".into());
        }
        counter.max = counter.max.max(i64::from(objective.required));
        let plan_key = plan_key(objective)?;
        transitions.push(QuestTransition {
            key: plan_key,
            quest: objective.quest.clone(),
            effects: vec![QuestEffect {
                track: objective.stage.clone(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Computed,
            }],
            completes: false,
            experience: None,
            world_change: None,
        });
        transitions.push(objective.transition());
    }
    // Derive the deployed definition before Zelos also advanced the questline.
    // Existing saves retain their pin and all of their original track defaults.
    let quest = "oteryn:quest.grave_danger_quest";
    let previous = QuestStateCatalogue::new(
        &catalogue.content_revision,
        tracks
            .iter()
            .filter(|track| track.quest == quest)
            .cloned()
            .collect(),
        transitions
            .iter()
            .filter(|transition| transition.quest == quest)
            .cloned()
            .map(|mut transition| {
                if transition.key == super::grave_danger::ZELOS_DEATH {
                    transition
                        .effects
                        .retain(|effect| effect.track != super::grave_danger::QUESTLINE);
                }
                transition
            })
            .collect(),
    )
    .map_err(|e| format!("{e:?}"))?;
    let hash = previous
        .definition_hash(quest)
        .ok_or("Grave Danger predecessor")?;

    let mut extended = QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|e| format!("{e:?}"))?;
    extended.npc_legacy = catalogue.npc_legacy;
    extended.predecessors = catalogue.predecessors;
    extended
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: previous
                .declared_tracks()
                .map(|track| (track.key.clone(), track.initial))
                .collect(),
        });
    // The old Energy callback only initialized a fresh attempt. An existing
    // character with Lloyd still uncleared can now return via the Replica gate.
    let forgotten = "oteryn:quest.forgotten_knowledge_quest";
    let lloyd = load()?
        .iter()
        .find(|objective| objective.key == "oteryn:quest-death/questpc7-forgotten-lloyd")
        .ok_or("Lloyd objective")?;
    let current_lloyd_plan = plan_key(lloyd)?;
    let mut previous_lloyd = lloyd.clone();
    let centre = lloyd
        .guardian
        .as_ref()
        .ok_or("Lloyd predecessor centre")?
        .position;
    previous_lloyd.minimum = Some(Position {
        x: centre.x - 8,
        y: centre.y - 8,
        ..centre
    });
    previous_lloyd.maximum = Some(Position {
        x: centre.x + 8,
        y: centre.y + 8,
        ..centre
    });
    let previous_lloyd_plan = plan_key(&previous_lloyd)?;
    let old_forgotten = QuestStateCatalogue::new(
        &extended.content_revision,
        extended
            .tracks
            .values()
            .filter(|track| track.quest == forgotten)
            .cloned()
            .collect(),
        extended
            .transitions
            .values()
            .filter(|transition| transition.quest == forgotten)
            .cloned()
            .map(|mut transition| {
                if transition.key == current_lloyd_plan {
                    transition.key.clone_from(&previous_lloyd_plan);
                }
                if transition.key == "oteryn:quest-callback/questpc7-forgotten-energy-entry"
                    && let Some(effect) = transition.effects.iter_mut().find(|effect| {
                        effect.track == "oteryn:quest-progress/questpc7/forgotten/boss_0"
                    })
                {
                    effect.from = QuestComparison::Between(-1, -1);
                }
                transition
            })
            .collect(),
    )
    .map_err(|e| format!("{e:?}"))?;
    extended
        .predecessors
        .entry(forgotten.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash: old_forgotten
                .definition_hash(forgotten)
                .ok_or("Forgotten Knowledge predecessor")?,
            defaults: old_forgotten
                .declared_tracks()
                .map(|track| (track.key.clone(), track.initial))
                .collect(),
        });
    extended.authored_bindings = catalogue.authored_bindings;
    extended.native_recipe_evidence = catalogue.native_recipe_evidence;
    Ok(extended)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merged_catalogue_retains_both_authored_and_questpc7_guardians() -> Result<(), String> {
        let objectives = load()?;
        for key in [
            "oteryn:quest-death/authored-anniversary-cyclops",
            "oteryn:quest-death/questpc7-hydra-guardian",
        ] {
            assert!(
                objectives
                    .iter()
                    .any(|row| row.key == key && row.guardian.is_some())
            );
        }
        // Wrath of the Emperor Payback adds the Zalamon terminal objective.
        assert_eq!(objectives.len(), 112);
        assert_eq!(
            objectives
                .iter()
                .filter(|row| row.key == "oteryn:quest-death/authored-smith-guardian")
                .count(),
            1
        );
        Ok(())
    }
    fn fixture(count: usize) -> Result<serde_json::Value, String> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/questpc7-death-objectives.json"
        ))
        .map_err(|error| error.to_string())?;
        let rows: Vec<_> = (0..count)
            .map(|i| {
                let mut row = source["objectives"][0].clone();
                row["key"] = format!("oteryn:quest-death/catalogue-test-{i}").into();
                row
            })
            .collect();
        Ok(serde_json::json!({"schema":1,"objectives":rows}))
    }
    #[test]
    fn static_catalogue_has_its_own_closed_bound() -> Result<(), String> {
        assert_eq!(
            parse(&fixture(MAX_OBJECTIVES)?.to_string())?.len(),
            MAX_OBJECTIVES
        );
        assert!(parse(&fixture(MAX_OBJECTIVES + 1)?.to_string()).is_err());
        Ok(())
    }
    #[test]
    fn expanded_catalogue_preserves_every_spatial_credit_and_source_guard() -> Result<(), String> {
        for case in 0..9 {
            let mut document = fixture(2)?;
            match case {
                0 => document["schema"] = 2.into(),
                1 => document["objectives"][1]["key"] = document["objectives"][0]["key"].clone(),
                2 => document["objectives"][0]["required"] = 0.into(),
                3 => {
                    document["objectives"][0]["counter"] =
                        document["objectives"][0]["stage"].clone()
                }
                4 => document["objectives"][0]["guardian"]["respawn_ms"] = 59_999.into(),
                5 => document["objectives"][0]["guardian"]["respawn_ms"] = 3_600_001.into(),
                6 => {
                    document["objectives"][0]["maximum"]["x"] =
                        (document["objectives"][0]["minimum"]["x"]
                            .as_u64()
                            .ok_or("coordinate")?
                            + 65)
                            .into()
                }
                7 => document["objectives"][0]["sources"] = serde_json::json!([]),
                _ => document["objectives"][0]["maximum"]["floor"] = 1.into(),
            }
            assert!(parse(&document.to_string()).is_err(), "case {case}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod guardian_tests {
    use super::*;

    #[test]
    fn bounded_guardian_groups_reject_duplicate_foreign_and_outside_cells() -> Result<(), String> {
        let objective: DeathObjective = serde_json::from_value(serde_json::json!({
            "key":"oteryn:quest-death/test", "quest":"oteryn:quest.test",
            "creature":"oteryn:creature.demon", "stage":"oteryn:stage",
            "stage_value":1,"counter":"oteryn:counter","required":8,
            "minimum":{"x":0,"y":0,"floor":-1},"maximum":{"x":10,"y":10,"floor":-1},
            "sources":["oteryn-authored:test"],
            "guardian":{"position":{"x":1,"y":1,"floor":-1},
                "additional_positions":[{"x":2,"y":1,"floor":-1}],"respawn_ms":90000}
        }))
        .map_err(|e| e.to_string())?;
        let mut guardian = objective.guardian.clone().ok_or("guardian")?;
        assert!(guardian.valid_for(&objective));
        guardian.additional_positions = (2..=8).map(|x| Position { x, y: 1, floor: -1 }).collect();
        assert!(guardian.valid_for(&objective));
        guardian.additional_positions.push(Position {
            x: 9,
            y: 1,
            floor: -1,
        });
        assert!(!guardian.valid_for(&objective));
        for position in [
            guardian.position,
            Position {
                x: 11,
                y: 1,
                floor: -1,
            },
            Position {
                x: 2,
                y: 1,
                floor: -2,
            },
        ] {
            guardian.additional_positions = vec![position];
            assert!(!guardian.valid_for(&objective));
        }
        guardian.additional_positions = vec![
            Position {
                x: 2,
                y: 1,
                floor: -1
            };
            2
        ];
        assert!(!guardian.valid_for(&objective));
        guardian.additional_positions.clear();
        assert!(guardian.valid_for(&objective));
        assert!(
            serde_json::to_value(&guardian)
                .map_err(|e| e.to_string())?
                .get("additional_positions")
                .is_none(),
            "old single-guardian definition hashes remain stable"
        );
        Ok(())
    }
}

/// A pair of channel-wide death counters opened by separate source mechanisms.
/// The portal additionally requires the same two tallies from the entering character.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedDeathObjective {
    pub mechanisms: [String; 2],
    pub creatures: [String; 2],
    pub entry: String,
    pub portal: Position,
    pub appearance: u16,
    pub action: u16,
    pub minimum: Position,
    pub maximum: Position,
    pub window_ms: u32,
    pub required: u16,
}

pub fn shared() -> Result<&'static [SharedDeathObjective], String> {
    static DATA: OnceLock<Result<Vec<SharedDeathObjective>, String>> = OnceLock::new();
    DATA.get_or_init(|| {
        let document: Document = serde_json::from_str(include_str!(
            "../../../../../content/quests/questpc7-death-objectives.json"
        ))
        .map_err(|error| error.to_string())?;
        let mut callbacks = BTreeSet::new();
        let mut portals = BTreeSet::new();
        if document.shared.len() > 16
            || document.shared.iter().any(|rule| {
                rule.mechanisms.iter().chain([&rule.entry]).any(|key| {
                    !key.starts_with("oteryn:quest-callback/")
                        || !super::valid_quest_key(key)
                        || !callbacks.insert(key)
                }) || rule.creatures[0] == rule.creatures[1]
                    || rule.creatures.iter().any(|key| {
                        !key.starts_with("oteryn:creature.") || !super::valid_quest_key(key)
                    })
                    || !(1..=3_600_000).contains(&rule.window_ms)
                    || !(1..=32).contains(&rule.required)
                    || rule.appearance == 0
                    || rule.action == 0
                    || !portals.insert(rule.portal)
                    || !(-15..=0).contains(&rule.minimum.floor)
                    || rule.minimum.floor != rule.maximum.floor
                    || !rule.contains(
                        i32::from(rule.portal.x),
                        i32::from(rule.portal.y),
                        -i16::from(rule.portal.floor),
                    )
            })
        {
            return Err("invalid shared death objectives".into());
        }
        Ok(document.shared)
    })
    .as_ref()
    .map(Vec::as_slice)
    .map_err(Clone::clone)
}

impl SharedDeathObjective {
    pub fn contains(&self, x: i32, y: i32, floor: i16) -> bool {
        floor == -i16::from(self.minimum.floor)
            && (i32::from(self.minimum.x)..=i32::from(self.maximum.x)).contains(&x)
            && (i32::from(self.minimum.y)..=i32::from(self.maximum.y)).contains(&y)
    }

    /// For each creature, whether the character ever killed enough of them. The count is the
    /// track that a death rule of this quest raises for that creature.
    pub fn stored(
        &self,
        rules: &[super::source_deaths::Rule],
        quest: &str,
        tracks: &BTreeMap<String, i64>,
    ) -> [bool; 2] {
        self.creatures.each_ref().map(|creature| {
            rules
                .iter()
                .filter(|rule| rule.quest == quest && rule.matches_creature(creature))
                .flat_map(|rule| &rule.effects)
                .filter(|effect| effect.add.is_some_and(|add| add > 0))
                .any(|effect| {
                    tracks
                        .get(&effect.track)
                        .is_some_and(|count| *count >= i64::from(self.required))
                })
        })
    }
}

#[cfg(test)]
#[path = "death_objectives_stored_tests.rs"]
mod stored_tests;

#[cfg(test)]
mod shared_death_tests {
    use super::*;
    use crate::quest::world_callbacks::{self, EncounterPhase, Trigger};

    #[test]
    fn forgotten_shared_death_gate_and_rebirth_bind_existing_quest_callers() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let rule = shared()?
            .iter()
            .find(|gate| gate.action == 26665)
            .ok_or("Replica gate")?;
        for mechanism in &rule.mechanisms {
            assert!(
                callbacks
                    .iter()
                    .any(|row| row.key == *mechanism && row.trigger == Trigger::Use)
            );
        }
        assert!(callbacks.iter().any(|row| row.key == rule.entry
            && row.trigger == Trigger::StepIn
            && row.selector.position == Some(rule.portal)));
        let encounter = callbacks
            .iter()
            .find_map(|row| {
                let encounter = row.effects.encounter.as_ref()?;
                matches!(&encounter.phase, Some(EncounterPhase::Rebirth(_))).then_some(encounter)
            })
            .ok_or("rebirth encounter")?;
        let Some(EncounterPhase::Rebirth(phase)) = &encounter.phase else {
            return Err("rebirth phase".into());
        };
        assert!(load()?.iter().any(|objective| {
            objective.matches(
                &phase.boss,
                i32::from(phase.return_to.x),
                i32::from(phase.return_to.y),
                -i16::from(phase.return_to.floor),
            )
        }));
        assert_eq!(encounter.monsters.len(), 1 + phase.vulnerable_forms.len());
        Ok(())
    }
}
