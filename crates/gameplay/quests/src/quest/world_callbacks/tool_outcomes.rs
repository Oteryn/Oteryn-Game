//! Materialize mutually exclusive USE callbacks before validating and hashing
//! the catalogue. Each failure keeps the original exact predecessor guards.
use super::{Callback, CallbackEffects, ChanceBand, MagicEffect, PlayerVitals};
use crate::quest::authored_bindings::{BoundQuest, Stage, Trigger};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    item: String,
    callbacks: Vec<String>,
    source: String,
    success: ChanceBand,
    failures: Vec<Failure>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    suffix: String,
    band: ChanceBand,
    consume: bool,
    effect: Option<u16>,
    vitals: Option<PlayerVitals>,
    message: Option<String>,
}

fn policy() -> Result<Policy, String> {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/tool-outcomes/fire-bug.json"
    ))
    .map_err(|e| e.to_string())
}

fn outcomes(success: &mut Callback, policy: &Policy) -> Result<Vec<Callback>, String> {
    if !success.item_on_target.as_ref().is_some_and(|tool| {
        tool.item == policy.item
            && tool.selected_instance
            && tool.reusable
            && tool.count == 1
            && tool.alternatives.is_empty()
            && tool.ingredients.is_empty()
            && tool.replacement.is_none()
    }) || success.storage.iter().any(|s| {
        s.minimum != s.maximum || s.increment || s.at_least || s.add.is_some() || s.set_if.is_some()
    }) || success.completes
        || success.operation_count() != 0
        || success.item_reward().is_some()
        || success.selector.position.is_none()
    {
        return Err(format!("unsupported tool outcome {}", success.key));
    }
    success.effects.chance_band = Some(policy.success);
    success.sources.push(policy.source.clone());
    let mut failures = Vec::new();
    for failure in &policy.failures {
        let mut row = success.clone();
        row.key.push_str(&failure.suffix);
        for guard in &mut row.storage {
            guard.set = guard.minimum;
        }
        row.success_message = failure.message.clone();
        let tool = row.item_on_target.as_mut().ok_or("missing tool")?;
        tool.target_replacement = None;
        tool.target_remove = false;
        tool.reusable = !failure.consume;
        *row.effects = CallbackEffects::default();
        row.effects.chance_band = Some(failure.band);
        row.effects.vitals = failure.vitals;
        row.effects.magic = failure.effect.map(|effect| MagicEffect {
            position: row.selector.position,
            effect,
        });
        failures.push(row);
    }
    if !(1..=policy.success.of).all(|roll| {
        std::iter::once(policy.success)
            .chain(policy.failures.iter().map(|f| f.band))
            .filter(|band| band.of == policy.success.of && band.contains(roll))
            .count()
            == 1
    }) {
        return Err("overlapping or incomplete tool outcomes".into());
    }
    Ok(failures)
}

pub(in crate::quest) fn expand(quest: &mut BoundQuest) -> Result<(), String> {
    let policy = policy()?;
    let mut stages = Vec::new();
    for mut stage in std::mem::take(&mut quest.stages) {
        if let Trigger::MapUse { callback } = &mut stage.trigger
            && policy.callbacks.contains(&callback.key)
        {
            for row in outcomes(callback, &policy)? {
                stages.push(Stage {
                    key: row.key.clone(),
                    completes: false,
                    trigger: Trigger::MapUse {
                        callback: Box::new(row),
                    },
                });
            }
        }
        stages.push(stage);
    }
    quest.stages = stages;
    Ok(())
}

/// World-only outcomes have no quest tracks. Accept exactly the embedded
/// operations, with selected-item custody and a USE receipt in the writer.
pub(super) fn shared() -> Result<&'static [Callback], String> {
    static ROWS: std::sync::OnceLock<Result<Vec<Callback>, String>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        let mut success: Callback = serde_json::from_str(include_str!(
            "../../../../../../content/quests/tool-outcomes/mine-web.json"
        ))
        .map_err(|e| e.to_string())?;
        let mut rows = outcomes(&mut success, &policy()?)?;
        rows.push(success);
        Ok(rows)
    })
    .as_ref()
    .map(Vec::as_slice)
    .map_err(Clone::clone)
}

pub fn registered_callback(callback: &Callback) -> bool {
    callback.storage.is_empty()
        && callback.effects.chance_band.is_some()
        && shared().is_ok_and(|rows| rows.contains(callback))
}

pub fn registered_transition(transition: &super::QuestTransition) -> bool {
    transition.effects.is_empty()
        && shared().is_ok_and(|rows| {
            rows.iter().any(|row| {
                row.key == transition.key
                    && super::primary_transition(row).is_ok_and(|expected| expected == *transition)
            })
        })
}
