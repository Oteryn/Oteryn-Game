//! Core part of `gameplay_transport::encounter_phases::timed`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;
use crate::gameplay_transport::npc_command::dialogue::encounters::TEXT as LINES;
use oteryn_gameplay_encounters::bosses::phase_controller::NativePhaseOwner;
use oteryn_gameplay_encounters::bosses::phase_controller::Plan;
use oteryn_gameplay_encounters::bosses::phase_controller::Role;
use oteryn_gameplay_encounters::bosses::phase_controller::gates;
use oteryn_gameplay_encounters::bosses::phase_controller::timed::CurseStage;
use oteryn_gameplay_encounters::bosses::phase_controller::timed::TileWindow;
use oteryn_gameplay_encounters::bosses::phase_controller::timed::TransferableCurse;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::TimedInteraction;
use oteryn_gameplay_quests::quest::world_callbacks::TimedMechanic;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/encounters/bosses/timed-phases.json"),
    dream_catcher: u16,
    empty_pole: u16,
    faceless: Key,
    spectres: [Key; 3],
    nightmare: Key,
);
const FACELESS: [Role; 1] = [Role {
    creature: PROFILE.faceless,
    after: 0,
}];

const FACELESS_SPECTRES: [&str; 3] = PROFILE.spectres;

pub const DREAM_CATCHER: u16 = PROFILE.dream_catcher;
pub const EMPTY_POLE: u16 = PROFILE.empty_pole;

const SLEEP_EFFECT: u16 = 33;

const NIGHTMARE: [Role; 1] = [Role {
    creature: PROFILE.nightmare,
    after: 0,
}];

#[derive(Debug)]
pub struct TimedFight {
    owner: NativePhaseOwner,
    boss: ExactActorRef,
    limit_ms: u64,
    victory_ms: Option<u64>,
    pub mechanic: Mechanic,
}

#[derive(Debug)]
pub enum Mechanic {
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
        catcher: Option<u64>,
        next_sleep_ms: u64,
        announced: Option<(ExactActorRef, CurseStage)>,
    },
}

pub fn local(pos: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        floor: -i16::from(pos.floor),
    }
}

pub fn config(room: &Encounter) -> Option<&TimedInteraction> {
    match room.phase.as_ref()? {
        EncounterPhase::TimedInteraction(config) => Some(config),
        _ => None,
    }
}

impl TimedFight {
    pub fn bind(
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
                        catcher: None,
                        next_sleep_ms: 0,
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

    pub(super) fn clear_catcher(
        &mut self,
        cells: &crate::content::NativeEntryMovementCells,
    ) -> bool {
        let Mechanic::Curse {
            catcher: Some(key), ..
        } = &mut self.mechanic
        else {
            return true;
        };
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return false;
        };
        use crate::map::view::MapFacts;
        let map = index.map();
        map.facts
            .movement_item(*key)
            .is_none_or(|(at, _)| map.facts.remove_movement_item(at, *key, DREAM_CATCHER))
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.victors(runtime).is_ok()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.boss == actor
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.owner.projected_death(runtime, actor)
    }

    pub fn victors<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&'a [(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.owner.victors(runtime)
    }

    pub fn running(&self, runtime: &ChannelRuntimeV1, now_ms: u64) -> bool {
        now_ms < self.limit_ms
            && self.is_current(runtime)
            && runtime.contains_live_creature(self.boss)
    }
}

impl ActivePhase {
    pub fn tick_timed(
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
            if !fight.clear_catcher(&self.cells) {
                return Err(CarrierError::PlanConflict);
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
                next_sleep_ms,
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
                    if now_ms >= *next_sleep_ms {
                        if let Some(position) = runtime.read_actor_position(holder).ok()
                            .and_then(|at| cue_tile(at.position()))
                            && let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) = self.cells.index()
                        {
                            index.map().facts.emit_movement_effect(position, SLEEP_EFFECT);
                        }
                        *next_sleep_ms = now_ms.saturating_add(1_000);
                    }
                    if *announced != Some((holder, stage)) {
                        *announced = Some((holder, stage));
                        let message = match stage {
                            CurseStage::First => LINES.timed_spectre,
                            CurseStage::Second => LINES.timed_phantasm,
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
            if now_ms >= *cast_at {
                let candidates: Vec<_> = self
                    .participants
                    .iter()
                    .copied()
                    .filter(|&(actor, session)| eligible(runtime, actor, session))
                    .collect();
                if let Some((actor, session)) =
                    choose_participant(runtime, self.key, now_ms, &candidates)?
                    && state.start(actor, now_ms)
                {
                    *next_sleep_ms = now_ms.saturating_add(1_000);
                    *announced = Some((actor, CurseStage::First));
                    feedback.push((session, LINES.timed_curse));
                }
            }
        }
        Ok(true)
    }
}

fn cue_tile(at: MovementLocalPosition) -> Option<crate::map::overlay::TilePos> {
    Some(crate::map::overlay::TilePos {
        x: at.x.try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: i8::try_from(-at.floor).ok()?,
    })
}

fn choose_participant(
    runtime: &ChannelRuntimeV1,
    key: u64,
    now_ms: u64,
    candidates: &[(ExactActorRef, GameSessionId)],
) -> Result<Option<(ExactActorRef, GameSessionId)>, CarrierError> {
    if candidates.is_empty() {
        return Ok(None);
    }
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(&key.to_be_bytes());
    occurrence[8..].copy_from_slice(&now_ms.to_be_bytes());
    let draw = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
        DecisionOccurrenceId::from_bytes(occurrence),
        "nightmare_beast.curse",
        0,
    )
    .map_err(|_| CarrierError::PlanConflict)?;
    let high = i64::try_from(candidates.len() - 1).map_err(|_| CarrierError::PlanConflict)?;
    let selected = usize::try_from(crate::spell::uniform_draw(draw, 0, high))
        .map_err(|_| CarrierError::PlanConflict)?;
    Ok(candidates.get(selected).copied())
}

impl Registry {
    pub fn nightmare_curse_look(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    ) -> Option<u32> {
        self.active.lock().ok()?.iter().find_map(|phase| {
            let Fight::Timed(fight) = &phase.fight else {
                return None;
            };
            let Mechanic::Curse { state, .. } = &fight.mechanic else {
                return None;
            };
            if !phase.participants.contains(&(actor, session))
                || !fight.running(runtime, now_ms)
                || !runtime.read_actor_position(actor).is_ok_and(|at| {
                    super::super::quest_callbacks::room_contains(&phase.room, at.position())
                })
            {
                return None;
            }
            match state.status(now_ms)? {
                (holder, CurseStage::First) if holder == actor => Some(235),
                (holder, CurseStage::Second) if holder == actor => Some(241),
                _ => None,
            }
        })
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
    pub fn step_timed(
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
            if let Fight::BossRoom(fight) = &mut phase.fight {
                fight.step_hit(runtime, actor, session, at, now_ms);
                continue;
            }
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
