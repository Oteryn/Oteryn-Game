//! Core part of `gameplay_transport::depot`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

pub const LOCKER_REACH: i32 = 1;

/// The nearest visible authored locker, with deterministic position/ordinal tie-breaking.
pub fn locker(at: &super::bundle_map_position::BundleMapPosition<'_>) -> Option<u16> {
    locker_in(&at.map.overlay, &at.map.facts, at.at, LOCKER_REACH)
}

pub fn locker_within(map: &BundleMap, center: ActorPosition, radius: i32) -> Option<u16> {
    locker_in(&map.overlay, &map.facts, center, radius)
}

pub fn locker_in(
    overlay: &crate::map::overlay::ChannelOverlay,
    facts: &crate::map::facts::BundleFacts,
    center: ActorPosition,
    radius: i32,
) -> Option<u16> {
    let mut found = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let pos = TilePos {
                x: match center.x.checked_add(dx).and_then(|x| u16::try_from(x).ok()) {
                    Some(x) => x,
                    None => continue,
                },
                y: match center.y.checked_add(dy).and_then(|y| u16::try_from(y).ok()) {
                    Some(y) => y,
                    None => continue,
                },
                floor: i8::try_from(center.floor).ok()?,
            };
            let Some(tile) = overlay.base().tile(pos.x, pos.y, pos.floor) else {
                continue;
            };
            let tile_overlay = overlay.tile(pos);
            for (ordinal, _) in tile
                .depths()
                .iter()
                .filter(|depth| **depth == 0)
                .enumerate()
            {
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                if tile_overlay
                    .as_ref()
                    .is_some_and(|overlay| overlay.is_hidden(ordinal))
                {
                    continue;
                }
                if let Some(town) = facts.depot_at(pos, ordinal) {
                    found.push((dx.abs().max(dy.abs()), pos.x, pos.y, ordinal, town));
                }
            }
        }
    }
    found.sort_unstable();
    found.first().map(|entry| entry.4)
}
