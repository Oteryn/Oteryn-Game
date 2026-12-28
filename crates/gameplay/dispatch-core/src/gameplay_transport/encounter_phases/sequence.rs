//! Core part of `gameplay_transport::encounter_phases::sequence`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;
use crate::durability::quest_state::native_kills::NativeDeathSource;
use crate::durability::quest_state::native_kills::NativeQuestDeath;
use crate::durability::quest_state::source_deaths::SourceDeathContext;
use crate::foundation::CreatureDeathOccurrenceKey;
use crate::foundation::ScopeOwnershipGeneration;
use oteryn_gameplay_quests::quest::source_deaths;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterSequence;

#[derive(Debug)]
pub struct Participant {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub observed_revision: u64,
}

#[derive(Debug)]
pub struct Fight {
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        ScopeOwnershipGeneration,
    ),
    content: [u8; 32],
    started_us: u64,
    deadline: u64,
    next_wave: usize,
    spawned: Vec<ExactActorRef>,
    terminal: Option<ExactActorRef>,
    victory: Option<(CreatureDeathOccurrenceKey, bool)>,
    participants: Vec<Participant>,
}

impl Fight {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        sequence: &EncounterSequence,
        spawned: &[ExactActorRef],
        participants: Vec<Participant>,
        started_us: u64,
    ) -> Result<Self, CarrierError> {
        Ok(Self {
            scope: runtime.encounter_owner_scope(),
            content: runtime.content_pin().server_artifact_digest(),
            started_us,
            deadline: sequence
                .timeout(started_us)
                .ok_or(CarrierError::CapacityArithmeticOverflow)?,
            next_wave: 0,
            spawned: spawned.to_vec(),
            terminal: None,
            victory: None,
            participants,
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.owner_fence().is_ok()
            && self.scope == runtime.encounter_owner_scope()
            && self.content == runtime.content_pin().server_artifact_digest()
    }

    pub(super) fn terminal(&self, actor: ExactActorRef) -> bool {
        self.terminal == Some(actor)
    }

    pub(super) fn capture(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &Encounter,
        entry: &PendingKillSettlement,
    ) -> Option<Vec<super::super::quest_kills::Recipient>> {
        let sequence = room.sequence.as_ref()?;
        let rule = source_deaths::rule(&sequence.death_transition)?;
        if !self.terminal(entry.target)
            || !self.is_current(runtime)
            || !rule.matches_creature(&entry.creature)
            || entry.activity_observed_at.map_or_else(
                || entry.facts.death_at_ms.saturating_mul(1000),
                |at| at.get(),
            ) >= self.deadline
            || self
                .victory
                .is_some_and(|(death, _)| death != entry.facts.death)
        {
            return None;
        }
        self.victory.get_or_insert((entry.facts.death, false));
        let scope = self.scope.0;
        let scope_generation = self.scope.1.get();
        Some(
            self.participants
                .iter()
                .filter_map(|participant| {
                    let lease = runtime
                        .bound_attacker_lease(participant.actor, participant.session)
                        .ok()?;
                    let at = runtime
                        .read_actor_position(participant.actor)
                        .ok()?
                        .position();
                    if states.is_dead(participant.actor)
                        || lease.character_id().as_bytes() != &participant.character
                        || lease.generation() != participant.lease_generation
                        || !super::super::quest_callbacks::room_contains(room, at)
                    {
                        return None;
                    }
                    Some(super::super::quest_kills::Recipient {
                        actor: participant.actor,
                        session: participant.session,
                        character: participant.character,
                        lease_generation: participant.lease_generation,
                        death: NativeQuestDeath {
                            transition: rule.transition.clone(),
                            creature: entry.creature.clone(),
                            observed_revision: participant.observed_revision,
                            definition_hash: None,
                            source: NativeDeathSource::Source(SourceDeathContext {
                                scope,
                                scope_generation,
                                character: participant.character,
                                session: participant.session,
                                lease_generation: participant.lease_generation,
                                position: [at.x, at.y, -i32::from(at.floor)],
                                dealt_damage: false,
                                top_damage_character: None,
                                protected_victory: None,
                            }),
                        },
                    })
                })
                .collect(),
        )
    }

    pub(super) fn finish_death(&mut self, death: CreatureDeathOccurrenceKey, settled: bool) {
        if self.victory == Some((death, false)) {
            self.victory = settled.then_some((death, true));
        }
    }

    pub fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &Encounter,
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        let sequence = room.sequence.as_ref().ok_or(CarrierError::PlanConflict)?;
        match settle_step(
            self.victory.map(|(_, settled)| settled),
            now_us,
            self.deadline,
        ) {
            SettleStep::Victory => {
                self.exit(runtime, room, cells, sequence.victory_exit)?;
                return Ok(false);
            }
            SettleStep::Hold => return Ok(true),
            SettleStep::Timeout => {
                self.exit(runtime, room, cells, sequence.timeout_exit)?;
                return Ok(false);
            }
            SettleStep::Waves => {}
        }

        while sequence
            .wave_deadline(self.started_us, self.next_wave)
            .is_some_and(|due| due <= now_us)
        {
            let wave = &sequence.waves[self.next_wave];
            self.next_wave += 1;
            for monster in &wave.monsters {
                let at = local(monster.position);
                let policy = runtime.companion_policy(&monster.creature)?;
                // Source placements are preferred. A creature already on that cell
                // may force the same wave to use an adjacent walkable arena cell.
                let candidates = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];
                for (dx, dy) in candidates {
                    let candidate = MovementLocalPosition {
                        x: at.x + dx,
                        y: at.y + dy,
                        ..at
                    };
                    if !super::super::quest_callbacks::room_contains(room, candidate)
                        || !placement(cells, runtime, candidate)
                    {
                        continue;
                    }
                    let Ok(spawned) = runtime.commit_quest_creature_spawn(&[(
                        &monster.creature,
                        policy.maximum_health,
                        candidate,
                    )]) else {
                        continue;
                    };
                    if self.next_wave == sequence.waves.len() {
                        self.terminal = spawned.first().copied();
                    }
                    self.spawned.extend(spawned);
                    break;
                }
            }
        }
        Ok(true)
    }

    fn exit(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &Encounter,
        cells: &crate::content::NativeEntryMovementCells,
        destination: oteryn_gameplay_quests::quest::world_callbacks::Position,
    ) -> Result<(), CarrierError> {
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err(CarrierError::PlanConflict);
        };
        let map = index.map();
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let destination = local(destination);
        let mut proofs = Vec::new();
        for participant in &self.participants {
            let Ok(lease) = runtime.bound_attacker_lease(participant.actor, participant.session)
            else {
                continue;
            };
            if lease.character_id().as_bytes() != &participant.character
                || lease.generation() != participant.lease_generation
            {
                continue;
            }
            let expected = runtime.read_actor_position(participant.actor)?;
            if !super::super::quest_callbacks::room_contains(room, expected.position()) {
                continue;
            }
            proofs.push(
                crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    cells,
                    participant.actor,
                    participant.session,
                    expected,
                    destination,
                    &closed,
                )
                .map_err(|_| CarrierError::PlanConflict)?,
            );
        }
        if !proofs.is_empty() {
            runtime.commit_quest_relocation(proofs, || true)?;
        }
        self.spawned.retain(|&actor| {
            runtime.contains_live_creature(actor) && runtime.remove_encounter_actor(actor).is_err()
        });
        if !self.spawned.is_empty() {
            return Err(CarrierError::PlanConflict);
        }
        Ok(())
    }
}

pub fn local(
    at: oteryn_gameplay_quests::quest::world_callbacks::Position,
) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettleStep {
    Victory,
    Hold,
    Timeout,
    Waves,
}

/// A captured terminal death holds the arena for its settle only until the sequence
/// deadline. A kill entry freed without a settle (`principal_gone`) never reports back,
/// so the timeout exit then frees the arena instead of keeping it locked.
pub fn settle_step(settled: Option<bool>, now_us: u64, deadline: u64) -> SettleStep {
    match settled {
        Some(true) => SettleStep::Victory,
        _ if now_us >= deadline => SettleStep::Timeout,
        Some(false) => SettleStep::Hold,
        None => SettleStep::Waves,
    }
}
