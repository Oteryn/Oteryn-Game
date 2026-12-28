//! M07: prepare exact remote snapshots before any durable input reservation.

use crate::map::boot::BundleMap;
use crate::map::facts::{QuestCallbackProjection, QuestTimedPassage};
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Crystal 201189f8 actions_lions_rock.lua:13-79 handles an already-lit
// pagoda without consuming its offering or advancing personal state.
pub fn lion_busy_source(callback: &Callback) -> Option<Position> {
    let (source, ordinal, appearance, pagoda, item) = match callback.key.as_str() {
        key if key == PAGODAS.lion_strength => (
            PAGODAS.strength_source,
            PAGODAS.strength_ordinal,
            PAGODAS.strength_appearance,
            PAGODAS.strength_target,
            PAGODAS.strength_item,
        ),
        key if key == PAGODAS.lion_beauty => (
            PAGODAS.beauty_source,
            PAGODAS.beauty_ordinal,
            PAGODAS.beauty_appearance,
            PAGODAS.beauty_target,
            PAGODAS.beauty_item,
        ),
        key if key == PAGODAS.lion_tears => (
            PAGODAS.tears_source,
            PAGODAS.tears_ordinal,
            PAGODAS.tears_appearance,
            PAGODAS.tears_target,
            PAGODAS.tears_item,
        ),
        _ => return None,
    };
    let source = Position {
        x: source.0,
        y: source.1,
        floor: PAGODAS.floor,
    };
    let pagoda = Position {
        x: pagoda.0,
        y: pagoda.1,
        floor: PAGODAS.floor,
    };
    let [requirement] = callback.world_requirements.as_slice() else {
        return None;
    };
    let [passage] = callback.passages.as_slice() else {
        return None;
    };
    let tool = callback.item_on_target.as_ref()?;
    let native = callback.selector.native.as_ref()?;
    (callback.trigger == Trigger::Use
        && callback.actor_kind == world_callbacks::ActorKind::Player
        && callback.requires_world_admission
        && callback.lever.is_none()
        && !callback.reversible
        && callback.selector.position == Some(source)
        && callback.selector.appearance == Some(appearance)
        && callback.selector.unique.is_none()
        && callback.selector.action.is_none()
        && native.position == source
        && native.ordinal == ordinal
        && native.appearance == appearance
        && requirement.position == pagoda
        && requirement.appearance == PAGODAS.unlit
        && requirement.ground.is_none()
        && requirement.ground_stack.is_none()
        && passage.position == pagoda
        && passage.appearance == PAGODAS.unlit
        && passage.replacement == Some(PAGODAS.lit)
        && !passage.if_present
        && passage.replacement_passable.is_none()
        && passage.create_on_close.is_none()
        && !passage.require_state
        && callback.effects.passages_reset_after_ms == Some(PAGODAS.reset_ms)
        && tool.item == item
        && tool.count == 1
        && tool.alternatives.is_empty()
        && tool.replacement.is_none()
        && tool.target_replacement.is_none()
        && tool.source_fluid_subtype.is_none()
        && !tool.target_remove
        && !tool.reusable
        && !tool.on_step
        && !tool.selected_instance
        && tool.ingredients.is_empty())
    .then_some(pagoda)
}

/// Prove the one exact source-supported busy variant. Unknown/missing/hidden,
/// House or pickupable remote entries never authorize this no-effect result.
pub fn lion_is_busy(map: &BundleMap, callback: &Callback) -> bool {
    let Some(position) = lion_busy_source(callback) else {
        return false;
    };
    let position = tile(position);
    let Some(key) = placement_key(position, 1) else {
        return false;
    };
    !map.facts.house_tile(position)
        && !map.facts.base_hidden(key)
        && map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .and_then(|base| {
                base.ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .nth(1)
                    .and_then(|(id, _)| map.facts.base_entry(position, 1, *id))
            })
            .is_some_and(|entry| !entry.pickupable && entry.appearance_id == PAGODAS.lit)
}

pub fn prepare(
    map: &BundleMap,
    callback: &Callback,
    source: (u64, u64),
    now: u64,
    projection: Option<QuestCallbackProjection>,
    passages: &mut Vec<u64>,
    replacements: &mut Vec<(u64, EntryFacts, bool)>,
) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
    let Some(delay) = callback.effects.passages_reset_after_ms else {
        return Ok(projection);
    };
    let due = now
        .checked_add(u64::from(delay) * 1_000)
        .ok_or(UseDisposition::Exhausted)?;
    let manual_return = callback.chayenne_timed_lever();
    let source_timer = match projection {
        Some(QuestCallbackProjection::TimedTransform { due, restore }) => {
            // The Realm deadline gates another opening. Only a USE returns its switch.
            Some((due, (!manual_return).then_some(restore)))
        }
        None => None,
        _ => return Err(UseDisposition::Rejected),
    };
    let mut entries = Vec::new();
    for (key, after, passable) in passages.iter().map(|key| (*key, None, false)).chain(
        replacements
            .iter()
            .map(|(key, after, passable)| (*key, Some(*after), *passable)),
    ) {
        let (position, ordinal) =
            crate::map::view::placement_of(key).ok_or(UseDisposition::Rejected)?;
        let tile = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or(UseDisposition::Rejected)?;
        let id = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))
            .map(|(id, _)| *id)
            .ok_or(UseDisposition::Rejected)?;
        let before = map
            .facts
            .base_entry(position, ordinal, id)
            .ok_or(UseDisposition::Rejected)?;
        entries.push(QuestTimedPassage {
            key,
            expected_revision: map.facts.object_revision(key),
            before,
            after,
            passable,
        });
    }
    if entries.is_empty() && !manual_return {
        // Source loops do not create objects whose conditional lookup found nothing.
        return Ok(projection);
    }
    let projection = QuestCallbackProjection::TimedPassages {
        due,
        entries,
        source_timer,
    };
    if !map
        .facts
        .quest_timed_passages_ready(source.0, source.1, &projection)
    {
        return Err(UseDisposition::Rejected);
    }
    passages.clear();
    replacements.clear();
    Ok(Some(projection))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pagodas<'a> {
    pub lion_strength: &'a str,
    pub lion_beauty: &'a str,
    pub lion_tears: &'a str,
    pub strength_item: &'a str,
    pub beauty_item: &'a str,
    pub tears_item: &'a str,
    pub strength_source: (u16, u16),
    pub strength_target: (u16, u16),
    pub beauty_source: (u16, u16),
    pub beauty_target: (u16, u16),
    pub tears_source: (u16, u16),
    pub tears_target: (u16, u16),
    pub strength_ordinal: u8,
    pub strength_appearance: u16,
    pub beauty_ordinal: u8,
    pub beauty_appearance: u16,
    pub tears_ordinal: u8,
    pub tears_appearance: u16,
    pub unlit: u16,
    pub lit: u16,
    pub reset_ms: u32,
    pub floor: i8,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PAGODAS: std::sync::LazyLock<Pagodas<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/lion-pagodas.json"
    ))
    .expect("invalid lion-pagodas content")
});

#[test]
pub fn loads_pagodas() {
    assert!(PAGODAS.unlit != PAGODAS.lit);
}
