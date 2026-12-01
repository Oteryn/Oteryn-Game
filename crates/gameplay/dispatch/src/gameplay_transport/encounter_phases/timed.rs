//! Physical adapter for authored timed phases on the native encounter registry.
use super::*;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
};
use oteryn_gameplay_encounters::bosses::phase_controller::{
    NativePhaseOwner, Plan, Role, gates,
    timed::{CurseStage, TileWindow, TransferableCurse},
};
use oteryn_gameplay_quests::quest::world_callbacks::{Position, TimedInteraction, TimedMechanic};
use oteryn_protocol_oteryn::world_object::UseDisposition;

const FACELESS: [Role; 1] = [Role {
    creature: "oteryn:creature.faceless_bane",
    after: 0,
}];
const FACELESS_SPECTRES: [&str; 3] = [
    "oteryn:creature.burster_spectre",
    "oteryn:creature.gazer_spectre",
    "oteryn:creature.ripper_spectre",
];
const NIGHTMARE: [Role; 1] = [Role {
    creature: "oteryn:creature.the_nightmare_beast",
    after: 0,
}];

#[derive(Debug)]
pub(super) struct TimedFight {
    owner: NativePhaseOwner,
    boss: ExactActorRef,
    limit_ms: u64,
    victory_ms: Option<u64>,
    mechanic: Mechanic,
}

#[derive(Debug)]
enum Mechanic {
    Tiles {
        window: TileWindow,
        remaining: u8,
        maximum_health: u64,
        reset_health: i64,
        spectres: Vec<ExactActorRef>,
    },
    Curse {
        state: TransferableCurse,
        cast_at: u64,
        pole_ready_at: u64,
        announced: Option<(ExactActorRef, CurseStage)>,
    },
}

fn local(pos: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        floor: -i16::from(pos.floor),
    }
}

fn config(room: &Encounter) -> Option<&TimedInteraction> {
    match room.phase.as_ref()? {
        EncounterPhase::TimedInteraction(config) => Some(config),
        _ => None,
    }
}

impl TimedFight {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        room: &Encounter,
        players: &[(ExactActorRef, GameSessionId)],
        actors: &[ExactActorRef],
        now_ms: u64,
        cells: &crate::content::NativeEntryMovementCells,
    ) -> Result<Self, CarrierError> {
        let config = config(room).ok_or(CarrierError::PlanConflict)?;
        let [boss] = *actors else {
            return Err(CarrierError::PlanConflict);
        };
        if !placement(cells, runtime, local(config.exit)) {
            return Err(CarrierError::PlanConflict);
        }
        let (roles, mechanic) = match &config.mechanic {
            TimedMechanic::TileWindow {
                tiles,
                presses,
                reuse_ms,
                window_ms,
                resets,
                reset_percent,
            } => {
                if !tiles.iter().all(|&at| placement(cells, runtime, local(at))) {
                    return Err(CarrierError::PlanConflict);
                }
                let maximum_health = u64::try_from(
                    runtime
                        .companion_policy(FACELESS[0].creature)?
                        .maximum_health,
                )
                .map_err(|_| CarrierError::InvalidCreatureHealth)?;
                let reset_health = i64::try_from(
                    (maximum_health.saturating_mul(u64::from(*reset_percent)) / 100).max(1),
                )
                .map_err(|_| CarrierError::InvalidCreatureHealth)?;
                for spectre in FACELESS_SPECTRES {
                    runtime.companion_policy(spectre)?;
                }
                gates::protect(runtime, &[boss])?;
                (
                    &FACELESS,
                    Mechanic::Tiles {
                        window: TileWindow::new(
                            tiles.len(),
                            usize::from(*presses),
                            u64::from(*reuse_ms),
                            u64::from(*window_ms),
                        ),
                        remaining: *resets,
                        maximum_health,
                        reset_health,
                        spectres: Vec::new(),
                    },
                )
            }
            TimedMechanic::Curse {
                eject,
                first_ms,
                second_ms,
                cast_interval_ms,
                ..
            } => {
                if !placement(cells, runtime, local(*eject)) {
                    return Err(CarrierError::PlanConflict);
                }
                (
                    &NIGHTMARE,
                    Mechanic::Curse {
                        state: TransferableCurse::new(u64::from(*first_ms), u64::from(*second_ms)),
                        cast_at: now_ms.saturating_add(u64::from(*cast_interval_ms)),
                        pole_ready_at: 0,
                        announced: None,
                    },
                )
            }
        };
        let mut owner = NativePhaseOwner::bind(runtime, Plan { roles, terminal: 1 }, players)?;
        owner.attach(runtime, 0, boss)?;
        Ok(Self {
            owner,
            boss,
            limit_ms: now_ms.saturating_add(u64::from(config.limit_ms)),
            victory_ms: None,
            mechanic,
        })
    }

    pub(super) fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.victors(runtime).is_ok()
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.boss == actor
    }

    pub(super) fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.owner.projected_death(runtime, actor)
    }

    pub(super) fn victors<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&'a [(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.owner.victors(runtime)
    }

    fn running(&self, runtime: &ChannelRuntimeV1, now_ms: u64) -> bool {
        now_ms < self.limit_ms
            && self.is_current(runtime)
            && runtime.contains_live_creature(self.boss)
    }
}

impl ActivePhase {
    pub(super) fn tick_timed(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_ms: u64,
        feedback: &mut Vec<(GameSessionId, &'static str)>,
    ) -> Result<bool, CarrierError> {
        let Fight::Timed(fight) = &mut self.fight else {
            return Err(CarrierError::PlanConflict);
        };
        let config = config(&self.room).ok_or(CarrierError::PlanConflict)?;
        let eligible = |runtime: &ChannelRuntimeV1, actor, session| {
            !states.is_dead(actor)
                && runtime.player_control_facts(actor, session).is_ok()
                && runtime.read_actor_position(actor).is_ok_and(|at| {
                    super::super::quest_callbacks::room_contains(&self.room, at.position())
                })
        };
        let won = fight.victors(runtime)?.is_some();
        if won
            && now_ms
                < fight
                    .victory_ms
                    .get_or_insert(now_ms)
                    .saturating_add(u64::from(config.victory_grace_ms))
        {
            return Ok(true);
        }
        if !fight.running(runtime, now_ms)
            || !self
                .participants
                .iter()
                .any(|&(actor, session)| eligible(runtime, actor, session))
        {
            for &(actor, session) in &self.participants {
                if eligible(runtime, actor, session) {
                    eject(runtime, &self.cells, actor, session, config.exit)?;
                }
            }
            if let Mechanic::Tiles { spectres, .. } = &fight.mechanic {
                for &spectre in spectres {
                    if runtime.contains_live_creature(spectre) {
                        runtime.remove_encounter_actor(spectre)?;
                    }
                }
            }
            if runtime.contains_live_creature(fight.boss) {
                runtime.remove_encounter_actor(fight.boss)?;
            }
            return Ok(false);
        }
        if let Mechanic::Tiles {
            window,
            remaining,
            maximum_health,
            reset_health,
            spectres,
        } = &mut fight.mechanic
            && *remaining > 0
            && runtime
                .live_creature_health(fight.boss)
                .is_some_and(|health| i64::try_from(health) == Ok(*reset_health))
        {
            let spawned = spawn_spectres(runtime, &self.cells, &self.room, fight.boss)?;
            if let Err(error) = runtime.commit_source_creature_heal_batch(
                runtime.content_pin().server_artifact_digest(),
                &[(
                    fight.boss,
                    FACELESS[0].creature.into(),
                    *maximum_health,
                    *maximum_health,
                )],
            ) {
                for actor in spawned {
                    runtime.remove_encounter_actor(actor)?;
                }
                return Err(error);
            }
            spectres.extend(spawned);
            gates::open_until(runtime, fight.boss, 0, 0)?;
            *remaining -= 1;
            window.close();
        }
        if let (
            Mechanic::Curse {
                state,
                cast_at,
                announced,
                ..
            },
            TimedMechanic::Curse {
                cast_interval_ms,
                eject: curse_exit,
                ..
            },
        ) = (&mut fight.mechanic, &config.mechanic)
        {
            if let Some((holder, stage)) = state.status(now_ms) {
                let participant = self.participants.iter().find(|&&(actor, session)| {
                    actor == holder && eligible(runtime, actor, session)
                });
                if let (Some(&(_, session)), CurseStage::Eject) = (participant, stage) {
                    eject(runtime, &self.cells, holder, session, *curse_exit)?;
                } else if let Some(&(_, session)) = participant {
                    if *announced != Some((holder, stage)) {
                        *announced = Some((holder, stage));
                        let message = match stage {
                            CurseStage::First => "The beast's curse makes you a Spectre.",
                            CurseStage::Second => {
                                "You are a Phantasm. Pass the curse before it ejects you!"
                            }
                            CurseStage::Eject => return Err(CarrierError::PlanConflict),
                        };
                        feedback.push((session, message));
                    }
                    return Ok(true);
                }
                state.clear();
                *announced = None;
                *cast_at = now_ms.saturating_add(u64::from(*cast_interval_ms));
            }
            if now_ms >= *cast_at
                && let Some(&(actor, session)) = self
                    .participants
                    .iter()
                    .find(|&&(actor, session)| eligible(runtime, actor, session))
                && state.start(actor, now_ms)
            {
                *announced = Some((actor, CurseStage::First));
                feedback.push((session, "The beast laid a terrible curse on you!"));
            }
        }
        Ok(true)
    }
}

fn spawn_spectres(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    room: &Encounter,
    boss: ExactActorRef,
) -> Result<Vec<ExactActorRef>, CarrierError> {
    let center = runtime.read_actor_position(boss)?.position();
    let occupied = runtime.positioned_melee_census()?;
    let mut nearby = (1_i32..=3)
        .flat_map(|radius| {
            (-radius..=radius).flat_map(move |y| {
                (-radius..=radius).filter_map(move |x| {
                    (x.abs().max(y.abs()) == radius).then_some(MovementLocalPosition {
                        x: center.x + x,
                        y: center.y + y,
                        floor: center.floor,
                    })
                })
            })
        })
        .filter(|&at| {
            super::super::quest_callbacks::room_contains(room, at)
                && placement(cells, runtime, at)
                && !occupied.iter().any(|(_, pos, _)| pos.position() == at)
        });
    let monsters = FACELESS_SPECTRES
        .into_iter()
        .map(|key| {
            let at = nearby.next().ok_or(CarrierError::PlanConflict)?;
            Ok((key, runtime.companion_policy(key)?.maximum_health, at))
        })
        .collect::<Result<Vec<_>, CarrierError>>()?;
    runtime.commit_quest_creature_spawn(&monsters)
}

fn eject(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    exit: Position,
) -> Result<(), CarrierError> {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err(CarrierError::PlanConflict);
    };
    let doors = crate::map::floor::BundleDoors(&index.map().facts);
    let proof = crate::map::floor::prepare_quest_encounter_ejection(
        runtime,
        cells,
        actor,
        session,
        runtime.read_actor_position(actor)?,
        local(exit),
        &doors,
    )
    .map_err(|_| CarrierError::PlanConflict)?;
    runtime.commit_quest_relocation(vec![proof], || true)?;
    Ok(())
}

impl Registry {
    pub(in crate::gameplay_transport) fn step_timed(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    ) {
        let Ok(at) = runtime.read_actor_position(actor) else {
            return;
        };
        let Ok(mut phases) = self.active.lock() else {
            return;
        };
        for phase in phases
            .iter_mut()
            .filter(|p| p.participants.contains(&(actor, session)))
        {
            let (Fight::Timed(fight), Some(config)) = (&mut phase.fight, config(&phase.room))
            else {
                continue;
            };
            if !fight.running(runtime, now_ms)
                || runtime.player_control_facts(actor, session).is_err()
            {
                continue;
            }
            if let (
                Mechanic::Tiles {
                    window,
                    remaining,
                    reset_health,
                    ..
                },
                TimedMechanic::TileWindow { tiles, .. },
            ) = (&mut fight.mechanic, &config.mechanic)
                && let Some(index) = tiles.iter().position(|&tile| local(tile) == at.position())
                && let Some(until) = window.press(index, now_ms)
            {
                let _ = gates::open_until(
                    runtime,
                    fight.boss,
                    until.min(fight.limit_ms),
                    if *remaining > 0 { *reset_health } else { 0 },
                );
            }
        }
    }
}

fn reaches(a: MovementLocalPosition, b: MovementLocalPosition) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_encounter_curse_pole(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        placement_key: u64,
    ) -> Option<UseOutcome> {
        let (at, ordinal) = crate::map::view::placement_of(placement_key)?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.try_lock().ok()?;
        let mut phases = states.encounter_phases.active.lock().ok()?;
        let now_ms = self.owner_now().get() / 1_000;
        let session = command.game_session_id;
        let from = runtime.read_actor_position(actor).ok()?.position();
        for phase in phases.iter_mut() {
            let (Fight::Timed(fight), Some(config)) = (&mut phase.fight, config(&phase.room))
            else {
                continue;
            };
            let running = fight.running(&runtime, now_ms);
            let (
                Mechanic::Curse {
                    state,
                    pole_ready_at,
                    ..
                },
                TimedMechanic::Curse {
                    pole,
                    pole_reuse_ms,
                    ..
                },
            ) = (&mut fight.mechanic, &config.mechanic)
            else {
                continue;
            };
            if (at.x, at.y, at.floor, ordinal)
                != (
                    pole.position.x,
                    pole.position.y,
                    pole.position.floor,
                    pole.ordinal,
                )
            {
                continue;
            }
            let mut outcome = UseOutcome::rejected();
            if now_ms < *pole_ready_at
                || !phase.participants.contains(&(actor, session))
                || runtime.player_control_facts(actor, session).is_err()
                || states.is_dead(actor)
                || !running
                || !reaches(from, local(pole.position))
                || !map.facts.quest_callback_matches(
                    placement_key,
                    None,
                    None,
                    Some(pole.appearance),
                )
                || !super::super::quest_callbacks::room_contains(&phase.room, from)
            {
                return Some(outcome);
            }
            let Some((holder, _)) = state.status(now_ms) else {
                return Some(outcome);
            };
            let valid = phase.participants.iter().any(|&(other, owner)| {
                other == holder
                    && other != actor
                    && !states.is_dead(other)
                    && runtime.player_control_facts(other, owner).is_ok()
                    && runtime.read_actor_position(other).is_ok_and(|target| {
                        reaches(from, target.position())
                            && super::super::quest_callbacks::room_contains(
                                &phase.room,
                                target.position(),
                            )
                    })
            });
            if valid && state.transfer(holder, actor, now_ms) {
                *pole_ready_at = now_ms.saturating_add(u64::from(*pole_reuse_ms));
                self.states
                    .chat
                    .push_quest_feedback(session, "You take the dreamcurse on yourself!");
                outcome.disposition = UseDisposition::Committed;
            }
            return Some(outcome);
        }
        None
    }
}
