//! SV15 command owner. The client requests transitions; only the current carrier's
//! committed lethal projection can open the next pit. Commands take the spell
//! lane before the gate. Polls use a short gate check after reading durable state.

use crate::durability::arena_match::donor;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};

pub fn position(point: (i32, i32, i16)) -> MovementLocalPosition {
    MovementLocalPosition {
        x: point.0,
        y: point.1,
        floor: point.2,
    }
}

pub fn walkable(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    use crate::content::CollisionClass;
    use crate::content::LogicalCell;
    let cell = LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    };
    let cells = owner.movement_cells();
    cells.scope().generation_digest == runtime.content_pin().server_artifact_digest()
        && cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
        && (at != position(donor::KICK)
            || owner
                .bundle_map()
                .is_none_or(|map| bundle_landing_clear(owner, runtime, map, at)))
        && owner
            .door
            .try_lock()
            .is_ok_and(|doors| !doors.blocking_cells().contains(&cell))
}

pub fn bundle_landing_clear(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    at: MovementLocalPosition,
) -> bool {
    use crate::map::overlay::TilePos;
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
        return false;
    }
    let (Ok(x), Ok(y), Some(floor)) = (
        u16::try_from(at.x),
        u16::try_from(at.y),
        i8::try_from(at.floor).ok().and_then(i8::checked_neg),
    ) else {
        return false;
    };
    // Movement callback items sit above the bundle's collision index.
    map.facts
        .movement_items(TilePos { x, y, floor })
        .iter()
        .all(|entry| {
            let MapDefinition::Item(reference) = entry.facts.definition else {
                return false;
            };
            let policy = oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(runtime, owner.active_generation)
                .and_then(|index| index.definition_at(reference))
                .and_then(|(key, revision)| {
                    owner
                        .active_generation?
                        .native_gameplay()?
                        .item_policy(key, revision)
                });
            policy.is_some_and(|policy| policy.record().attributes.blocks_movement == Some(false))
        })
}
