//! Read all source cells under the Channel owner; publish the selected branch atomically.

use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::children_puzzle as puzzle;
use oteryn_gameplay_quests::quest::column_puzzle::BOARD;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;

mod columns;

type Cell = (u64, u64, EntryFacts);
pub type Cells = [Cell; 4];

pub fn read(map: &BundleMap) -> Option<Cells> {
    read_cells(map, puzzle::CELLS.into_iter().zip(puzzle::PAIRS).map(Some))?
        .try_into()
        .ok()
}

fn read_cells(
    map: &BundleMap,
    positions: impl Iterator<Item = Option<(Position, [u16; 2])>>,
) -> Option<Vec<Cell>> {
    let mut cells = Vec::new();
    for entry in positions {
        let (position, pair) = entry?;
        let position = tile(position);
        if map.facts.house_tile(position) {
            return None;
        }
        let base = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)?;
        let mut candidates = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .enumerate()
            .filter_map(|(ordinal, (id, _))| {
                let ordinal = u8::try_from(ordinal).ok()?;
                let key = placement_key(position, ordinal)?;
                let facts = map.facts.base_entry(position, ordinal, *id)?;
                (!map.facts.base_hidden(key)
                    && !facts.pickupable
                    && pair.contains(&facts.appearance_id))
                .then_some((key, map.facts.object_revision(key), facts))
            });
        let cell = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        cells.push(cell);
    }
    Some(cells)
}

pub fn matches(map: &BundleMap, callback: &Callback) -> bool {
    if let Some((index, solved)) = BOARD.binding(&callback.key) {
        return columns::plan(map, index).is_ok_and(|p| p.solved == solved);
    }
    let Some((index, solved)) = puzzle::binding(&callback.key) else {
        return true;
    };
    read(map)
        .and_then(|cells| puzzle::toggle(index, cells.map(|(_, _, facts)| facts.appearance_id)))
        .is_some_and(|after| (after == puzzle::SOLVED) == solved)
}

pub fn prepare(
    map: &BundleMap,
    callback: &Callback,
    projection: Option<QuestCallbackProjection>,
) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
    if let Some((index, solved)) = BOARD.binding(&callback.key) {
        let plan = columns::plan(map, index)?;
        if plan.solved != solved {
            return Err(UseDisposition::StaleState);
        }
        return project(map, projection, plan.cells, plan.after);
    }
    let Some((index, solved)) = puzzle::binding(&callback.key) else {
        return Ok(projection);
    };
    let cells = read(map).ok_or(UseDisposition::Rejected)?;
    let after = puzzle::toggle(index, cells.map(|(_, _, facts)| facts.appearance_id))
        .ok_or(UseDisposition::Rejected)?;
    if (after == puzzle::SOLVED) != solved {
        return Err(UseDisposition::StaleState);
    }
    project(map, projection, cells, after)
}

fn project(
    map: &BundleMap,
    projection: Option<QuestCallbackProjection>,
    cells: impl IntoIterator<Item = Cell>,
    after: impl IntoIterator<Item = u16>,
) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
    let reset = match projection {
        Some(QuestCallbackProjection::TimedTransform { due, restore }) => Some((due, restore)),
        None => None,
        _ => return Err(UseDisposition::Rejected),
    };
    let mut entries = Vec::new();
    for ((key, revision, before), appearance) in cells.into_iter().zip(after) {
        let replacement = if before.appearance_id == appearance {
            None
        } else {
            Some(
                map.facts
                    .quest_callback_replacement(key, appearance)
                    .filter(|facts| !facts.pickupable)
                    .ok_or(UseDisposition::Rejected)?,
            )
        };
        entries.push((key, revision, replacement));
    }
    Ok(Some(QuestCallbackProjection::ReadsetTransforms {
        entries,
        reset,
    }))
}
