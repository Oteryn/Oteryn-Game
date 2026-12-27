//! Bounded dusk-to-dawn populations on the Channel respawn owner.
use super::{ComposedFreshAdmission, RespawnExit};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::world_clock::dusk_night_occurrence_at_utc;
use oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::night_cycle::{
    BLOCK_CELLS, BLOCK_SIDE, MAX_BLOCKS, NightPopulation, STAG,
};
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

#[derive(Default)]
pub(in crate::gameplay_transport) struct NightCycle {
    binding: Option<ScopeRuntimeAssignmentBinding>,
    observed_utc_ms: Option<u64>,
    night: Option<u64>,
    start_at: Option<u64>,
    refill_at: Option<u64>,
    boss: Option<ExactActorRef>,
    blocks: [Vec<ExactActorRef>; MAX_BLOCKS],
}

impl NightCycle {
    pub(in crate::gameplay_transport) fn tick_stag(
        &mut self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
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
        owner: &ComposedFreshAdmission<'_, '_, '_>,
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

fn spawn(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    at: Position,
    outdoors: bool,
) -> Option<ExactActorRef> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::night_cycle::spawn(
        &owner.quests(),
        runtime,
        key,
        at,
        outdoors,
    )
}
