//! An applied Phosphorus curse produces a temporary native cleansing surface.

use super::*;
use crate::content::CollisionClass;
use crate::content::LogicalCell;
use crate::content::NativeEntryMovementCells;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::EntryFacts;
use crate::map::view::MapFacts;

const APPEARANCE: u16 = 54636;

const LIFETIME_US: u64 = 20_000_000;

pub fn cures_phosphorus(entries: &[(u64, EntryFacts)]) -> bool {
    entries.iter().any(|(key, facts)| {
        matches!(*key >> 62, 2)
            && facts.appearance_id == APPEARANCE
            && facts.bound
            && !facts.pickupable
    })
}

pub fn project(
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    world: &BundleMap,
    target: ExactActorRef,
    now: u64,
) -> bool {
    if world.overlay.runtime_scope() != runtime.binding().runtime_scope() {
        return false;
    }
    let Ok(at) = runtime.read_actor_position(target) else {
        return false;
    };
    let Some(expiry) = now.checked_add(LIFETIME_US) else {
        return false;
    };
    let at = at.position();
    // Crystal items.xml:90263–90266 gives the field's native sprite and lifetime.
    // The current Global fight requires a reachable cell away from the cursed actor.
    // The published source does not specify which open adjacent cell is chosen.
    for (dx, dy) in [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
        (1, -1),
    ] {
        let adjacent = MovementLocalPosition {
            x: at.x + dx,
            y: at.y + dy,
            floor: at.floor,
        };
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: adjacent.x,
                y: adjacent.y,
                z: i32::from(adjacent.floor),
            },
        ) != Ok(CollisionClass::Walkable)
            || !runtime.native_summon_cell_free(adjacent)
        {
            continue;
        }
        let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(adjacent.x),
            u16::try_from(adjacent.y),
            i8::try_from(adjacent.floor).ok().and_then(i8::checked_neg),
        ) else {
            continue;
        };
        let pos = TilePos { x, y, floor };
        if world
            .facts
            .quest_callback_blocked(world.overlay.base(), pos, false)
        {
            continue;
        }
        if world
            .facts
            .movement_items(pos)
            .into_iter()
            .any(|entry| entry.facts.appearance_id == APPEARANCE)
        {
            return false;
        }
        return world
            .facts
            .create_timed_movement_item(pos, APPEARANCE, expiry);
    }
    false
}
