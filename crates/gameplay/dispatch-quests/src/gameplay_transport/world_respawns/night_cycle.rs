//! Bounded dusk-to-dawn populations on the Channel respawn owner.

use crate::content::LogicalCell;
use crate::content::static_cell_engine::StaticCellEngineError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_quests::quest::world_callbacks::{Position, stag_surface as stag};

pub const BLOCK_SIDE: i32 = 8;

pub const BLOCK_CELLS: i32 = BLOCK_SIDE * BLOCK_SIDE;

pub const MAX_BLOCKS: usize = 16;

pub const MAX_PER_BLOCK: usize = 3;

pub struct NightPopulation {
    pub key: &'static str,
    pub boss: (&'static str, Position),
    pub creature: &'static str,
    pub blocks: &'static [Position],
    pub limit: usize,
    pub chance: u8,
    pub refill_ms: u64,
}

pub const STAG: NightPopulation = NightPopulation {
    key: "stag-surface",
    boss: (stag::BOSS, stag::BOSS_AT),
    creature: stag::HARPY,
    blocks: &stag::BLOCKS,
    limit: stag::HARPIES_PER_BLOCK,
    chance: stag::RAID_CHANCE_PERCENT,
    refill_ms: stag::REFILL_MS,
};

pub const _: () =
    assert!(stag::BLOCKS.len() <= MAX_BLOCKS && stag::HARPIES_PER_BLOCK <= MAX_PER_BLOCK);

pub fn spawn(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    at: Position,
    outdoors: bool,
) -> Option<ExactActorRef> {
    let cell = LogicalCell {
        x: i32::from(at.x),
        y: i32::from(at.y),
        z: -i32::from(at.floor),
    };
    let position = MovementLocalPosition {
        x: cell.x,
        y: cell.y,
        floor: -i16::from(at.floor),
    };
    let cells = owner.movement_cells();
    if cells.scope().world_id != runtime.binding().world_id()
        || !crate::gameplay_transport::arena_match::walkable(owner, runtime, position)
    {
        return None;
    }
    if outdoors {
        let tile = cells.spell_tiles().lookup(cells.scope(), cell).ok()?;
        if !tile.ground_present()
            || tile.flags().block_solid
            || tile.flags().protection_zone
            || (0..cell.z).any(|z| {
                cells
                    .index()
                    .lookup(cells.scope(), LogicalCell { z, ..cell })
                    != Err(StaticCellEngineError::Absent)
            })
        {
            return None;
        }
    }
    runtime
        .admit_current_native_world_creature(key, position, |_, _| Some(true))
        .ok()
}
