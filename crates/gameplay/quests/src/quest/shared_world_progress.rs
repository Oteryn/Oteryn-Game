//! Explicit Oteryn native bindings for source-defined shared progress.
//!
//! Objective quantities and task identities: wiki56916@1184992 (War Against
//! the Hive), retained source_fact_supplements. These coordinates are authored
//! native choices around sourced Orockle33448,31309,7 and Navigator33639,31377,9;
//! they are not donor map coordinates. Task markers never award world progress:
//! only the actual Orockle completed-task receipt may do so.
use super::QuestTrackChange;
use crate::r4_entries::{R4_SHARED_PROGRESS, parse_rows};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedAction {
    HiveTask(u8),
    HeartDestroyed,
    SoulNetDestroyed,
    CoralPathCompleted,
    StairPathCompleted,
}
#[derive(Debug, Clone, Copy)]
pub struct NativeBinding {
    pub key: &'static str,
    pub action: SharedAction,
    pub position: (u16, u16, i8),
    pub appearance: u16,
    pub track: &'static str,
    pub required: i64,
    pub achievement_progress: &'static [(&'static str, u32)],
}
/// One row of `content/quests/shared-progress`: the Hive tasks first, in task order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: String,
    action: SharedAction,
    position: (u16, u16, i8),
    appearance: u16,
    track: String,
    #[serde(default)]
    active_track: Option<String>,
    required: i64,
    achievement_progress: Vec<(String, u32)>,
    /// The source mission tool used on the object.
    #[serde(default)]
    tool: Option<u16>,
}

#[derive(Default)]
struct Table {
    bindings: Vec<NativeBinding>,
    active_tracks: Vec<&'static str>,
    tools: Vec<Option<u16>>,
}

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/shared-world-progress.json",
    HIVE_TASKS: usize = hive_tasks,
    pub HATCHLINGS_TRACK: str = hatchlings_track,
    // Reserved transition namespace for an explicit, once-per-save reset profile.
    pub SAVE_EVENT_RESTART_PREFIX: str = save_event_restart_prefix,
    // Private daily quest scope. It never activates a physical World change.
    pub PERSONAL_SERVER_SAVE_SCOPE: str = personal_server_save_scope,
    pub HIVE_QUEST: str = hive_quest,
    pub DEEPLING_QUEST: str = deepling_quest,
    pub HIVE_OBJECTIVE_PREFIX: str = hive_objective_prefix,
    pub FLUID_TRACK: str = fluid_track,
    QUEST_DOT: str = quest_dot,
    QUEST_SLASH: str = quest_slash,
    KOLLOS_KILL: str = kollos_kill,
    HATCHLINGS: str = hatchlings,
    FLUID: str = fluid,
    CANONICAL: str = canonical,
    KOLLOS: str = kollos,
    HIVE_CHANGE: str = hive_change,
    HATCHLING_ITEM: str = hatchling_item,
    EMPTY_FLUID: str = empty_fluid,
    FULL_FLUID: str = full_fluid,
    ACCEPT_PREFIX: str = accept_prefix,
    HATCHLING_POSITION: position = hatchling_position,
    FLUID_POSITION: position = fluid_position,
    HATCHLING_APPEARANCE: u16 = hatchling_appearance,
    FLUID_APPEARANCE: u16 = fluid_appearance,
    HATCHLING_COUNT: i64 = hatchling_count,
    ACCESS_COST: i64 = access_cost,
    TOOL_COUNT: u16 = tool_count,
    CHITIN_TASK: u8 = chitin_task,
    KOLLOS_TASK: usize = kollos_task,
    FLUID_TASK: u8 = fluid_task,
);

const _: () = {
    assert!(HIVE_TASKS <= u8::MAX as usize);
    assert!((CHITIN_TASK as usize) < HIVE_TASKS && (FLUID_TASK as usize) < HIVE_TASKS);
    assert!(KOLLOS_TASK < HIVE_TASKS && CHITIN_TASK != FLUID_TASK);
    assert!(KOLLOS_TASK != CHITIN_TASK as usize && KOLLOS_TASK != FLUID_TASK as usize);
    assert!(HATCHLING_COUNT > 0 && ACCESS_COST > 0);
};

// The rows live as long as the process: each text is kept once.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn parse(documents: &[(&str, &str)]) -> Result<Table, String> {
    let mut table = Table::default();
    let mut keys = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        let index = table.bindings.len();
        let task = match row.action {
            SharedAction::HiveTask(task) => Some(usize::from(task)),
            _ => None,
        };
        let expected = (index < HIVE_TASKS).then_some(index);
        if task != expected
            || row.active_track.is_some() != task.is_some()
            || !keys.insert(row.key.clone())
        {
            return Err(format!("{name}: invalid shared progress row {}", row.key));
        }
        let achievements: Vec<_> = row
            .achievement_progress
            .into_iter()
            .map(|(key, progress)| (leak(key), progress))
            .collect();
        table.bindings.push(NativeBinding {
            key: leak(row.key),
            action: row.action,
            position: row.position,
            appearance: row.appearance,
            track: leak(row.track),
            required: row.required,
            achievement_progress: Box::leak(achievements.into_boxed_slice()),
        });
        table.active_tracks.extend(row.active_track.map(leak));
        table.tools.push(row.tool);
    }
    if table.active_tracks.len() != HIVE_TASKS {
        return Err("shared progress: missing Hive tasks".into());
    }
    Ok(table)
}

static TABLE: LazyLock<Result<Table, String>> = LazyLock::new(|| parse(R4_SHARED_PROGRESS));

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(super) fn check() -> Result<(), String> {
    TABLE.as_ref().map(|_| ()).map_err(Clone::clone)
}

/// Geometry/interaction choice only. Source mechanics retain their original units.
/// Hive Kollos progress MUST originate in credited Kollos deaths, not marker USE.
pub static BINDINGS: LazyLock<&'static [NativeBinding]> = LazyLock::new(|| {
    TABLE
        .as_ref()
        .map_or(&[], |table| table.bindings.as_slice())
});

pub fn binding(key: &str) -> Option<&'static NativeBinding> {
    BINDINGS.iter().find(|binding| binding.key == key)
}
/// A completed Hive receipt resets its full objective count for a new personal
/// cycle. Destruction/path receipts retain a zero-valued personal observer;
/// the once-per-source/save World receipt owns their consumption.
/// No client-supplied quantity or unrelated quest change can generate credit.
pub static ACTIVE_TRACKS: LazyLock<&'static [&'static str]> = LazyLock::new(|| {
    TABLE
        .as_ref()
        .map_or(&[], |table| table.active_tracks.as_slice())
});
pub fn accept_key(index: usize) -> String {
    format!("{ACCEPT_PREFIX}{index}")
}
pub fn accepted_task(key: &str) -> Option<u8> {
    (0..HIVE_TASKS as u8).find(|index| key == accept_key(usize::from(*index)))
}
pub fn completed_action(key: &str, changes: &[QuestTrackChange]) -> Option<SharedAction> {
    let binding = binding(key)?;
    let expected = match binding.action {
        SharedAction::HiveTask(_) => (binding.required, 0),
        _ => (0, 0),
    };
    let main = changes
        .iter()
        .filter(|change| change.track == binding.track && (change.before, change.after) == expected)
        .count()
        == 1;
    let compound = binding.action == SharedAction::HiveTask(CHITIN_TASK);
    let hatchlings = changes
        .iter()
        .filter(|change| {
            change.track == HATCHLINGS_TRACK
                && (change.before, change.after) == (HATCHLING_COUNT, 0)
        })
        .count()
        == 1;
    let active = match binding.action {
        SharedAction::HiveTask(task) => {
            changes
                .iter()
                .filter(|change| {
                    change.track == ACTIVE_TRACKS[usize::from(task)]
                        && (change.before, change.after) == (1, 0)
                })
                .count()
                == 1
        }
        _ => true,
    };
    let length = match binding.action {
        SharedAction::HiveTask(CHITIN_TASK) => 4,
        SharedAction::HiveTask(_) => 3,
        _ => 1,
    };
    (main
        && active
        && changes.len() == length
        && (!compound || hatchlings)
        && match binding.action {
            SharedAction::HiveTask(task) => {
                changes
                    .iter()
                    .filter(|change| {
                        change.track == super::hive_access::FAVOUR
                            && change.after.checked_sub(change.before)
                                == Some(super::hive_access::favour_reward(task))
                    })
                    .count()
                    == 1
            }
            _ => true,
        })
    .then_some(binding.action)
}

/// Stable reset declaration key for a canonical quest. The declaration names
/// exactly which owned tracks restart; other persistent tracks remain unchanged.
pub fn save_event_restart_key(quest: &str) -> String {
    let name = quest
        .strip_prefix(QUEST_DOT)
        .or_else(|| quest.strip_prefix(QUEST_SLASH))
        .unwrap_or(quest);
    format!("{SAVE_EVENT_RESTART_PREFIX}{name}")
}

/// Source mission counters cleared together at the first acceptance of a new cycle.
pub fn hive_mission_tracks() -> impl Iterator<Item = &'static str> {
    BINDINGS
        .iter()
        .filter(|binding| matches!(binding.action, SharedAction::HiveTask(_)))
        .map(|binding| binding.track)
        .chain(ACTIVE_TRACKS.iter().copied())
        .chain([HATCHLINGS_TRACK])
}

/// Build the physical receipt delta for first acceptance in a source cycle.
/// The durable owner must independently prove that this is the current cycle's
/// first acceptance. Private balances and timestamps are never part of this plan.
pub fn plan_hive_cycle_acceptance(
    catalogue: &super::QuestStateCatalogue,
    stored: &std::collections::BTreeMap<String, i64>,
    task: u8,
) -> Result<Vec<QuestTrackChange>, super::QuestRefusal> {
    let selected = ACTIVE_TRACKS
        .get(usize::from(task))
        .ok_or(super::QuestRefusal::StageMismatch)?;
    let mut changes = Vec::new();
    for key in hive_mission_tracks() {
        let track = catalogue
            .track(key)
            .ok_or(super::QuestRefusal::StageMismatch)?;
        let before = stored.get(key).copied().unwrap_or(track.initial);
        let after = i64::from(key == *selected);
        if track.quest != HIVE_QUEST
            || track.initial != 0
            || !(track.min..=track.max).contains(&before)
            || !(track.min..=track.max).contains(&after)
        {
            return Err(super::QuestRefusal::OutOfRange);
        }
        if before != after || key == *selected {
            changes.push(QuestTrackChange {
                track: key.into(),
                before,
                after,
            });
        }
    }
    Ok(changes)
}

/// Mission tracks scoped to the counter cycle. Private Favour and scent
/// timestamps remain persistent across cycles.
pub fn counter_progress_track(quest: &str, track: &str) -> bool {
    match quest {
        HIVE_QUEST => hive_mission_tracks().any(|key| key == track),
        DEEPLING_QUEST => BINDINGS.iter().any(|binding| {
            !matches!(binding.action, SharedAction::HiveTask(_)) && binding.track == track
        }),
        _ => false,
    }
}

/// Retain native object, kill, acceptance and completion progress receipts in
/// their counter cycle without classifying private-only purchases as missions.
pub fn records_counter_progress(transition: &super::QuestTransition) -> bool {
    transition
        .effects
        .iter()
        .any(|effect| counter_progress_track(&transition.quest, &effect.track))
}

/// Existing object USE owner supplies real handle, range, position and revision.
/// Tool appearances are source mission tools, retained across a successful action.
pub fn callbacks() -> Vec<super::world_callbacks::Callback> {
    use super::world_callbacks::{Callback, ItemOnTarget, Position, Selector, Storage, Trigger};
    let mut result:Vec<_>=BINDINGS.iter().enumerate().filter(|(index,_)|*index!=KOLLOS_TASK).map(|(index,binding)| {
        let hive=index<HIVE_TASKS;
        let key=if hive {format!("{HIVE_OBJECTIVE_PREFIX}{index}")}else{binding.key.to_owned()};
        let tool=TABLE.as_ref().ok().and_then(|table|table.tools.get(index).copied().flatten());
        Callback {
        step_requirements: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,actor_kind: Default::default(), opening_only: false, requires_world_admission: false, facing: None, state_ops: Vec::new(), world_requirements: Vec::new(),
            key,quest:if hive {HIVE_QUEST}else{DEEPLING_QUEST}.into(),trigger:Trigger::Use,
use_range:1,disguise:None,completes:false,premium_required:false,present:vec![],required_travel:vec![],
            selector:Selector{ target_definition: None, position_aliases: Vec::new(),ordinal:None,native: None,position:Some(Position{x:binding.position.0,y:binding.position.1,floor:binding.position.2}),unique:None,action:None,appearance:Some(binding.appearance)},
            lever:None,reversible:false,passages:vec![],teleport:None,
            storage:{let mut storage=vec![Storage{
        set_if: None,
        add: None,
        read_only: false,increment: false, at_least: false,track:binding.track.into(),minimum:0,maximum:if hive {binding.required-1}else{0},set:if hive {1}else{0},preserve:false}];if hive {storage.push(Storage{add: None, read_only: false, set_if: None, increment: false, at_least: false,track:ACTIVE_TRACKS[index].into(),minimum:1,maximum:1,set:1,preserve:true})}storage},
            minimum_level:None, character_requirements: None,experience: None, world_change: None,monk_reward:None,offerings:vec![],
            item_on_target:tool.map(|tool|ItemOnTarget{source_fluid_subtype:None,on_step: false, ingredients: Vec::new(), target_remove: false,selected_instance:false,alternatives: Vec::new(), reusable: false,item:format!("oteryn:item.tibia.i{tool}"),count:TOOL_COUNT,replacement:Some(format!("oteryn:item.tibia.i{tool}")),target_replacement:None}),
            return_on_failure:false,failure_message:None,success_message:None,native_rule:None,effects:Default::default(),
            sources:vec!["crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/npc/orockle.lua:explicit-native-geometry-and-execution-adaptation; wiki56916@1184992; NOT_DONOR_POSITION".into()],
        }
    }).collect();
    if let Some(mut hatchling) = result
        .iter()
        .find(|callback| callback.key == format!("{HIVE_OBJECTIVE_PREFIX}{CHITIN_TASK}"))
        .cloned()
    {
        hatchling.key = HATCHLINGS.into();
        hatchling.selector.position = Some(Position {
            x: HATCHLING_POSITION.0,
            y: HATCHLING_POSITION.1,
            floor: HATCHLING_POSITION.2,
        });
        hatchling.selector.appearance = Some(HATCHLING_APPEARANCE);
        hatchling.storage[0].track = HATCHLINGS_TRACK.into();
        hatchling.item_on_target = Some(ItemOnTarget {
            source_fluid_subtype: None,
            on_step: false,
            target_remove: false,
            selected_instance: false,
            ingredients: Vec::new(),
            alternatives: Vec::new(),
            reusable: false,

            item: HATCHLING_ITEM.into(),
            count: TOOL_COUNT,
            replacement: Some(HATCHLING_ITEM.into()),
            target_replacement: None,
        });
        result.push(hatchling);
    }
    if let Some(mut fluid) = result
        .iter()
        .find(|callback| callback.key == format!("{HIVE_OBJECTIVE_PREFIX}{FLUID_TASK}"))
        .cloned()
    {
        fluid.key = FLUID.into();
        fluid.selector.position = Some(Position {
            x: FLUID_POSITION.0,
            y: FLUID_POSITION.1,
            floor: FLUID_POSITION.2,
        });
        fluid.selector.appearance = Some(FLUID_APPEARANCE);
        fluid.storage[0] = Storage {
            set_if: None,
            increment: false,
            at_least: false,
            add: None,
            read_only: false,
            track: FLUID_TRACK.into(),
            minimum: 0,
            maximum: 0,
            set: 0,
            preserve: false,
        };
        fluid.item_on_target = Some(ItemOnTarget {
            source_fluid_subtype: None,
            on_step: false,
            target_remove: false,
            selected_instance: false,
            ingredients: Vec::new(),
            alternatives: Vec::new(),
            reusable: false,

            item: EMPTY_FLUID.into(),
            count: TOOL_COUNT,
            replacement: Some(FULL_FLUID.into()),
            target_replacement: None,
        });
        result.push(fluid);
    }
    result
}

/// Existing catalogue, quest receipt and revision owner; no second personal store.
/// Replaces only our own callback transitions after the normal callback extension.
pub fn extend(catalogue: super::QuestStateCatalogue) -> Result<super::QuestStateCatalogue, String> {
    use super::{QuestComparison, QuestEffect, QuestEffectKind, QuestTrack, QuestTransition};
    check()?;
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for (index, binding) in BINDINGS.iter().enumerate() {
        let hive = index < HIVE_TASKS;
        let quest = if hive { HIVE_QUEST } else { DEEPLING_QUEST };
        tracks.insert(
            binding.track.into(),
            QuestTrack {
                key: binding.track.into(),
                quest: quest.into(),
                initial: 0,
                min: 0,
                max: binding.required,
            },
        );
        if hive {
            let objective = if index == KOLLOS_TASK {
                KOLLOS_KILL.into()
            } else {
                format!("{HIVE_OBJECTIVE_PREFIX}{index}")
            };
            transitions.insert(
                objective.clone(),
                QuestTransition {
                    key: objective,
                    quest: quest.into(),
                    effects: vec![QuestEffect {
                        track: binding.track.into(),
                        from: QuestComparison::Between(0, binding.required - 1),
                        effect: QuestEffectKind::Add(1),
                    }],
                    completes: false,
                    experience: None,
                    world_change: None,
                },
            );
            transitions.insert(
                binding.key.into(),
                QuestTransition {
                    key: binding.key.into(),
                    quest: quest.into(),
                    effects: vec![QuestEffect {
                        track: binding.track.into(),
                        from: QuestComparison::Between(binding.required, binding.required),
                        effect: QuestEffectKind::Set(0),
                    }],
                    completes: false,
                    experience: None,
                    world_change: None,
                },
            );
        }
    }
    for (index, active) in ACTIVE_TRACKS.iter().copied().enumerate() {
        tracks.insert(
            active.into(),
            QuestTrack {
                key: active.into(),
                quest: HIVE_QUEST.into(),
                initial: 0,
                min: 0,
                max: 1,
            },
        );
        let key = accept_key(index);
        transitions.insert(
            key.clone(),
            QuestTransition {
                key,
                quest: HIVE_QUEST.into(),
                effects: vec![QuestEffect {
                    track: active.into(),
                    from: QuestComparison::Between(0, 0),
                    effect: QuestEffectKind::Set(1),
                }],
                completes: false,
                experience: None,
                world_change: None,
            },
        );
        if let Some(turnin) = transitions.get_mut(BINDINGS[index].key) {
            turnin.effects.push(QuestEffect {
                track: active.into(),
                from: QuestComparison::Between(1, 1),
                effect: QuestEffectKind::Set(0),
            });
        }
        let objective = if index == KOLLOS_TASK {
            KOLLOS_KILL.into()
        } else {
            format!("{HIVE_OBJECTIVE_PREFIX}{index}")
        };
        if let Some(objective) = transitions.get_mut(&objective) {
            objective.effects.push(QuestEffect {
                track: active.into(),
                from: QuestComparison::Between(1, 1),
                effect: QuestEffectKind::Add(0),
            });
        }
    }
    tracks.insert(
        HATCHLINGS_TRACK.into(),
        QuestTrack {
            key: HATCHLINGS_TRACK.into(),
            quest: HIVE_QUEST.into(),
            initial: 0,
            min: 0,
            max: HATCHLING_COUNT,
        },
    );
    let hatchling_key = HATCHLINGS;
    transitions.insert(
        hatchling_key.into(),
        QuestTransition {
            key: hatchling_key.into(),
            quest: HIVE_QUEST.into(),
            effects: vec![QuestEffect {
                track: HATCHLINGS_TRACK.into(),
                from: QuestComparison::Between(0, HATCHLING_COUNT - 1),
                effect: QuestEffectKind::Add(1),
            }],
            completes: false,
            experience: None,
            world_change: None,
        },
    );
    if let Some(hatchlings) = transitions.get_mut(hatchling_key) {
        hatchlings.effects.push(QuestEffect {
            track: ACTIVE_TRACKS[usize::from(CHITIN_TASK)].into(),
            from: QuestComparison::Between(1, 1),
            effect: QuestEffectKind::Add(0),
        });
    }
    if let Some(chitin) = transitions.get_mut(BINDINGS[usize::from(CHITIN_TASK)].key) {
        chitin.effects.push(QuestEffect {
            track: HATCHLINGS_TRACK.into(),
            from: QuestComparison::Between(HATCHLING_COUNT, HATCHLING_COUNT),
            effect: QuestEffectKind::Set(0),
        });
    }
    tracks.insert(
        FLUID_TRACK.into(),
        QuestTrack {
            key: FLUID_TRACK.into(),
            quest: HIVE_QUEST.into(),
            initial: 0,
            min: 0,
            max: 0,
        },
    );
    for (key, maximum) in [
        (super::hive_access::FAVOUR, i64::MAX),
        (super::hive_access::PURCHASED, i64::MAX),
    ] {
        tracks.insert(
            key.into(),
            QuestTrack {
                key: key.into(),
                quest: HIVE_QUEST.into(),
                initial: 0,
                min: 0,
                max: maximum,
            },
        );
    }
    for (task, binding) in BINDINGS.iter().take(HIVE_TASKS).enumerate() {
        let transition = transitions.get_mut(binding.key).ok_or("Hive turn-in")?;
        transition.effects.push(QuestEffect {
            track: super::hive_access::FAVOUR.into(),
            from: QuestComparison::Any,
            effect: QuestEffectKind::Add(super::hive_access::favour_reward(task as u8)),
        });
    }
    transitions.insert(
        super::hive_access::BUY.into(),
        QuestTransition {
            key: super::hive_access::BUY.into(),
            quest: HIVE_QUEST.into(),
            effects: vec![
                QuestEffect {
                    track: super::hive_access::FAVOUR.into(),
                    from: QuestComparison::Ge(ACCESS_COST),
                    effect: QuestEffectKind::Add(-ACCESS_COST),
                },
                QuestEffect {
                    track: super::hive_access::PURCHASED.into(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::SetNow,
                },
            ],
            completes: false,
            experience: None,
            world_change: None,
        },
    );
    // A completion-only canonical declaration supplies the alias's real pin.
    // Orockle's absent donor mission remains unavailable to fresh ingress.
    let canonical = super::authored_bindings::counter_canonical_quest(HIVE_QUEST)
        .ok_or("missing canonical Hive identity")?;
    if !catalogue.hashes.contains_key(canonical) {
        let key = CANONICAL;
        if transitions
            .insert(
                key.into(),
                QuestTransition {
                    key: key.into(),
                    quest: canonical.into(),
                    effects: vec![],
                    completes: true,
                    experience: None,
                    world_change: Some(HIVE_CHANGE.into()),
                },
            )
            .is_some()
        {
            return Err("duplicate canonical Hive completion declaration".into());
        }
    }
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

/// Native accepted quest-kill producer must own current credited principal/death.
/// This returns a personal objective transition, never a World Task credit.
pub fn kill_objective(creature: &str) -> Option<&'static str> {
    (creature == KOLLOS).then_some(KOLLOS_KILL)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worldchg_shared_native_progress_requires_complete_objective_receipt() {
        for source in BINDINGS.iter() {
            let (before, after) = match source.action {
                SharedAction::HiveTask(_) => (source.required, 0),
                _ => (0, 0),
            };
            let mut changes = vec![QuestTrackChange {
                track: source.track.into(),
                before,
                after,
            }];
            if let SharedAction::HiveTask(task) = source.action {
                changes.push(QuestTrackChange {
                    track: ACTIVE_TRACKS[usize::from(task)].into(),
                    before: 1,
                    after: 0,
                });
            }
            if source.action == SharedAction::HiveTask(2) {
                changes.push(QuestTrackChange {
                    track: HATCHLINGS_TRACK.into(),
                    before: 8,
                    after: 0,
                });
            }
            if let SharedAction::HiveTask(task) = source.action {
                changes.push(QuestTrackChange {
                    track: super::super::hive_access::FAVOUR.into(),
                    before: 0,
                    after: super::super::hive_access::favour_reward(task),
                });
            }
            assert_eq!(completed_action(source.key, &changes), Some(source.action));
            changes[0].before = before - 1;
            assert_eq!(completed_action(source.key, &changes), None);
            changes[0].before = before;
            changes.push(changes[0].clone());
            assert_eq!(completed_action(source.key, &changes), None);
        }
        assert!(binding("oteryn:quest-callback/deeplings-boss-28574").is_none());
        assert!(binding("oteryn:quest-callback/deeplings-crystal").is_none());
    }
}

#[cfg(test)]
mod native_cycle_tests {
    use super::*;
    use crate::quest::mechanic_facts::expected;
    #[test]
    fn qm55_counter_history_includes_native_objectives_and_excludes_private_scent()
    -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = lowered.catalogue();
        for binding in BINDINGS.iter() {
            assert!(records_counter_progress(
                catalogue.transition(binding.key).ok_or("native binding")?
            ));
        }
        for index in 0..6 {
            let objective = if index == 4 {
                expected::HIVE_NATIVE_KOLLOS_KILL.into()
            } else {
                format!("{HIVE_OBJECTIVE_PREFIX}{index}")
            };
            for key in [accept_key(index), objective] {
                assert!(records_counter_progress(
                    catalogue.transition(&key).ok_or("native mission")?
                ));
            }
        }
        assert!(records_counter_progress(
            catalogue
                .transition("oteryn:quest-callback/hive-native-hatchlings")
                .ok_or("compound objective")?
        ));
        assert!(!records_counter_progress(
            catalogue
                .transition(super::super::hive_access::BUY)
                .ok_or("scent purchase")?
        ));
        Ok(())
    }
    #[test]
    fn worldchg_hive_native_objectives_require_full_count_then_npc_resets_cycle()
    -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let mut stored = std::collections::BTreeMap::new();
        for (index, source) in BINDINGS.iter().take(6).enumerate() {
            let turnin = catalogue
                .transition(source.key)
                .ok_or("native Orockle receipt missing")?;
            let objective = if index == 4 {
                expected::HIVE_NATIVE_KOLLOS_KILL.into()
            } else {
                format!("{HIVE_OBJECTIVE_PREFIX}{index}")
            };
            let objective = catalogue
                .transition(&objective)
                .ok_or("native objective missing")?;
            assert!(catalogue.evaluate(turnin, &stored, 0).is_err());
            let accept = catalogue
                .transition(&accept_key(index))
                .ok_or("missionacceptance")?;
            let accepted = catalogue
                .evaluate(accept, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            stored.insert(accepted[0].track.clone(), accepted[0].after);
            for count in 1..=source.required {
                let result = catalogue
                    .evaluate(objective, &stored, 0)
                    .map_err(|e| format!("{e:?}"))?;
                assert_eq!(result[0].after, count);
                stored.insert(source.track.into(), count);
                if count < source.required {
                    assert!(catalogue.evaluate(turnin, &stored, 0).is_err())
                }
            }
            assert!(catalogue.evaluate(objective, &stored, 0).is_err());
            if index == 2 {
                assert!(catalogue.evaluate(turnin, &stored, 0).is_err());
                stored.insert(HATCHLINGS_TRACK.into(), 8);
            }
            let result = catalogue
                .evaluate(turnin, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(completed_action(source.key, &result), Some(source.action));
            let expected: &[(&str, u32)] = if index == 0 {
                &[
                    ("oteryn:achievement/minor_disturbance", 10),
                    ("oteryn:achievement/dazzler", 50),
                    ("oteryn:achievement/hive_blinder", 100),
                ]
            } else {
                &[]
            };
            assert_eq!(
                binding(turnin.key.as_str())
                    .ok_or("loaded turn-in binding")?
                    .achievement_progress,
                expected
            );
            for change in &result {
                stored.insert(change.track.clone(), change.after);
            }
            assert!(catalogue.evaluate(turnin, &stored, 0).is_err());
        }
        Ok(())
    }
}
