//! Exact actors owned by one admitted quest room.

use super::placement;
use crate::content::NativeEntryMovementCells;
use crate::foundation::CarrierError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::carrier::OwnerDamageCommand;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::Skirmish;

#[derive(Debug, PartialEq, Eq)]
pub enum Stage {
    Forces,
    VictoryPending,
    Defeat,
    Boss {
        boss: ExactActorRef,
        escort: ExactActorRef,
    },
    Won {
        boss: ExactActorRef,
        escort: ExactActorRef,
    },
}

#[derive(Debug)]
pub struct OpposedForces {
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    digest: [u8; 32],
    config: Skirmish,
    forces: [Vec<ExactActorRef>; 2],
    fallen: Vec<ExactActorRef>,
    stage: Stage,
    next_strike: u64,
    deadline: u64,
}

pub fn local(p: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(p.x),
        y: i32::from(p.y),
        floor: -i16::from(p.floor),
    }
}

impl OpposedForces {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        actors: &[ExactActorRef],
        config: &Skirmish,
        now: u64,
    ) -> Result<Self, CarrierError> {
        if !(1..actors.len()).contains(&config.defenders) {
            return Err(CarrierError::PlanConflict);
        }
        for key in [&config.boss.creature, &config.escort.creature] {
            runtime.companion_policy(key)?;
        }
        let (defenders, attackers) = actors.split_at(config.defenders);
        Ok(Self {
            scope: runtime.encounter_owner_scope(),
            digest: runtime.content_pin().server_artifact_digest(),
            config: config.clone(),
            forces: [defenders.to_vec(), attackers.to_vec()],
            fallen: Vec::with_capacity(actors.len()),
            stage: Stage::Forces,
            next_strike: now.saturating_add(u64::from(config.strike_period_ms) * 1_000),
            deadline: now.saturating_add(u64::from(config.deadline_ms) * 1_000),
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.scope == runtime.encounter_owner_scope()
            && self.digest == runtime.content_pin().server_artifact_digest()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.forces.iter().any(|side| side.contains(&actor)) || self.contains_terminal(actor)
    }

    pub(super) fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        matches!(self.stage, Stage::Boss { boss, .. } | Stage::Won { boss, .. } if boss == actor)
    }

    pub(super) fn passive(&self, actor: ExactActorRef) -> bool {
        self.forces[0].contains(&actor)
            || matches!(self.stage, Stage::Boss { escort, .. } | Stage::Won { escort, .. } if escort == actor)
    }

    pub fn won(&self) -> bool {
        matches!(self.stage, Stage::Won { .. })
    }

    pub fn projected_death(&mut self, actor: ExactActorRef) {
        match self.stage {
            Stage::Forces | Stage::VictoryPending => {
                if !self.fallen.contains(&actor) {
                    self.fallen.push(actor);
                }
                if self.forces[0].iter().all(|a| self.fallen.contains(a)) {
                    self.stage = Stage::Defeat;
                } else if self.forces[1].iter().all(|a| self.fallen.contains(a)) {
                    self.stage = Stage::VictoryPending;
                }
            }
            Stage::Boss { boss, escort } if boss == actor => {
                self.stage = Stage::Won { boss, escort }
            }
            _ => {}
        }
    }

    pub fn exit(&self, now: u64) -> Option<MovementLocalPosition> {
        (now >= self.deadline || self.stage == Stage::Defeat).then(|| local(self.config.exit))
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        let final_pair = match self.stage {
            Stage::Boss { boss, escort } | Stage::Won { boss, escort } => Some([boss, escort]),
            _ => None,
        };
        for actor in self
            .forces
            .iter()
            .flatten()
            .copied()
            .chain(final_pair.into_iter().flatten())
        {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        now: u64,
    ) -> Result<(), CarrierError> {
        match self.stage {
            Stage::VictoryPending => {
                let mut placements = Vec::with_capacity(2);
                for m in [&self.config.boss, &self.config.escort] {
                    let at = local(m.position);
                    if !placement(cells, runtime, at) {
                        return Ok(());
                    }
                    placements.push((
                        m.creature.as_str(),
                        runtime.companion_policy(&m.creature)?.maximum_health,
                        at,
                    ));
                }
                let spawned = runtime.commit_quest_creature_spawn(&placements)?;
                let [boss, escort] = spawned.as_slice() else {
                    return Err(CarrierError::PlanConflict);
                };
                self.stage = Stage::Boss {
                    boss: *boss,
                    escort: *escort,
                };
            }
            Stage::Forces if now >= self.next_strike => {
                self.next_strike =
                    now.saturating_add(u64::from(self.config.strike_period_ms) * 1_000);
                self.strike(runtime, now, 0)?;
                if self.stage == Stage::Forces {
                    self.strike(runtime, now, 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn strike(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        side: usize,
    ) -> Result<(), CarrierError> {
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
        };
        let sources = self.forces[side].clone();
        for attacker in sources {
            if !runtime.contains_live_creature(attacker) {
                continue;
            }
            let from = runtime.read_actor_position(attacker)?.position();
            let target = self.forces[1 - side]
                .iter()
                .copied()
                .filter(|actor| runtime.contains_live_creature(*actor))
                .filter_map(|actor| {
                    let to = runtime.read_actor_position(actor).ok()?.position();
                    let distance = from.x.abs_diff(to.x).max(from.y.abs_diff(to.y));
                    (from.floor == to.floor && distance <= 7).then_some((distance, actor))
                })
                .min_by_key(|(distance, actor)| (*distance, actor.placement_identity()));
            let Some((_, target)) = target else { continue };
            let identity = runtime
                .borrow_combat_death()
                .creature_target_identity(target)?
                .to_vec();
            let mut occurrence = attacker.placement_identity();
            for (byte, time) in occurrence.iter_mut().zip(now.to_be_bytes()) {
                *byte ^= time;
            }
            let draw = deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(self.digest),
                DecisionOccurrenceId::from_bytes(occurrence),
                "quest.encounter.opposed_forces.strike",
                0,
            )
            .map_err(|_| CarrierError::PlanConflict)?;
            let damage =
                crate::spell::uniform_draw(draw, 0, i64::from(self.config.strike_max_damage[side]));
            if damage == 0 {
                continue;
            }
            // An unattributed owner commit needs a NUL-free occurrence bound as
            // `occurrence\0...` (damage_ledger), so the binary identity is hex-encoded.
            let commit_occurrence: String = occurrence
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let mut binding = commit_occurrence.as_bytes().to_vec();
            binding.push(0);
            binding.extend_from_slice(b"quest-encounter:opposed-forces");
            let lethal = runtime
                .borrow_exact_actor_commit_at_us(now)
                .commit_raw_creature_damage_batch(
                    &[target],
                    OwnerDamageCommand {
                        target: &identity,
                        occurrence: commit_occurrence.as_bytes(),
                        binding: &binding,
                        damage,
                    },
                    |receipts| {
                        Ok(receipts
                            .iter()
                            .any(|hit| hit.applied && hit.health_after == 0))
                    },
                )?;
            if lethal {
                crate::combat::project_fixed_one_creature_death(
                    &mut runtime.borrow_combat_death(),
                    target,
                )
                .map_err(|_| CarrierError::PlanConflict)?;
                self.projected_death(target);
            }
        }
        Ok(())
    }

    pub fn victors<'a>(
        &self,
        players: &'a [(ExactActorRef, GameSessionId)],
    ) -> Option<&'a [(ExactActorRef, GameSessionId)]> {
        self.won().then_some(players)
    }
}
