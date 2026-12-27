//! Movement part of `gameplay_transport::last_position::admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::position_of;
use crate::durability::character_last_position::FinalLastPosition;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, FirstEntryPosition, GameSessionId, MovementLocalPosition,
    WorldId,
};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{
    AdmissionPosition, cell_of, house_cell_rule,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::respawn_cell;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;

/// Whether `placed` records exactly `cell`: the in-session respawn upserts only the cell it
/// places the actor at.
pub fn respawn_cell_recorded(cell: MovementLocalPosition, placed: &FinalLastPosition) -> bool {
    placed.record.cell == cell_of(cell)
}

/// §3.3 "valid": a house tile is invalid until HOUSE-OWN-0 decides entry. A bundle World reads
/// its map facts; any other World reads its qualified house placements, and a cell whose
/// placement is unknown counts as a house tile (fail closed).
pub fn house_cell(
    movement_cells: &crate::content::NativeEntryMovementCells,
    cell: MovementLocalPosition,
) -> bool {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::view::MapFacts;
    let logical = crate::content::LogicalCell {
        x: cell.x,
        y: cell.y,
        z: i32::from(cell.floor),
    };
    if let NativeMovementCollisionIndex::Bundle(index) = movement_cells.index() {
        // The runtime floor is legacy `z` in 0..=15; the native floor is `-z`.
        let tile = i8::try_from(cell.floor)
            .ok()
            .filter(|z| (0..=15).contains(z))
            .and_then(|z| {
                Some(crate::map::overlay::TilePos {
                    x: u16::try_from(cell.x).ok()?,
                    y: u16::try_from(cell.y).ok()?,
                    floor: -z,
                })
            });
        return house_cell_rule(tile.map(|tile| index.map().facts.house_tile(tile)));
    }
    house_cell_rule(
        movement_cells
            .house_tiles()
            .house_at(movement_cells.scope(), logical)
            .map(|house| house.is_some())
            .ok(),
    )
}

/// §3.3 "valid": the active map holds no such tile, or it is a house tile. The digests of the
/// saved row are diagnostics, so a World cutover keeps every position its new map still holds.
/// A blocked tile is not refused here: it takes the radius fallback.
pub fn saved_cell_refused(
    movement_cells: &crate::content::NativeEntryMovementCells,
    cell: MovementLocalPosition,
) -> bool {
    let logical = crate::content::LogicalCell {
        x: cell.x,
        y: cell.y,
        z: i32::from(cell.floor),
    };
    movement_cells
        .index()
        .lookup(movement_cells.scope(), logical)
        .is_err()
        || house_cell(movement_cells, cell)
}

/// §3.3: the input that replaces `entry_start` in the first-entry owner step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstEntryInput {
    /// Step 4: the entry start itself.
    EntryStart,
    /// Step 1 or 3: this cell, else the NPC-0 §6.1 fallback, else step 4. `None` (an
    /// undecodable respawn record) goes straight to step 4.
    Recorded(Option<MovementLocalPosition>),
}

/// CHAR-VITALS-1: the (health, mana) a newly placed actor takes from the stored row that decided
/// its first entry. A respawn (the respawned actor is at its maxima, DEATH-2 §4.5), a first
/// login, a row without vitals and a row of another World start at the maxima (SPELL-D2). The
/// vitals are the Character's, so in its World they apply even when the stored cell does not
/// (a tile the active map does not hold, a house tile).
pub fn admitted_vitals(decided: &AdmissionPosition, world_id: WorldId) -> Option<(u32, u32)> {
    match decided {
        AdmissionPosition::Stored(stored) if stored.record.world_id == world_id => stored
            .record
            .vitals
            .map(|vitals| (vitals.health(), vitals.mana())),
        AdmissionPosition::Arrival(_, vitals, _) | AdmissionPosition::Relocated(_, vitals, _) => {
            vitals.map(|vitals| (vitals.health(), vitals.mana()))
        }
        AdmissionPosition::Stored(_)
        | AdmissionPosition::Respawn(_)
        | AdmissionPosition::FirstLogin => None,
    }
}

/// §3.3: the first-entry input `decided` selects. A pending respawn's recorded cell; a stored
/// cell only when it is of `world_id` and not `refused` ([`saved_cell_refused`]; such a cell goes
/// straight to step 4, never through the radius fallback); else the entry start.
pub fn first_entry_input(
    decided: &AdmissionPosition,
    world_id: WorldId,
    refused: impl Fn(MovementLocalPosition) -> bool,
) -> FirstEntryInput {
    match decided {
        AdmissionPosition::Respawn(pending) => {
            FirstEntryInput::Recorded(respawn_cell(&pending.respawn_position))
        }
        AdmissionPosition::Arrival(pending, _, _) => {
            FirstEntryInput::Recorded(Some(position_of(pending.destination)))
        }
        AdmissionPosition::Relocated(cell, _, _) => FirstEntryInput::Recorded(Some(*cell)),
        AdmissionPosition::Stored(stored)
            if stored.record.world_id == world_id && !refused(position_of(stored.record.cell)) =>
        {
            FirstEntryInput::Recorded(Some(position_of(stored.record.cell)))
        }
        AdmissionPosition::Stored(_) | AdmissionPosition::FirstLogin => FirstEntryInput::EntryStart,
    }
}

/// Resolve the saved cell and its radius fallback within the first-entry owner
/// step. The pinned start is the final fallback if it is available for entry.
pub fn initialize_first_entry_at(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    input: FirstEntryInput,
    entry_start_allowed: bool,
    admissible: impl Fn(MovementLocalPosition) -> bool,
) -> Result<FirstEntryPosition, CarrierError> {
    let recorded = match input {
        FirstEntryInput::EntryStart => None,
        FirstEntryInput::Recorded(cell) => cell,
    };
    runtime.initialize_admitted_player_position(
        actor,
        session,
        recorded,
        entry_start_allowed,
        admissible,
    )
}
