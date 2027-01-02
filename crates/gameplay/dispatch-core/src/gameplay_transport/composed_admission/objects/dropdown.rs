//! Core part of `gameplay_transport::composed_admission::objects::dropdown`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::gameplay_transport::world_map::MapHandleTarget;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::map::view::EntrySource;
use crate::map::view::MapFacts;
use crate::map::view::compose_tile;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

pub fn sewer(
    map: &crate::map::boot::BundleMap,
    generation: [u8; 32],
    epoch: u64,
    object: Option<&WorldObjectTarget>,
    item: Option<ItemKey>,
) -> Option<TilePos> {
    let facts = map.facts.pinned();
    let source = MapViewSource {
        overlay: &map.overlay,
        facts: &facts,
        content_generation: generation,
        reset_epoch: epoch,
    };
    let target = if let Some(object) = object {
        let target = crate::gameplay_transport::world_map::resolve_map_target(
            &source,
            object,
            |_| None::<()>,
        )
        .ok()?;
        MapHandleTarget::Base {
            pos: target.pos,
            ordinal: target.ordinal,
            placement_key: target.placement_key,
        }
    } else {
        crate::gameplay_transport::world_map::resolve_map_handle(&source, item?).ok()?
    };
    let pos = match target {
        MapHandleTarget::Base { pos, .. } | MapHandleTarget::Added { pos, .. } => pos,
        MapHandleTarget::Ground { .. } => return None,
    };
    if facts.house_tile(pos) {
        return None;
    }
    compose_tile(&map.overlay, &facts, pos)
        .ok()??
        .entries
        .iter()
        .any(|entry| {
            entry.facts.appearance_id == 435
                && match (target, entry.source) {
                    (
                        MapHandleTarget::Base {
                            placement_key: wanted,
                            ..
                        },
                        EntrySource::Base { placement_key, .. },
                    ) => wanted == placement_key,
                    (MapHandleTarget::Added { id, .. }, EntrySource::Added(actual)) => {
                        id == actual.get()
                    }
                    _ => false,
                }
        })
        .then_some(pos)
}
