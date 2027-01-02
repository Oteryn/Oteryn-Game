//! M33: one physical STEP selector may serve provably disjoint phases. A phase may write its
//! own stage: the first entry of the Demon Oak grave opens the stage that later entries only
//! read (Crystal data-global/scripts/quests/demon_oak/movements_entrance.lua:22-40).
//! Feaster chosen recipe s2/s6; retained questpc7 route at 2caf66704f73,
//! content/quests/questpc7-world-callbacks.json, programme 0 versus 5.
use super::{ActorKind, Callback, Storage, Trigger};
use crate::quest::QuestStateCatalogue;
use std::collections::BTreeMap;

crate::quest::native_facts::objects::facts!("world-callbacks-phase.json",
    sea_ear_track: &'static str => text,
    sea_ear_item: &'static str => text,
    shells_route: &'static str => text,
    grounds_route: &'static str => text,
    sea_quest: &'static str => text,
    hoard_item: &'static str => text,
    hoard_prefix: &'static str => text,
    reentry_suffix: &'static str => text,
    paid_stage: i64 => i64,
    return_stage: i64 => i64,
    return_maximum: i64 => i64,
);

/// One shrine exit flame has thirteen town phases and the home phase
/// (Crystal movements/teleport/shrine_exit.lua:1-15).
pub const MAX_STEP_PHASES: usize = 16;

pub(super) fn disjoint(a: &Callback, b: &Callback) -> bool {
    a.quest == b.quest
        && a.selector == b.selector
        && a.trigger == b.trigger
        && matches!(a.trigger, Trigger::StepIn | Trigger::StepOut)
        && a.actor_kind == ActorKind::Player
        && b.actor_kind == ActorKind::Player
        && a.storage.iter().any(|left| {
            b.storage.iter().any(|right| {
                left.track == right.track
                    && (left.maximum < right.minimum || right.maximum < left.minimum)
            })
        })
}

/// Select by current Character state, never registry order. The ordinary fenced
/// commit rechecks every guard, so a changed phase cannot execute the old action.
pub fn select_storage_phase<'a>(
    candidates: &[&'a Callback],
    values: &BTreeMap<String, i64>,
    catalogue: &QuestStateCatalogue,
) -> Result<Option<&'a Callback>, String> {
    if candidates.is_empty() || candidates.len() > MAX_STEP_PHASES {
        return Err("phase candidate bound".into());
    }
    for (index, left) in candidates.iter().enumerate() {
        if candidates[index + 1..]
            .iter()
            .any(|right| !disjoint(left, right))
        {
            return Err("overlapping physical callback phases".into());
        }
    }
    let mut selected = None;
    for callback in candidates {
        let eligible = callback.storage.iter().all(|guard| {
            values
                .get(&guard.track)
                .or_else(|| values.get(legacy_read_track(guard)?))
                .copied()
                .or_else(|| catalogue.track(&guard.track).map(|track| track.initial))
                .is_some_and(|value| (guard.minimum..=guard.maximum).contains(&value))
        });
        if eligible {
            if selected.is_some() {
                return Err("ambiguous current callback phase".into());
            }
            selected = Some(*callback);
        }
    }
    Ok(selected)
}
pub const SEA_EAR_TRACK: &str = FACTS.sea_ear_track;
pub const SEA_EAR_ITEM: &str = FACTS.sea_ear_item;

/// Whether this stage-19–21 route requires the Sea Ear in current custody.
pub fn sea_ear_route(callback: &Callback) -> Option<bool> {
    match callback.key.as_str() {
        key if key == FACTS.shells_route => Some(false),
        key if key == FACTS.grounds_route => Some(true),
        _ => None,
    }
}

/// A paid hoard and its receipt-backed return share the exact physical source.
pub fn hoard_reentry_pair(left: &Callback, right: &Callback) -> bool {
    let (paid, reentry) = if left.is_read_only() {
        (right, left)
    } else {
        (left, right)
    };
    paid.quest == FACTS.sea_quest
        && paid.quest == reentry.quest
        && paid.selector == reentry.selector
        && paid.trigger == Trigger::Use
        && reentry.trigger == Trigger::Use
        && paid.teleport.is_some()
        && paid.teleport == reentry.teleport
        && paid.requires_world_admission
        && paid.item_on_target.as_ref().is_some_and(|item| {
            item.selected_instance && !item.reusable && item.item == FACTS.hoard_item
        })
        && reentry.is_read_only()
        && reentry.item_on_target.is_none()
        && reentry.key.strip_suffix(FACTS.reentry_suffix) == Some(paid.key.as_str())
        && paid.key.starts_with(FACTS.hoard_prefix)
        && matches!((paid.storage.as_slice(), reentry.storage.as_slice()), ([before], [after])
            if before.track == after.track && before.minimum == FACTS.paid_stage && before.maximum == FACTS.paid_stage
                && before.set == FACTS.return_stage && after.minimum == FACTS.return_stage
                && after.maximum == FACTS.return_maximum)
}

// STEP alternatives share geometry only when their personal phases are disjoint.

pub fn exclusive(left: &Callback, right: &Callback) -> bool {
    if disjoint(left, right) {
        return true;
    }
    let source_trial = left.trigger == Trigger::Use
        && left.item_on_target == right.item_on_target
        && ((left.effects.target_transform.is_some()
            && left.effects.target_transform == right.effects.target_transform)
            || ((left.effects.encounter_deployment.is_some()
                || right.effects.encounter_deployment.is_some()
                || left
                    .item_on_target
                    .as_ref()
                    .is_some_and(|item| item.selected_instance))
                && left.selector.native.is_some()
                && left.requires_world_admission
                && right.requires_world_admission));
    let paired = left.trigger == Trigger::Use
        && left.effects.paired_transform.is_some()
        && left.effects.paired_transform == right.effects.paired_transform;
    let distinct_vocation = left
        .effects
        .base_vocation
        .as_ref()
        .zip(right.effects.base_vocation.as_ref())
        .is_some_and(|(left, right)| left != right);
    let storage_branch = left.trigger == Trigger::Use
        && left.effects.storage_branch
        && right.effects.storage_branch
        && left.item_on_target == right.item_on_target;
    left.actor_kind == ActorKind::Player
        && right.actor_kind == ActorKind::Player
        && (paired
            || storage_branch
            || distinct_vocation
            || source_trial
            || matches!(left.trigger, Trigger::StepIn | Trigger::StepOut))
        && left.trigger == right.trigger
        && left.selector == right.selector
        && left.quest == right.quest
        && (distinct_vocation
            || left.storage.iter().any(|a| {
                (a.preserve || a.read_only || source_trial || paired || storage_branch)
                    && right.storage.iter().any(|b| {
                        (b.preserve || b.read_only || source_trial || paired || storage_branch)
                            && a.track == b.track
                            && (a.maximum < b.minimum || b.maximum < a.minimum)
                    })
            }))
}

pub fn matches(callback: &Callback, tracks: &BTreeMap<String, i64>) -> bool {
    callback
        .storage
        .iter()
        .filter(|guard| guard.preserve || guard.read_only)
        .all(|guard| {
            tracks
                .get(&guard.track)
                .or_else(|| tracks.get(legacy_read_track(guard)?))
                .is_some_and(|value| (guard.minimum..=guard.maximum).contains(value))
        })
}

/// The roof portal reads the same imported Barbarian Test storage as citizenship.
pub fn legacy_read_track(guard: &Storage) -> Option<&'static str> {
    use crate::quest::barbarian_mead;
    (guard.read_only && guard.track == barbarian_mead::TRACKS[0])
        .then_some(barbarian_mead::LEGACY_QUESTLINE)
}

/// Retained chosen-programme witness produced by questpc7's authoring tool at2caf6670.
/// This is a historical source snapshot, not a claim about the moving definition shard.
pub(super) fn authored_source(callback: &Callback, source: &str) -> bool {
    callback.quest == super::FACTS.feaster_quest
        && super::FACTS
            .feaster_entries
            .contains(&callback.key.as_str())
        && source
            == "canonical:content/quests/definitions/quests-00100-00199.json:1#/records/41/definition:sha256:57af470e521006a832fbc046639ee4a5a5a455b2c6552335afff0a0131783f2c"
}
