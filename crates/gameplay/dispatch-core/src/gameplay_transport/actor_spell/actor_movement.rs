//! Core part of `gameplay_transport::actor_spell::actor_movement`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::qualified_protection_zone_at;
use crate::content::LogicalCell;
use crate::content::NativeEntryMovementCells;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use crate::movement::CardinalStep;
use crate::movement::MovementEngineeringSelection;
use crate::movement::MovementError;
use crate::movement::MovementOwnerTurn;
use crate::movement::MovementTurnOutcome;
use crate::movement::speed::EngineeringGroundSpeed;
use crate::movement::speed::GroundSpeedSource;
use crate::movement::speed::player_effective_speed;
use crate::spell::actor_conditions;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::time::Duration;

/// A committed step and its SPEED-1 duration (CONDITIONS-0 §4.2), or why nothing moved.
pub type StepInChannel = Result<(MovementPositionSnapshot, Duration), MovementError>;

pub fn drome_drunk(state: &crate::spell::cast::PlayerSpellState, now_us: u64) -> bool {
    use oteryn_gameplay_domain::domain::condition::{ConflictKey, StatusKind};
    state
        .owned_conditions()
        .active_at(ConflictKey::Status(StatusKind::Drunk), now_us)
        .is_some_and(|instance| instance.definition().key() == "drome.drunk")
}

impl ChannelSpellStates {
    pub fn drome_step_state(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&crate::spell::cast::PlayerSpellState> {
        if !runtime.is_tibiadrome(actor) {
            return None;
        }
        self.get(runtime, actor, session)
            .filter(|state| state.drome_practice)
    }

    pub fn native_drunk_steers(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
    ) -> bool {
        use oteryn_gameplay_domain::domain::condition::StatusKind;
        self.get(runtime, actor, session).is_some_and(|state| {
            state
                .owned_conditions()
                .has_status(StatusKind::Drunk, now_us)
                && !drome_drunk(state, now_us)
        })
    }

    /// Check native walking restrictions and resolve Drome steering before field/floor preflight.
    /// The movement owner repeats the decision using the same frozen time and position.
    pub fn drome_step_direction(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        requested: CardinalStep,
    ) -> Result<CardinalStep, MovementError> {
        // Crystal 201189f creature.cpp:286–291: ROOTED and FEARED refuse walking.
        if self
            .get(runtime, actor, session)
            .is_some_and(|state| Self::condition_restricts_walking(state, now_us))
        {
            return Err(MovementError::Blocked);
        }
        let Some(state) = self.drome_step_state(runtime, actor, session) else {
            return Ok(requested);
        };
        if !self.native_condition_movement_allowed(
            runtime,
            actor,
            session,
            SemanticTimeMicros::from_micros(now_us),
        ) {
            return Err(MovementError::Blocked);
        }
        if !drome_drunk(state, now_us) {
            return Ok(requested);
        }
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
        };
        use sha2::{Digest, Sha256};
        let position = runtime
            .read_actor_position(actor)
            .map_err(MovementError::Actor)?;
        let digest = Sha256::new()
            .chain_update(b"oteryn:drome-drunk-step:v1")
            .chain_update(actor.placement_identity())
            .chain_update(session.as_bytes())
            .chain_update(position.revision().to_be_bytes())
            .chain_update(now_us.to_be_bytes())
            .finalize();
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest[..16]);
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let raw = deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(bytes),
            "movement.drome.drunk",
            0,
        )
        .map_err(|_| MovementError::NotQualified)?;
        let roll = oteryn_gameplay_spell_rules::native_actor_states::normal_draw(
            1,
            100,
            &mut |low, high| crate::spell::uniform_draw(raw, low, high),
        )
        .map_err(|_| MovementError::NotQualified)?;
        // Crystal 201189f creature.cpp:224-260,275-284: default subId 0 gives
        // threshold (0 + 25) / 5. Tanked Up's stronger intensity is not sourced.
        // The draw excludes requested direction, making repeated preflight idempotent.
        Ok(match roll {
            1..=5 => CardinalStep::North,
            6..=10 => CardinalStep::West,
            11..=15 => CardinalStep::South,
            16..=20 => CardinalStep::East,
            _ => requested,
        })
    }
}

/// The cell of a local position, for a ground speed lookup.
pub fn cell(position: MovementLocalPosition) -> LogicalCell {
    LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    }
}

/// The step duration onto `onto` at `speed`; `NotQualified` when it cannot be computed
/// (ground speed 0 or no verified table), so the step is refused before anything moves.
pub fn duration_onto(
    source: &impl GroundSpeedSource,
    onto: MovementLocalPosition,
    speed: Option<u16>,
    direction: CardinalStep,
) -> Result<Duration, MovementError> {
    speed
        .and_then(|speed| {
            crate::movement::speed::player_directional_step_duration(
                source,
                cell(onto),
                speed,
                direction,
            )
        })
        .ok_or(MovementError::NotQualified)
}

pub fn bundle_duration_onto(
    ground_speed: u16,
    speed: Option<u16>,
    direction: CardinalStep,
) -> Result<Duration, MovementError> {
    use crate::movement::speed::{SERVER_BEAT_MS, StepSpeedTable};
    let duration = speed
        .and_then(|speed| StepSpeedTable::embedded()?.step_duration(speed, ground_speed))
        .and_then(|duration| duration.checked_mul(direction.duration_multiplier()))
        .ok_or(MovementError::NotQualified)?;
    // A very fast actor on low-speed ground can truncate to zero in the table.
    let minimum = Duration::from_millis(SERVER_BEAT_MS) * direction.duration_multiplier();
    Ok(duration.max(minimum))
}

/// A player without spell state: SPEED-1's level term until a progression owner supplies it,
/// with the runtime condition owner's `SPEED` delta and no equipment term.
pub fn baseline_speed(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
) -> Option<u16> {
    let delta = runtime
        .actor_active_speed_delta(
            actor,
            Some(session),
            SemanticTimeMicros::from_micros(now_us),
        )
        .ok()?;
    Some(player_effective_speed(
        crate::gameplay_transport::PLAYER_LEVEL_UNTIL_PROGRESSION_OWNER,
        delta,
        i64::from(runtime.actor_motion(actor).map_or(0, |motion| motion.3)),
    ))
}

/// An initialized player's effective speed: its base speed, the runtime condition owner's and
/// its spell conditions' `SPEED` deltas, and the equipment speed. On qualified source ground
/// the equipment speed must come from the persisted-equipment owner, so an unavailable read
/// refuses the step; elsewhere it is 0 until that owner is composed (SPEED-1 §4.1).
pub fn spell_state_speed(
    runtime: &ChannelRuntimeV1,
    state: &crate::spell::cast::PlayerSpellState,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    equipment_delta: Option<i32>,
    qualified_ground: bool,
) -> Option<u16> {
    if equipment_delta.is_none() && qualified_ground {
        return None;
    }
    let runtime_delta = runtime
        .actor_active_speed_delta(
            actor,
            Some(session),
            SemanticTimeMicros::from_micros(now_us),
        )
        .ok()?;
    let motion = i64::from(runtime.actor_motion(actor).map_or(0, |motion| motion.3));
    Some(match equipment_delta {
        Some(equipment) => actor_conditions::movement_speed_with_worn_equipment(
            state,
            now_us,
            runtime_delta,
            i64::from(equipment) + motion,
        ),
        None => actor_conditions::movement_speed_with(state, now_us, runtime_delta, motion),
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub fn step_in_channel_with_source_step(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
    equipment_delta: Option<i32>,
    prepared_source_step: Option<crate::movement::source_floor_change::SourceStepProof<'_>>,
    commit_now: &dyn Fn() -> u64,
) -> StepInChannel {
    let direction = if runtime.forced_player_step_current(actor, session) {
        direction
    } else {
        states.drome_step_direction(runtime, actor, session, now_us, direction)?
    };
    let expected = runtime
        .read_actor_position(actor)
        .map_err(MovementError::Actor)?;
    let result = step_in_channel_inner(
        runtime,
        states,
        cells,
        actor,
        session,
        now_us,
        direction,
        blocking,
        equipment_delta,
        prepared_source_step,
        commit_now,
    )?;
    let (dx, dy) = direction.delta();
    let from = expected.position();
    let to = result.0.position();
    if to.floor == from.floor
        && from.x.checked_add(dx) == Some(to.x)
        && from.y.checked_add(dy) == Some(to.y)
        && !crate::map::floor::is_teleport(cells, cell(to))
    {
        runtime.record_walk(actor, result.0, result.1);
    }
    Ok(result)
}

pub fn movement_exhaust_deadline(
    runtime: &ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    from: MovementLocalPosition,
    to: MovementLocalPosition,
    starts_stairhop: bool,
    commit_now: &dyn Fn() -> u64,
) -> Result<Option<SemanticTimeMicros>, MovementError> {
    let exits_protection_zone = qualified_protection_zone_at(runtime, cells, cell(from))
        == Some(true)
        && qualified_protection_zone_at(runtime, cells, cell(to)) == Some(false);
    // Stage the deadline before moving and install it only after a successful commit.
    // The movement cooldown pauses aggression while leaving target selection available.
    (starts_stairhop || exits_protection_zone)
        .then(|| {
            commit_now()
                .checked_add(STAIRHOP_MICROS)
                .map(SemanticTimeMicros::from_micros)
                .ok_or(MovementError::NotQualified)
        })
        .transpose()
}

#[allow(clippy::too_many_arguments)]
fn step_in_channel_inner(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
    equipment_delta: Option<i32>,
    prepared_source_step: Option<crate::movement::source_floor_change::SourceStepProof<'_>>,
    commit_now: &dyn Fn() -> u64,
) -> StepInChannel {
    let failure = Err;
    if prepared_source_step
        .as_ref()
        .is_some_and(|proof| !proof.matches_request(actor, session, direction))
    {
        return failure(MovementError::NotQualified);
    }
    if !runtime.player_step_allowed(actor, session, direction.delta()) {
        return failure(MovementError::NotQualified);
    }
    let Some(state) = states.get_mut(runtime, actor, session) else {
        // NoVocation admission has no cast/condition owner state. Preserve its
        // established Movement owner path without creating counterfeit vitals.
        let speed = baseline_speed(runtime, actor, session, now_us);
        if let Some(proof) = prepared_source_step {
            let position = proof.destination();
            if blocking.blocks(cell(position)) {
                return failure(MovementError::Blocked);
            }
            let duration = duration_onto(&proof, position, speed, direction)?;
            return runtime
                .commit_source_step(proof)
                .map(|snapshot| (snapshot, duration))
                .map_err(MovementError::Actor);
        }
        return baseline_step(runtime, cells, actor, session, direction, blocking, speed);
    };
    let expected = match runtime.borrow_movement_position().read(actor) {
        Ok(v) => v,
        Err(e) => return failure(MovementError::Actor(e)),
    };
    let scope = cells.scope();
    if scope.world_id != runtime.binding().world_id()
        || scope.generation_digest != runtime.content_pin().server_artifact_digest()
        || expected.context() != runtime.pinned_movement_context()
    {
        return failure(MovementError::ScopeMismatch);
    }
    if crate::map::floor::table_of(cells).is_some() {
        // MAP-FLOOR-1: a bundle World resolves the step over its floor table.
        if prepared_source_step.is_some() {
            return failure(MovementError::NotQualified);
        }
        let speed = spell_state_speed(
            runtime,
            state,
            actor,
            session,
            now_us,
            equipment_delta,
            false,
        );
        let (proof, duration) = prepare_paced_bundle_step(
            runtime, cells, actor, session, direction, blocking, speed, expected,
        )?;
        let deadline = movement_exhaust_deadline(
            runtime,
            cells,
            expected.position(),
            proof.destination(),
            proof.starts_stairhop(),
            commit_now,
        )?;
        let snapshot = runtime
            .commit_source_step(proof)
            .map_err(MovementError::Actor)?;
        if let Some(until) = deadline {
            state
                .cooldowns
                .groups
                .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
        }
        return Ok((snapshot, duration));
    }
    let source_step = if let Some(proof) = prepared_source_step {
        if proof.expected() != expected || proof.validate_current(runtime).is_err() {
            return failure(MovementError::NotQualified);
        }
        Some(proof)
    } else if crate::movement::source_floor_change::is_source_profile(cells) {
        match crate::movement::source_floor_change::prepare_source_step(
            runtime, cells, actor, session, expected, direction,
        ) {
            Ok(proof) => Some(proof),
            Err(error) => return failure(error),
        }
    } else {
        None
    };
    let destination = source_step.as_ref().map(|proof| proof.destination());
    let speed = spell_state_speed(
        runtime,
        state,
        actor,
        session,
        now_us,
        equipment_delta,
        source_step.is_some(),
    );
    let pos = expected.position();
    let (dx, dy) = direction.delta();
    let Some(x) = pos.x.checked_add(dx) else {
        return failure(MovementError::CoordinateOverflow);
    };
    let Some(y) = pos.y.checked_add(dy) else {
        return failure(MovementError::CoordinateOverflow);
    };
    let actual_destination = destination.unwrap_or(crate::foundation::MovementLocalPosition {
        x,
        y,
        floor: pos.floor,
    });
    if blocking.blocks(cell(actual_destination)) {
        return failure(MovementError::Blocked);
    }
    let duration = match &source_step {
        Some(proof) => duration_onto(proof, actual_destination, speed, direction)?,
        None => duration_onto(
            &EngineeringGroundSpeed,
            actual_destination,
            speed,
            direction,
        )?,
    };
    let selection = MovementEngineeringSelection {
        owner_context: runtime.pinned_movement_context(),
        content_scope: scope,
    };
    let deadline = movement_exhaust_deadline(
        runtime,
        cells,
        pos,
        actual_destination,
        actual_destination.floor != pos.floor,
        commit_now,
    )?;
    let result = if let Some(proof) = source_step {
        runtime
            .commit_source_step(proof)
            .map(MovementTurnOutcome::Applied)
            .map_err(MovementError::Actor)
    } else {
        MovementOwnerTurn::begin(runtime, std::num::NonZeroUsize::MIN).try_step(
            actor,
            expected,
            &selection,
            cells.index(),
            direction,
        )
    };
    match result {
        Ok(MovementTurnOutcome::Applied(snapshot)) => {
            if let Some(until) = deadline {
                state
                    .cooldowns
                    .groups
                    .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
            }
            Ok((snapshot, duration))
        }
        Ok(MovementTurnOutcome::Deferred) => failure(MovementError::NotQualified),
        Err(error) => failure(error),
    }
}

/// MAP-FLOOR-1: one step of a bundle World, which may change floors. The destination is proven
/// against the bundle collision and floor table before the owner turn commits it.
/// The pacing is the destination tile's composed ground speed.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub fn prepare_paced_bundle_step<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    direction: CardinalStep,
    blocking: &'a dyn crate::map::floor::CellBlocker,
    speed: Option<u16>,
    expected: MovementPositionSnapshot,
) -> Result<(crate::map::floor::BundleStepProof<'a>, Duration), MovementError> {
    // WORLD-INTERACTION-0 §6.6: a teleport landing reads the actor's PZ block (PARTY-PVP-0
    // §8.1). PVP-RT-1 owns that block (conformance case PVP-CC-03); no runtime path sets one
    // yet, so no actor is under a PZ block here. The floor resolver already refuses a
    // protection-zone landing to a blocked actor.
    let pz_blocked = false;
    let proof = crate::map::floor::prepare_bundle_step(
        runtime, cells, actor, session, expected, direction, pz_blocked, blocking,
    )?;
    let onto = proof.destination();
    if blocking.blocks(cell(onto)) {
        return Err(MovementError::Blocked);
    }
    let duration = bundle_duration_onto(proof.ground_speed(cell(onto)), speed, direction)?;
    Ok((proof, duration))
}

fn baseline_step(
    runtime: &mut ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
    speed: Option<u16>,
) -> StepInChannel {
    let expected = runtime
        .borrow_movement_position()
        .read(actor)
        .map_err(MovementError::Actor)?;
    let scope = cells.scope();
    let owner_context = runtime.pinned_movement_context();
    if scope.world_id != runtime.binding().world_id()
        || scope.generation_digest != runtime.content_pin().server_artifact_digest()
        || expected.context() != owner_context
    {
        return Err(MovementError::ScopeMismatch);
    }
    if crate::map::floor::table_of(cells).is_some() {
        let (proof, duration) = prepare_paced_bundle_step(
            runtime, cells, actor, session, direction, blocking, speed, expected,
        )?;
        return runtime
            .commit_source_step(proof)
            .map(|snapshot| (snapshot, duration))
            .map_err(MovementError::Actor);
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        let proof = crate::movement::source_floor_change::prepare_source_step(
            runtime, cells, actor, session, expected, direction,
        )?;
        let p = proof.destination();
        if blocking.blocks(cell(p)) {
            return Err(MovementError::Blocked);
        }
        let duration = duration_onto(&proof, p, speed, direction)?;
        return runtime
            .commit_source_step(proof)
            .map(|snapshot| (snapshot, duration))
            .map_err(MovementError::Actor);
    }
    let pos = expected.position();
    let (dx, dy) = direction.delta();
    let x = pos
        .x
        .checked_add(dx)
        .ok_or(MovementError::CoordinateOverflow)?;
    let y = pos
        .y
        .checked_add(dy)
        .ok_or(MovementError::CoordinateOverflow)?;
    let onto = MovementLocalPosition {
        x,
        y,
        floor: pos.floor,
    };
    if blocking.blocks(cell(onto)) {
        return Err(MovementError::Blocked);
    }
    let duration = duration_onto(&EngineeringGroundSpeed, onto, speed, direction)?;
    let selection = MovementEngineeringSelection {
        owner_context,
        content_scope: scope,
    };
    match MovementOwnerTurn::begin(runtime, std::num::NonZeroUsize::MIN).try_step(
        actor,
        expected,
        &selection,
        cells.index(),
        direction,
    )? {
        MovementTurnOutcome::Applied(snapshot) => Ok((snapshot, duration)),
        MovementTurnOutcome::Deferred => Err(MovementError::NotQualified),
    }
}

/// Read-only forecast using the same destination proof and speed calculation as
/// the step owner. Special destinations are deliberately left to that owner.
#[allow(
    clippy::too_many_arguments,
    reason = "forecast binds the same independently owned inputs as movement"
)]
pub fn prewalk_forecast(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    equipment_delta: Option<i32>,
    blocking: &dyn crate::map::floor::CellBlocker,
) -> [u32; 8] {
    use CardinalStep::*;
    let Some(expected) = runtime.read_actor_position(actor).ok() else {
        return [0; 8];
    };
    let forced = runtime.forced_player_step_current(actor, session);
    // Drunk steering can redirect the next owner turn. The client must wait
    // for the server's actual translation while either Drunk owner applies.
    if states.is_dead(actor)
        || states.has_pending_spell_commit(actor, session)
        || (!forced
            && (states.native_drunk_steers(runtime, actor, session, now_us)
                || states
                    .drome_step_state(runtime, actor, session)
                    .is_some_and(|state| drome_drunk(state, now_us))))
        || (states.get(runtime, actor, session).is_some()
            && !states.native_condition_movement_allowed(
                runtime,
                actor,
                session,
                SemanticTimeMicros::from_micros(now_us),
            ))
    {
        return [0; 8];
    }
    let source = crate::movement::source_floor_change::is_source_profile(cells);
    let speed = states.get(runtime, actor, session).map_or_else(
        || baseline_speed(runtime, actor, session, now_us),
        |state| {
            spell_state_speed(
                runtime,
                state,
                actor,
                session,
                now_us,
                equipment_delta,
                source,
            )
        },
    );
    let bundle = crate::map::floor::table_of(cells).is_some();
    [
        North, East, South, West, NorthEast, SouthEast, SouthWest, NorthWest,
    ]
    .map(|direction| {
        if !forced
            && states.drome_step_direction(runtime, actor, session, now_us, direction)
                != Ok(direction)
        {
            return 0;
        }
        if !runtime.player_step_allowed(actor, session, direction.delta()) {
            return 0;
        }
        let from = expected.position();
        let (dx, dy) = direction.delta();
        let Some(x) = from.x.checked_add(dx) else {
            return 0;
        };
        let Some(y) = from.y.checked_add(dy) else {
            return 0;
        };
        let onto = MovementLocalPosition {
            x,
            y,
            floor: from.floor,
        };
        if blocking.blocks(cell(onto))
            || crate::map::floor::is_teleport(cells, cell(onto))
            || (!bundle && runtime.position_occupied_by_other(actor, onto) != Ok(false))
        {
            return 0;
        }
        let duration = if bundle {
            let Ok(proof) = crate::map::floor::prepare_bundle_step(
                runtime, cells, actor, session, expected, direction, false, blocking,
            ) else {
                return 0;
            };
            if proof.destination() != onto {
                return 0;
            }
            bundle_duration_onto(proof.ground_speed(cell(onto)), speed, direction)
        } else if source {
            let Ok(proof) = crate::movement::source_floor_change::prepare_source_step(
                runtime, cells, actor, session, expected, direction,
            ) else {
                return 0;
            };
            if proof.destination() != onto {
                return 0;
            }
            duration_onto(&proof, onto, speed, direction)
        } else {
            if cells.index().lookup(cells.scope(), cell(onto))
                != Ok(crate::content::CollisionClass::Walkable)
            {
                return 0;
            }
            duration_onto(&EngineeringGroundSpeed, onto, speed, direction)
        };
        duration
            .ok()
            .and_then(|duration| u32::try_from(duration.as_millis()).ok())
            .unwrap_or(0)
    })
}

/// Prepare a bundle step before a durable movement consequence. The prepared
/// carrier remains private until the consequence has committed.
pub struct PreparedBundlePlayerStep<'a> {
    proof: crate::map::floor::BundleStepProof<'a>,
    duration: Duration,
    stairhop: Option<SemanticTimeMicros>,
    walk: bool,
}

impl PreparedBundlePlayerStep<'_> {
    pub fn duration(&self) -> Duration {
        self.duration
    }

    pub fn proof(&self) -> &crate::map::floor::BundleStepProof<'_> {
        &self.proof
    }

    pub fn stage<'a>(
        self,
        runtime: &'a mut ChannelRuntimeV1,
    ) -> Result<StagedBundlePlayerStep<'a>, MovementError> {
        let staged = runtime
            .stage_quest_encounter_with_phase(vec![self.proof], &[], |_, _| Ok(()))
            .map_err(MovementError::Actor)?;
        Ok(StagedBundlePlayerStep {
            staged,
            duration: self.duration,
            stairhop: self.stairhop,
            walk: self.walk,
        })
    }
}

pub struct StagedBundlePlayerStep<'a> {
    staged: oteryn_gameplay_entities::carrier::encounter_access::StagedQuestEncounter<'a, ()>,
    duration: Duration,
    stairhop: Option<SemanticTimeMicros>,
    walk: bool,
}

impl<'a> StagedBundlePlayerStep<'a> {
    pub fn publish(
        self,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> (
        &'a mut ChannelRuntimeV1,
        (MovementPositionSnapshot, Duration),
    ) {
        let (runtime, (positions, ())) = self.staged.publish();
        // The staging call supplied exactly one proof.
        let snapshot = positions[0];
        if let Some(until) = self.stairhop
            && let Some(state) = states.get_mut(runtime, actor, session)
        {
            use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
            state
                .cooldowns
                .groups
                .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
        }
        if self.walk {
            runtime.record_walk(actor, snapshot, self.duration);
        }
        (runtime, (snapshot, self.duration))
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "uses the normal step owner's inputs"
)]
pub fn prepare_bundle_player_step<'a>(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    direction: CardinalStep,
    blocking: &'a dyn crate::map::floor::CellBlocker,
    equipment_delta: Option<i32>,
    commit_now: &dyn Fn() -> u64,
) -> Result<PreparedBundlePlayerStep<'a>, MovementError> {
    if states.has_pending_spell_commit(actor, session) || states.is_dead(actor) {
        return Err(MovementError::NotQualified);
    }
    let direction = if runtime.forced_player_step_current(actor, session) {
        direction
    } else {
        states.drome_step_direction(runtime, actor, session, now_us, direction)?
    };
    let expected = runtime
        .read_actor_position(actor)
        .map_err(MovementError::Actor)?;
    if !runtime.player_step_allowed(actor, session, direction.delta()) {
        return Err(MovementError::NotQualified);
    }
    let state = states.get(runtime, actor, session);
    let speed = match state {
        Some(state) => spell_state_speed(
            runtime,
            state,
            actor,
            session,
            now_us,
            equipment_delta,
            false,
        ),
        None => baseline_speed(runtime, actor, session, now_us),
    };
    let (proof, duration) = prepare_paced_bundle_step(
        runtime, cells, actor, session, direction, blocking, speed, expected,
    )?;
    let from = expected.position();
    let to = proof.destination();
    let stairhop = if state.is_some() {
        movement_exhaust_deadline(
            runtime,
            cells,
            from,
            to,
            proof.starts_stairhop(),
            commit_now,
        )?
    } else {
        None
    };
    let (dx, dy) = direction.delta();
    let walk = to.floor == from.floor
        && from.x.checked_add(dx) == Some(to.x)
        && from.y.checked_add(dy) == Some(to.y)
        && !crate::map::floor::is_teleport(cells, cell(to));
    Ok(PreparedBundlePlayerStep {
        proof,
        duration,
        stairhop,
        walk,
    })
}
