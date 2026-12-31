//! Quest journals and native callbacks for personal and shared world changes, with
//! optional reset admission.
use super::{QuestStateCatalogue, QuestTrack, native_kills::Counter};
use crate::r4_entries::{R4_PERSONAL_WORLD_PROGRAMS, parse_rows};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::{LazyLock, OnceLock},
};

crate::quest::native_facts::objects::facts!("world-change-journals.json",
    progress_prefix: &'static str => text,
    callback_prefix: &'static str => text,
    kill_prefix: &'static str => text,
    reward_prefix: &'static str => text,
    lumberjack_quest: &'static str => text,
    lumberjack_program: &'static str => text,
    hive_quest: &'static str => text,
    lumberjack_rewards: [&'static str; 2] => texts,
    escort_program: &'static str => text,
    kingsday_program: &'static str => text,
);

pub const LUMBERJACK_QUEST: &str = FACTS.lumberjack_quest;
pub const LUMBERJACK_PROGRAM: &str = FACTS.lumberjack_program;
pub const KINGSDAY_PROGRAM: &str = FACTS.kingsday_program;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "'de: 'static"))]
struct Document {
    schema: u32,
    programs: Vec<Program>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "'de: 'static"))]
struct Program {
    key: String,
    quest: String,
    mode: String,
    repeat: String,
    runtime_enabled: bool,
    requires_premium: bool,
    minimum_level: u32,
    journal: Journal,
    phase_track: String,
    tracks: Vec<Track>,
    world_callbacks: Vec<serde_json::Value>,
    #[serde(skip)]
    compiled_world_callbacks: Vec<super::world_callbacks::Callback>,
    #[serde(default)]
    egress_callbacks: Vec<String>,
    #[serde(default)]
    reset_gate: Option<ResetGate>,
    #[serde(default)]
    return_landing: Option<super::world_callbacks::Position>,
    npc_callbacks: Vec<serde_json::Value>,
    counters: Vec<AreaCounter>,
    stage_bindings: std::collections::BTreeMap<String, Vec<String>>,
    completion: Completion,
    achievement: Option<String>,
    taming: Option<serde_json::Value>,
    sources: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResetGate {
    key: &'static str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    name: String,
    objectives: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    key: String,
    quest: String,
    initial: i64,
    min: i64,
    max: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Completion {
    callbacks: Vec<String>,
    counter_track: Option<String>,
    counter_target: Option<i64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AreaCounter {
    transition: &'static str,
    creature: &'static str,
    quest: &'static str,
    track: &'static str,
    gate: &'static str,
    maximum: i64,
    area: [u16; 6],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    world_change: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spawn_cohort: Option<&'static str>,
    #[serde(skip)]
    compiled: Option<Counter>,
}

fn document() -> Result<&'static Document, String> {
    static DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();
    DOCUMENT
        .get_or_init(|| {
            parse(include_str!(
                "../../../../../content/quests/world-change-journals.json"
            ))
        })
        .as_ref()
        .map_err(Clone::clone)
}

// Egress may only restore the already earned phase and return to its own entrance.
fn validate_egress(p: &Program) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    if p.egress_callbacks.len() > 4 {
        return Err("personal egress bounds".into());
    }
    for key in &p.egress_callbacks {
        if !seen.insert(key) || p.completion.callbacks.contains(key) {
            return Err("personal egress ownership".into());
        }
        let exit = p
            .world_callbacks
            .iter()
            .find(|c| c["key"].as_str() == Some(key))
            .ok_or("personal egress callback")?;
        let entrance = p
            .world_callbacks
            .iter()
            .find(|c| {
                !p.egress_callbacks
                    .iter()
                    .any(|key| c["key"].as_str() == Some(key))
                    && p.return_landing.map_or_else(
                        || c["selector"]["position"] == exit["teleport"],
                        |landing| serde_json::json!(landing) == exit["teleport"],
                    )
                    && c["storage"].as_array().is_some_and(|storage| {
                        storage.iter().any(|guard| {
                            guard["track"].as_str() == Some(&p.phase_track)
                                && guard["minimum"].as_i64().is_some_and(|n| n <= 0)
                                && guard["maximum"].as_i64().is_some_and(|n| n >= 0)
                                && guard["set"].as_i64().is_some_and(|n| n >= 1)
                        })
                    })
            })
            .ok_or("personal egress entrance")?;
        let phase = p
            .tracks
            .iter()
            .find(|t| t.key == p.phase_track)
            .ok_or("egress phase")?;
        let mut expected = entrance.clone();
        expected["key"] = key.clone().into();
        expected["selector"] = exit["selector"].clone();
        expected["teleport"] = p.return_landing.map_or_else(
            || entrance["selector"]["position"].clone(),
            |landing| serde_json::json!(landing),
        );
        if let Some(fields) = expected.as_object_mut() {
            fields.remove("world_change");
        }
        expected["minimum_level"] = serde_json::Value::Null;
        expected["storage"] = serde_json::json!([{"track":p.phase_track,"minimum":1,"maximum":phase.max,"set":1,"at_least":true}]);
        // Compare every field, so future value-bearing callback fields fail closed too.
        if exit != &expected
            || (p.return_landing.is_some() && entrance["teleport"] != exit["selector"]["position"])
            || exit["trigger"] != "use"
            || exit["selector"]["position"].is_null()
            || entrance["offerings"] != serde_json::json!([])
            || entrance["passages"] != serde_json::json!([])
            || !entrance["item_on_target"].is_null()
            || !entrance["lever"].is_null()
            || entrance["return_on_failure"] != false
            || entrance["reversible"] != false
            || entrance.as_object().is_none_or(|fields| {
                fields.keys().any(|key| {
                    ![
                        "key",
                        "quest",
                        "trigger",
                        "selector",
                        "storage",
                        "teleport",
                        "minimum_level",
                        "world_change",
                        "requires_world_admission",
                        "offerings",
                        "passages",
                        "item_on_target",
                        "lever",
                        "return_on_failure",
                        "reversible",
                        "sources",
                        "failure_message",
                        "success_message",
                    ]
                    .contains(&key.as_str())
                })
            })
        {
            return Err("personal egress must be transport only".into());
        }
    }
    Ok(())
}

fn parse(source: &'static str) -> Result<Document, String> {
    let mut document: Document = serde_json::from_str(source).map_err(|e| e.to_string())?;
    let mut keys = BTreeSet::new();
    if document.schema != 1 || document.programs.len() > 16 {
        return Err("world-change journal bounds".into());
    }
    for program in &mut document.programs {
        let prefix = format!("{}{}/", FACTS.progress_prefix, program.key);
        if !keys.insert(program.quest.clone())
            || program.mode
                != if program.reset_gate.is_some() {
                    "reset_bound"
                } else if program.key == FACTS.escort_program {
                    "shared_escort"
                } else {
                    "personal_on_demand"
                }
            || program.repeat != "once"
            || program
                .reset_gate
                .as_ref()
                .is_some_and(|gate| gate.key != program.key)
            || (program.return_landing.is_some() && program.reset_gate.is_none())
            || program.sources.is_empty()
            || program.journal.name.is_empty()
            || program.journal.name.len() > 128
            || program.journal.objectives.is_empty()
            || program.journal.objectives.join(" ").len() > 800
            || !super::valid_quest_key(&program.quest)
            || program.phase_track != format!("{prefix}phase")
            || program.tracks.is_empty()
            || program.tracks.len() > 8
            || program.stage_bindings.is_empty()
            || program.stage_bindings.values().any(Vec::is_empty)
            || program
                .sources
                .iter()
                .any(|url| !url.starts_with("https://"))
            || program.tracks.iter().any(|track| {
                track.quest != program.quest
                    || !track.key.starts_with(&prefix)
                    || track.min > track.initial
                    || track.initial > track.max
                    || (track.max > 10_000
                        && !(track.key == format!("{prefix}waves") && track.max == i64::MAX))
            })
        {
            return Err(format!("invalid personal journal {}", program.key));
        }
        // Incomplete source programmes stay outside every executable registry.
        if !program.runtime_enabled {
            continue;
        }
        if program.taming.is_some()
            || program.achievement.as_deref().is_some_and(|key| {
                !key.starts_with("oteryn:achievement/") || !super::valid_quest_key(key)
            })
        {
            return Err("unsupported enabled journal reward policy".into());
        }
        validate_egress(program)?;
        let callbacks = super::world_callbacks::parse(
            &serde_json::json!({
                "schema": 1, "callbacks": program.world_callbacks,
            })
            .to_string(),
        )?;
        let mut events = BTreeSet::new();
        for callback in &callbacks {
            if callback.quest != program.quest
                || !callback.requires_world_admission
                || callback.world_change.as_deref()
                    != if program.egress_callbacks.contains(&callback.key) {
                        None
                    } else {
                        program.reset_gate.as_ref().map(|gate| gate.key)
                    }
                || callback.minimum_level.unwrap_or(0)
                    != if program.egress_callbacks.contains(&callback.key) {
                        0
                    } else {
                        program.minimum_level
                    }
                || !callback
                    .key
                    .starts_with(&format!("{}{}/", FACTS.callback_prefix, program.key))
                || callback
                    .storage
                    .iter()
                    .any(|s| !program.tracks.iter().any(|t| t.key == s.track))
            {
                return Err("personal journal callback ownership".into());
            }
            events.insert(callback.key.clone());
        }
        program.compiled_world_callbacks = callbacks;
        let npc_callbacks = lower_npc_callbacks(program)?;
        for callback in &npc_callbacks {
            events.insert(callback.key.clone());
        }
        program.npc_callbacks = npc_callbacks
            .into_iter()
            .map(|callback| serde_json::to_value(callback).map_err(|error| error.to_string()))
            .collect::<Result<_, _>>()?;
        for counter in &mut program.counters {
            let [x0, x1, y0, y1, z0, z1] = counter.area;
            if counter.quest != program.quest
                || counter.maximum < 1
                || counter.maximum > 10_000
                || x0 > x1
                || y0 > y1
                || z0 > z1
                || z1 > 15
                || !counter
                    .transition
                    .starts_with(&format!("{}{}/", FACTS.kill_prefix, program.key))
                || !super::valid_quest_key(counter.creature)
                || counter.world_change.is_some_and(|change| {
                    counter
                        .creature
                        .strip_prefix("oteryn:creature.")
                        .is_none_or(|creature| {
                            change != format!("{}_population_{creature}", program.key)
                        })
                })
                || counter.spawn_cohort.is_some_and(|key| key != program.key)
                || !program
                    .tracks
                    .iter()
                    .any(|t| t.key == counter.track && t.max == counter.maximum)
                || !program
                    .tracks
                    .iter()
                    .any(|t| t.key == counter.gate && t.max == 1)
            {
                return Err("personal journal counter ownership".into());
            }
            counter.compiled = Some(Counter {
                authored_stage: false,
                transition: counter.transition,
                creature: counter.creature,
                quest: counter.quest,
                track: counter.track,
                gate: counter.gate,
                maximum: counter.maximum,
                death_area: None,
                world_change: counter
                    .world_change
                    .or(program.reset_gate.as_ref().map(|gate| gate.key)),
            });
            events.insert(counter.transition.into());
        }
        if program
            .stage_bindings
            .values()
            .flatten()
            .any(|event| !events.contains(event))
            || (program.completion.callbacks.is_empty()
                && program.completion.counter_track.is_none())
            || program
                .completion
                .callbacks
                .iter()
                .any(|event| !events.contains(event))
        {
            return Err("unbound personal journal stage".into());
        }
        match (
            &program.completion.counter_track,
            program.completion.counter_target,
        ) {
            (None, None) => {}
            (Some(track), Some(target))
                if program.completion.callbacks.is_empty()
                    && target > 0
                    && program
                        .counters
                        .iter()
                        .any(|counter| counter.track == track)
                    && program
                        .counters
                        .iter()
                        .filter(|counter| counter.track == track)
                        .all(|counter| counter.maximum == target) => {}
            _ => return Err("unbound personal journal counter goal".into()),
        }
    }
    Ok(document)
}

fn lower_npc_callbacks(
    program: &Program,
) -> Result<Vec<super::reward_callbacks::RewardCallback>, String> {
    if program.npc_callbacks.len() > 16 {
        return Err("personal journal NPC callback bound".into());
    }
    let mut callbacks = Vec::new();
    for value in &program.npc_callbacks {
        let mut value = value.clone();
        let fields = value.as_object_mut().ok_or("NPC callback object")?;
        // These are programme requirements, not optional per-dialogue overrides.
        fields.insert("requires_premium".into(), program.requires_premium.into());
        fields.insert(
            "minimum_level".into(),
            (program.minimum_level > 0)
                .then_some(program.minimum_level)
                .into(),
        );
        let callback: super::reward_callbacks::RewardCallback =
            serde_json::from_value(value).map_err(|error| error.to_string())?;
        if callback.quest != program.quest
            || !callback
                .key
                .starts_with(&format!("{}{}/", FACTS.reward_prefix, program.key))
            || (callback.carried_item.is_some()
                && (program.mode != "shared_escort" || callback.npc_tool_target().is_none()))
            || callback.counter.as_ref().is_some_and(|counter| {
                !program.tracks.iter().any(|track| {
                    track.key == counter.track && track.initial == 0 && track.max == counter.maximum
                })
            })
            || callback.completes != program.completion.callbacks.contains(&callback.key)
            || callback.achievement.as_ref().is_some_and(|achievement| {
                !callback.completes || program.achievement.as_ref() != Some(achievement)
            })
            || callback
                .storage
                .iter()
                .map(|storage| &storage.track)
                .chain(callback.state_ops.iter().map(|operation| &operation.track))
                .any(|key| !program.tracks.iter().any(|track| &track.key == key))
        {
            return Err("personal journal NPC callback ownership".into());
        }
        callbacks.push(callback);
    }
    if program.achievement.is_some()
        && program.completion.counter_track.is_none()
        && !callbacks
            .iter()
            .any(|callback| callback.achievement.is_some())
    {
        return Err("personal journal achievement has no final NPC receipt".into());
    }
    super::reward_callbacks::validate_callbacks(&callbacks)?;
    Ok(callbacks)
}

pub(super) fn npc_callbacks() -> Result<Vec<super::reward_callbacks::RewardCallback>, String> {
    document()?
        .programs
        .iter()
        .filter(|program| program.runtime_enabled)
        .flat_map(|program| &program.npc_callbacks)
        .cloned()
        .map(|value| serde_json::from_value(value).map_err(|error| error.to_string()))
        .collect()
}

pub(super) fn callbacks() -> Result<Vec<super::world_callbacks::Callback>, String> {
    let values: Vec<_> = document()?
        .programs
        .iter()
        .filter(|p| p.runtime_enabled)
        .flat_map(|p| p.world_callbacks.iter().cloned())
        .collect();
    super::world_callbacks::parse(&serde_json::json!({"schema":1,"callbacks":values}).to_string())
}

/// One row of `content/quests/personal-world-programs`: a journal programme and its quest.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonalProgram {
    program: String,
    quest: String,
}

static PERSONAL_PROGRAMS: LazyLock<Result<Vec<PersonalProgram>, String>> = LazyLock::new(|| {
    Ok(parse_rows(R4_PERSONAL_WORLD_PROGRAMS)?
        .into_iter()
        .map(|(_, row)| row)
        .collect())
});

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(super) fn check() -> Result<(), String> {
    PERSONAL_PROGRAMS.as_ref().map(|_| ()).map_err(Clone::clone)
}

fn selected_personal_program(quest: &str) -> Option<&'static Program> {
    let selected = PERSONAL_PROGRAMS.as_ref().ok()?;
    document().ok()?.programs.iter().find(|program| {
        program.runtime_enabled
            && program.quest == quest
            && program.repeat == "once"
            && selected
                .iter()
                .any(|row| row.program == program.key && row.quest == program.quest)
    })
}

/// Only the two authored NPC callbacks may write this otherwise unavailable donor mission.
pub fn lumberjack_dialogue(callback: &super::reward_callbacks::RewardCallback) -> bool {
    callback.quest == FACTS.lumberjack_quest
        && FACTS.lumberjack_rewards.contains(&callback.key.as_str())
        && authored_by(callback, FACTS.lumberjack_program)
}

/// The respectful greeting that ends the personal Kingsday journey. The donor names no
/// mission for it, so only this exact authored row may write.
pub fn kingsday_greeting(callback: &super::reward_callbacks::RewardCallback) -> bool {
    authored_by(callback, FACTS.kingsday_program)
}

fn authored_by(callback: &super::reward_callbacks::RewardCallback, program: &str) -> bool {
    document().is_ok_and(|document| {
        document
            .programs
            .iter()
            .filter(|p| p.runtime_enabled && p.key == program && p.quest == callback.quest)
            .flat_map(|p| &p.npc_callbacks)
            .any(|row| serde_json::to_value(callback).as_ref().ok() == Some(row))
    })
}

/// These selected personal recipes are independent of the unavailable donor missions.
/// The writer still proves the physical World cause and every bound admission input.
pub fn selected_personal_world_transition(
    transition: &super::QuestTransition,
    callback: &super::world_callbacks::Callback,
) -> bool {
    selected_personal_program(&transition.quest).is_some_and(|program| {
        program.compiled_world_callbacks.iter().any(|canonical| {
            canonical == callback
                && super::world_callbacks::primary_transition(canonical)
                    .is_ok_and(|expected| expected == *transition)
        })
    })
}

/// A registered counter is only eligible with the writer's validated native death proof.
pub fn selected_personal_counter_transition(transition: &super::QuestTransition) -> bool {
    selected_personal_program(&transition.quest).is_some_and(|program| {
        program
            .counters
            .iter()
            .filter_map(|counter| counter.compiled)
            .any(|counter| counter.transition() == *transition)
    })
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks: Vec<_> = catalogue.tracks.into_values().collect();
    for program in document()?.programs.iter().filter(|p| p.runtime_enabled) {
        for track in &program.tracks {
            tracks.push(QuestTrack {
                key: track.key.clone(),
                quest: track.quest.clone(),
                initial: track.initial,
                min: track.min,
                max: track.max,
            });
        }
    }
    let river = &oteryn_gameplay_world_change::fishing::RIVER;
    tracks.push(QuestTrack {
        key: river.track.into(),
        quest: river.quest.into(),
        initial: 0,
        min: 0,
        max: 1,
    });
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks,
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}

pub(super) fn counters() -> Result<impl Iterator<Item = &'static Counter>, String> {
    Ok(document()?
        .programs
        .iter()
        .filter(|p| p.runtime_enabled)
        .flat_map(|p| p.counters.iter().filter_map(|c| c.compiled.as_ref())))
}

/// Party counters that need the victim's exact position in their receipt.
#[must_use]
pub fn requires_death_position(transition: &str) -> bool {
    transition.starts_with(FACTS.kill_prefix)
        || super::native_kills::great_dragon_hunt::owns(transition)
}

/// Reset-gated goals require a native spawn home and the producing Channel epoch.
pub fn counter_reset_gate(transition: &str) -> Option<&'static str> {
    if !transition.starts_with(FACTS.kill_prefix) {
        return None;
    }
    document().ok()?.programs.iter().find_map(|p| {
        (p.runtime_enabled
            && p.counters
                .iter()
                .any(|counter| counter.transition == transition))
        .then(|| p.reset_gate.as_ref().map(|gate| gate.key))
        .flatten()
    })
}

pub fn required_spawn_cohort(transition: &str) -> Option<&'static str> {
    document()
        .ok()?
        .programs
        .iter()
        .filter(|p| p.runtime_enabled)
        .flat_map(|p| &p.counters)
        .find(|counter| counter.transition == transition)?
        .spawn_cohort
}

/// Position is captured from the actual dead actor; a player's later position is irrelevant.
#[must_use]
pub fn admits_position(transition: &str, position: Option<(u16, u16, i8)>) -> bool {
    if super::native_kills::great_dragon_hunt::owns(transition) {
        return super::native_kills::great_dragon_hunt::admits_position(position);
    }
    if !requires_death_position(transition) {
        return true;
    }
    let Ok(document) = document() else {
        return false;
    };
    let Some(counter) = document
        .programs
        .iter()
        .filter(|p| p.runtime_enabled)
        .flat_map(|p| &p.counters)
        .find(|c| c.transition == transition)
    else {
        return false;
    };
    let Some((x, y, floor)) = position else {
        return false;
    };
    let [x0, x1, y0, y1, z0, z1] = counter.area;
    (x0..=x1).contains(&x)
        && (y0..=y1).contains(&y)
        && (i32::from(z0)..=i32::from(z1)).contains(&-i32::from(floor))
}

pub(super) fn completes(callback: &str) -> bool {
    document().is_ok_and(|d| {
        d.programs
            .iter()
            .filter(|p| p.runtime_enabled)
            .any(|p| completion_matches(p, callback))
    })
}

fn completion_matches(program: &Program, event: &str) -> bool {
    program.completion.callbacks.iter().any(|key| key == event)
        || program.counters.iter().any(|counter| {
            counter.transition == event
                && program.completion.counter_track.as_deref() == Some(counter.track)
                && program.completion.counter_target == Some(counter.maximum)
        })
}

fn counter_achievement<'a>(program: &'a Program, event: &str) -> Option<&'a str> {
    if program.runtime_enabled
        && program
            .counters
            .iter()
            .any(|counter| counter.transition == event)
        && completion_matches(program, event)
    {
        program.achievement.as_deref()
    } else {
        None
    }
}

/// Immutable reward policy for a native counter's final, goal-reaching receipt.
/// The durable caller must also verify the committed goal and native death proof.
pub fn counter_completion_achievement(event: &str) -> Result<Option<&'static str>, String> {
    Ok(document()?
        .programs
        .iter()
        .filter(|program| program.runtime_enabled)
        .find_map(|program| counter_achievement(program, event)))
}

fn journal_end(p: &Program) -> Result<(String, i64), String> {
    if let (Some(track), Some(target)) = (&p.completion.counter_track, p.completion.counter_target)
    {
        return Ok((track.clone(), target));
    }
    let end = p
        .world_callbacks
        .iter()
        .chain(&p.npc_callbacks)
        .filter(|c| {
            p.completion
                .callbacks
                .iter()
                .any(|key| c["key"].as_str() == Some(key))
        })
        .filter_map(|c| {
            c["storage"]
                .as_array()?
                .iter()
                .find(|s| s["track"].as_str() == Some(&p.phase_track))?["set"]
                .as_i64()
        })
        .max()
        .ok_or("journal completion phase")?;
    Ok((p.phase_track.clone(), end))
}

/// The personal Hive journal and the shared mission scope expose separate completion facts.
pub fn hive_journal_completion(
    quest: &str,
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Option<bool> {
    if quest != FACTS.hive_quest {
        return None;
    }
    let program = selected_personal_program(quest)?;
    let (track, end) = journal_end(program).ok()?;
    tracks
        .get(&track)
        .filter(|value| **value > 0)
        .map(|value| *value >= end)
}

/// Requirement terms are included in the callback binding and read in its fenced transaction.
#[must_use]
pub fn requires_premium(callback: &str) -> bool {
    document().is_ok_and(|d| d.programs.iter().any(|p| premium_required(p, callback)))
}

fn premium_required(p: &Program, callback: &str) -> bool {
    p.runtime_enabled
        && p.requires_premium
        && !p.egress_callbacks.iter().any(|key| key == callback)
        && p.world_callbacks
            .iter()
            .any(|c| c["key"].as_str() == Some(callback))
}

/// Bind executable journal rules, including death areas, to every activation receipt.
pub(super) fn policy_binding(callback: &str) -> Result<Option<serde_json::Value>, String> {
    let program = document()?
        .programs
        .iter()
        .filter(|p| p.runtime_enabled)
        .find(|p| {
            p.world_callbacks
                .iter()
                .any(|c| c["key"].as_str() == Some(callback))
        });
    program.map(executable_policy).transpose()
}

fn executable_policy(p: &Program) -> Result<serde_json::Value, String> {
    let base = serde_json::to_value((
        &p.key,
        &p.quest,
        p.requires_premium,
        p.minimum_level,
        &p.counters,
        &p.completion,
        &p.achievement,
        &p.taming,
    ))
    .map_err(|error| error.to_string())?;
    Ok(if p.reset_gate.is_some() {
        serde_json::json!({"base":base,"egress_callbacks":p.egress_callbacks,"reset_gate":p.reset_gate,"return_landing":p.return_landing})
    } else if p.egress_callbacks.is_empty() {
        base
    } else {
        serde_json::json!({"base":base,"egress_callbacks":p.egress_callbacks})
    })
}

pub(super) fn append_journals(entries: &mut Vec<super::log::QuestLogQuest>) -> Result<(), String> {
    use super::log::{
        JournalPiece, JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest,
    };
    for p in document()?.programs.iter().filter(|p| p.runtime_enabled) {
        let (mission_track, end) = journal_end(p)?;
        let mut pieces = vec![JournalPiece::Text(p.journal.objectives.join(" "))];
        let mut seen = BTreeSet::new();
        for counter in &p.counters {
            if seen.insert(counter.track) {
                pieces.extend([
                    JournalPiece::Text(" Progress: ".into()),
                    JournalPiece::Track(counter.track.into()),
                    JournalPiece::Text(format!("/{}.", counter.maximum)),
                ]);
            }
        }
        entries.retain(|entry| entry.key != p.quest);
        entries.push(QuestLogQuest {
            key: p.quest.clone(),
            title: p.journal.name.clone(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((p.phase_track.clone(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: p.journal.name.clone(),
                track: mission_track,
                start_value: i64::from(p.completion.counter_track.is_none()),
                end_value: end,
                journal: QuestJournal::Fixed(JournalText::Template(pieces)),
            }],
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "world_change_journals_tests.rs"]
mod tests;
