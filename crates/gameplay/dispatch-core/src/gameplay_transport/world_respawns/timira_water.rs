//! Core part of `gameplay_transport::world_respawns::timira_water`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::SHORE;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::ShoreUse;
pub use oteryn_gameplay_quests::quest::world_callbacks::timira_water::matches_source;
use oteryn_gameplay_quests::quest::world_callbacks::timira_water::shore_use;

pub(in crate::gameplay_transport) fn matches_shore(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<bool> {
    use crate::map::view::MapFacts;
    let action = shore_use(callback)?;
    let Some((at, ordinal)) = crate::map::view::placement_of(key) else {
        return Some(false);
    };
    if at.floor != -10
        || !(33777..=33801).contains(&at.x)
        || !(32673..=32700).contains(&at.y)
        || map.facts.base_hidden(key)
        || map.facts.house_tile(at)
    {
        return Some(false);
    }
    let appearance = map
        .overlay
        .base()
        .tile(at.x, at.y, at.floor)
        .and_then(|tile| {
            tile.ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
        })
        .and_then(|(id, _)| map.facts.base_entry(at, ordinal, *id))
        .map(|facts| facts.appearance_id);
    Some(appearance.is_some_and(|appearance| match action {
        ShoreUse::Fill { .. } => ordinal == 1 && SHORE.contains(&(at.x, at.y, appearance)),
        ShoreUse::Empty => appearance != 39269,
    }))
}
