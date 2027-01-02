//! Bounded dusk-to-dawn populations on the Channel respawn owner.

use crate::content::LogicalCell;
use crate::content::static_cell_engine::StaticCellEngineError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use crate::world_clock::dusk_night_occurrence_at_utc;
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, stag_surface as stag};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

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

const _: () = assert!(stag::BLOCKS.len() <= MAX_BLOCKS && stag::HARPIES_PER_BLOCK <= MAX_PER_BLOCK);

#[derive(Default)]
pub struct NightCycle {
    binding: Option<ScopeRuntimeAssignmentBinding>,
    observed_utc_ms: Option<u64>,
    night: Option<u64>,
    start_at: Option<u64>,
    refill_at: Option<u64>,
    boss: Option<ExactActorRef>,
    blocks: [Vec<ExactActorRef>; MAX_BLOCKS],
}

impl NightCycle {
    pub fn tick_stag(
        &mut self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &mut ChannelRuntimeV1,
        utc_ms: Option<u64>,
    ) -> Result<(), RespawnExit> {
        self.tick(&STAG, owner, runtime, utc_ms)
    }

    fn has_actors(&self) -> bool {
        self.boss.is_some() || self.blocks.iter().any(|block| !block.is_empty())
    }

    fn tick(
        &mut self,
        spec: &NightPopulation,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &mut ChannelRuntimeV1,
        utc_ms: Option<u64>,
    ) -> Result<(), RespawnExit> {
        let Some(now) = utc_ms else {
            return Ok(());
        };
        let binding = runtime.binding();
        if binding.channel_id().is_none() {
            return Ok(());
        }
        runtime.owner_fence().map_err(|_| RespawnExit::StaleOwner)?;
        if self.binding != Some(binding) {
            *self = Self {
                binding: Some(binding),
                ..Self::default()
            };
        }
        let previous = self.observed_utc_ms;
        if previous.is_some_and(|last| now < last) {
            return Ok(());
        }
        self.observed_utc_ms = Some(now);
        let night = dusk_night_occurrence_at_utc(now);
        if self.night != night {
            if self.has_actors() {
                let stamp = runtime
                    .issue_owner_work()
                    .map_err(|_| RespawnExit::StaleOwner)?;
                let pin = runtime.content_pin().server_artifact_digest();
                let mut retain = |actor, key| {
                    runtime.contains_live_creature(actor)
                        && runtime
                            .remove_current_native_encounter_subject(stamp, actor, key, pin)
                            .is_err()
                };
                if self.boss.is_some_and(|actor| !retain(actor, spec.boss.0)) {
                    self.boss = None;
                }
                for block in &mut self.blocks {
                    block.retain(|&actor| retain(actor, spec.creature));
                }
                if self.has_actors() {
                    return Ok(());
                }
            }
            self.night = night;
            self.refill_at = None;
            self.start_at =
                night.map(|_| now.saturating_add(if previous.is_none() { 5_000 } else { 0 }));
        }
        let Some(night) = night else {
            return Ok(());
        };
        let starts_now = self.start_at.is_some_and(|at| now >= at);
        if !starts_now && self.refill_at.is_none_or(|at| now < at) {
            return Ok(());
        }
        let occurrence = DecisionOccurrenceId::from_bytes(*binding.world_id().as_bytes());
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        if starts_now {
            self.start_at = None;
            self.boss = spawn(owner, runtime, spec.boss.0, spec.boss.1, false);
            if deterministic_decision_u64(&root, occurrence, spec.key, night)
                .is_ok_and(|draw| draw % 100 < u64::from(spec.chance))
            {
                self.refill_at = Some(now);
            }
        }
        if self.refill_at.is_some_and(|at| now >= at) {
            self.refill_at = Some(now.saturating_add(spec.refill_ms));
            for (index, (&origin, actors)) in spec.blocks.iter().zip(&mut self.blocks).enumerate() {
                actors.retain(|&actor| runtime.contains_live_creature(actor));
                let draw = deterministic_decision_u64(
                    &root,
                    occurrence,
                    "night-population-placement",
                    now.saturating_add(index as u64),
                )
                .unwrap_or_default();
                let start = (draw % BLOCK_CELLS as u64) as i32;
                for offset in 0..BLOCK_CELLS {
                    if actors.len() >= spec.limit {
                        break;
                    }
                    let cell = (start + offset) % BLOCK_CELLS;
                    let at = Position {
                        x: origin.x + (cell % BLOCK_SIDE) as u16,
                        y: origin.y + (cell / BLOCK_SIDE) as u16,
                        floor: origin.floor,
                    };
                    if let Some(actor) = spawn(owner, runtime, spec.creature, at, true) {
                        actors.push(actor);
                    }
                }
            }
        }
        Ok(())
    }
}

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
