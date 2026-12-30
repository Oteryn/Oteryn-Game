//! A pair of controls shares a passage, while each lever retains its own form.
//! Prepare the portal with the same map revision as the pillar changes.
use crate::map::{
    boot::BundleMap,
    view::{EntryFacts, MapFacts, placement_key},
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub(super) fn hidden(map: &BundleMap, callback: &Callback) -> Option<bool> {
    let first = callback.passages.first()?;
    let at = tile(first.position);
    let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
    let mut keys = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, d)| **d == 0)
        .enumerate()
        .filter_map(|(i, (id, _))| {
            let ordinal = u8::try_from(i).ok()?;
            (map.facts.quest_callback_base_appearance(at, ordinal, *id)? == first.appearance)
                .then(|| placement_key(at, ordinal))
                .flatten()
        });
    let key = keys.next()?;
    keys.next().is_none().then(|| map.facts.base_hidden(key))
}

pub(super) fn portal(
    map: &BundleMap,
    exit: &Callback,
    opening: bool,
) -> Option<(u64, EntryFacts, bool)> {
    let source = exit.selector.native.as_ref()?;
    let at = tile(source.position);
    let key = placement_key(at, source.ordinal)?;
    let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
    let (id, _) = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, d)| **d == 0)
        .nth(usize::from(source.ordinal))?;
    if !map
        .facts
        .quest_callback_native_object(key, *id, source.appearance)
        || !exit.has_ground_stack_requirements()
    {
        return None;
    }
    let appearance = if opening {
        exit.effects.requires_form?
    } else {
        source.appearance
    };
    Some((
        key,
        map.facts.quest_callback_replacement(key, appearance)?,
        true,
    ))
}
