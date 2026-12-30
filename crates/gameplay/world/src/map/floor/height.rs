//! Crystal 201189f8 src/game/game.cpp:1767-1800. Try a vertical
//! adjustment before resolving the destination's floor change or teleport.
use super::*;
use crate::content::npc_catalogue::walk_terrain::has_height;

fn high_enough(cells: &NativeEntryMovementCells, blockers: &dyn CellBlocker, cell: Cell) -> bool {
    let Some(at) = pos(cell.0, cell.1, cell.2) else {
        return false;
    };
    let Some(map) = bundle_map(cells) else {
        return false;
    };
    let Ok(Some(tile)) = crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), at)
    else {
        return false;
    };
    let fixed = tile
        .entries
        .iter()
        .filter(|entry| has_height(u32::from(entry.facts.appearance_id)) == Some(true))
        .take(3)
        .count();
    fixed + blockers.ground_height(at) >= 3
}

pub(super) fn entry_floor(
    cells: &NativeEntryMovementCells,
    table: &FloorTable,
    origin: MovementLocalPosition,
    direction: CardinalStep,
    closed: &dyn CellBlocker,
    pz_blocked: bool,
    ground: &impl Fn(Cell) -> Ground,
) -> i32 {
    let z = i32::from(origin.floor);
    if direction.is_diagonal() {
        return z;
    }
    let (dx, dy) = direction.delta();
    let (x, y) = (origin.x + dx, origin.y + dy);
    let upper = (x, y, z - 1);
    let lower = (x, y, z + 1);
    let landable = landable_of(cells, pz_blocked, closed);
    if z > 0
        && z != 8
        && ground((origin.x, origin.y, z - 1)) == Ground::Absent
        && ground(upper) == Ground::Walkable
        && live_floor_mask(cells, table, upper) == 0
        && landable(upper)
        && high_enough(cells, closed, (origin.x, origin.y, z))
    {
        return z - 1;
    }
    if z < 15
        && z != 7
        && ground((x, y, z)) == Ground::Absent
        && ground(lower) == Ground::Walkable
        && landable(lower)
        && high_enough(cells, closed, lower)
    {
        return z + 1;
    }
    z
}

/// Only a ledge can require a Ground read. Include all four directions here
/// because the movement owner resolves steering later in the turn.
pub fn near_ledge(cells: &NativeEntryMovementCells, at: MovementLocalPosition) -> bool {
    let ground = ground_of(cells);
    let z = i32::from(at.floor);
    let above = z > 0 && z != 8 && ground((at.x, at.y, z - 1)) == Ground::Absent;
    [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| {
            let (x, y) = (at.x + dx, at.y + dy);
            (above && ground((x, y, z - 1)) == Ground::Walkable)
                || (z != 7
                    && z < 15
                    && ground((x, y, z)) == Ground::Absent
                    && ground((x, y, z + 1)) == Ground::Walkable)
        })
}
