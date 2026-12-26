//! Core part of `gameplay_transport::quest_callbacks::startup_transforms`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleMap;
use super::Callback;
use super::TilePos;
use super::tile;
use crate::map::view::EntryFacts;
use crate::map::view::MapFacts;
use crate::map::view::placement_key;

pub(super) fn matches_active(map: &BundleMap, callback: &Callback, key: u64) -> bool {
    let Some(rule) = callback.effects.startup_transform else {
        return false;
    };
    source(map, callback).is_some_and(|(_, source, entry)| {
        source == key && entry.appearance_id == rule.active && map.facts.timed_base_item_active(key)
    })
}

pub fn source(map: &BundleMap, callback: &Callback) -> Option<(TilePos, u64, EntryFacts)> {
    let binding = callback.selector.native.as_ref()?;
    let pos = tile(binding.position);
    let key = placement_key(pos, binding.ordinal)?;
    let stack = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (&id, _) = stack
        .ids()
        .iter()
        .zip(stack.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(binding.ordinal))?;
    if !map
        .facts
        .quest_callback_native_object(key, id, binding.appearance)
    {
        return None;
    }
    Some((pos, key, map.facts.base_entry(pos, binding.ordinal, id)?))
}
