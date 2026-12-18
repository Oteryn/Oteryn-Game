//! Child of the real player-vitals owner: one player step under the actual Channel owner
//! work-item lock, with its SPEED-1 step duration for the connection's pacing clock.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::{ChannelSpellStates, qualified_protection_zone_at};
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::movement::speed::{EngineeringGroundSpeed, GroundSpeedSource, player_effective_speed};
use crate::movement::{
    CardinalStep, MovementEngineeringSelection, MovementError, MovementOwnerTurn,
    MovementTurnOutcome,
};
use crate::spell::actor_conditions;
use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::time::Duration;

/// A committed step and its SPEED-1 duration (CONDITIONS-0 §4.2), or why nothing moved.
pub type StepInChannel = Result<(MovementPositionSnapshot, Duration), MovementError>;

fn drome_drunk(state: &crate::spell::cast::PlayerSpellState, now_us: u64) -> bool {
    use oteryn_gameplay_domain::domain::condition::{ConflictKey, StatusKind};
    state
        .owned_conditions()
        .active_at(ConflictKey::Status(StatusKind::Drunk), now_us)
        .is_some_and(|instance| instance.definition().key() == "drome.drunk")
}

impl ChannelSpellStates {
    fn drome_step_state(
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

    pub(in crate::gameplay_transport) fn native_drunk_steers(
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
    pub(in crate::gameplay_transport) fn drome_step_direction(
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
fn cell(position: MovementLocalPosition) -> LogicalCell {
    LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    }
}

/// The step duration onto `onto` at `speed`; `NotQualified` when it cannot be computed
/// (ground speed 0 or no verified table), so the step is refused before anything moves.
fn duration_onto(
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

pub(in crate::gameplay_transport) fn bundle_duration_onto(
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
fn baseline_speed(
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
pub(in crate::gameplay_transport) fn spell_state_speed(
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

/// Read-only forecast using the same destination proof and speed calculation as
/// the step owner. Special destinations are deliberately left to that owner.
#[allow(
    clippy::too_many_arguments,
    reason = "forecast binds the same independently owned inputs as movement"
)]
pub(in crate::gameplay_transport) fn prewalk_forecast(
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

/// Equipment delta is supplied only by the actual persisted-equipment owner. An actor without
/// spell state keeps the established baseline Movement path. Every step is paced (SPEED-1
/// §4.3): its duration onto the destination is computed before the commit, and a step whose
/// duration cannot be computed is refused.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
#[cfg(test)]
pub fn step_in_channel(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
    equipment_delta: Option<i32>,
) -> StepInChannel {
    step_in_channel_with_source_step(
        runtime,
        states,
        cells,
        actor,
        session,
        now_us,
        direction,
        blocking,
        equipment_delta,
        None,
        &|| now_us,
    )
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

/// Prepare a bundle step before a durable movement consequence. The prepared
/// carrier remains private until the consequence has committed.
pub(in crate::gameplay_transport) struct PreparedBundlePlayerStep<'a> {
    proof: crate::map::floor::BundleStepProof<'a>,
    duration: Duration,
    stairhop: Option<SemanticTimeMicros>,
    walk: bool,
}

impl PreparedBundlePlayerStep<'_> {
    pub(in crate::gameplay_transport) fn duration(&self) -> Duration {
        self.duration
    }

    pub(in crate::gameplay_transport) fn proof(&self) -> &crate::map::floor::BundleStepProof<'_> {
        &self.proof
    }

    pub(in crate::gameplay_transport) fn stage<'a>(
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

pub(in crate::gameplay_transport) struct StagedBundlePlayerStep<'a> {
    staged: oteryn_gameplay_entities::carrier::encounter_access::StagedQuestEncounter<'a, ()>,
    duration: Duration,
    stairhop: Option<SemanticTimeMicros>,
    walk: bool,
}

impl<'a> StagedBundlePlayerStep<'a> {
    pub(in crate::gameplay_transport) fn publish(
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
pub(in crate::gameplay_transport) fn prepare_bundle_player_step<'a>(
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

fn movement_exhaust_deadline(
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
fn prepare_paced_bundle_step<'a>(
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

#[cfg(test)]
mod tests {
    #![allow(clippy::items_after_test_module)]
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    use super::*;
    include!("actor_movement/m25_forced_step_tests.rs");
    use crate::spell::cast::CharacterCastFacts;
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
    };
    use {
        crate::foundation::{ChannelId, NodeId, WorldId},
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    };
    #[test]
    fn diagonal_player_duration_uses_three_rounded_source_steps() {
        let onto = MovementLocalPosition {
            x: 32673,
            y: 32085,
            floor: 8,
        };
        let cardinal = duration_onto(
            &EngineeringGroundSpeed,
            onto,
            Some(220),
            CardinalStep::North,
        )
        .expect("source speed table");
        let diagonal = duration_onto(
            &EngineeringGroundSpeed,
            onto,
            Some(220),
            CardinalStep::NorthEast,
        )
        .expect("source diagonal speed");
        assert_eq!(Some(diagonal), cardinal.checked_mul(3));
        assert_eq!(diagonal.as_millis() % 150, 0);
        assert!(
            duration_onto(&EngineeringGroundSpeed, onto, None, CardinalStep::NorthEast).is_err()
        );
    }

    #[test]
    fn qn6_diagonal_duration_is_tripled_and_fits_the_wire_ceiling() -> Result<(), String> {
        use oteryn_protocol_oteryn::world_spatial::{
            CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
            MAX_DIAGONAL_STEP_WAIT_MS, MAX_STEP_WAIT_MS, StepDisposition, StepResult,
            decode_step_result_profile, decode_step_result_receipt, encode_step_outcome,
            encode_step_result_paced,
        };
        struct SlowestGround;
        impl GroundSpeedSource for SlowestGround {
            fn ground_speed(&self, _: LogicalCell) -> u16 {
                1000
            }
        }
        let at = MovementLocalPosition {
            x: 1,
            y: 1,
            floor: -1,
        };
        let cardinal = duration_onto(&SlowestGround, at, Some(10), CardinalStep::East)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(cardinal.as_millis(), u128::from(MAX_STEP_WAIT_MS));
        let selected = [
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ];
        for direction in [
            CardinalStep::NorthEast,
            CardinalStep::SouthEast,
            CardinalStep::SouthWest,
            CardinalStep::NorthWest,
        ] {
            let diagonal = duration_onto(&SlowestGround, at, Some(10), direction)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(
                diagonal,
                cardinal.checked_mul(3).ok_or("duration overflow")?
            );
            let receipt = StepResult {
                disposition: StepDisposition::Moved,
                step_wait_ms: u32::try_from(diagonal.as_millis()).map_err(|e| e.to_string())?,
            };
            assert_eq!(receipt.step_wait_ms, MAX_DIAGONAL_STEP_WAIT_MS);
            assert!(encode_step_result_paced(receipt, true).is_err());
            let bytes = encode_step_outcome(&selected, receipt.disposition, receipt.step_wait_ms);
            assert!(decode_step_result_receipt(&bytes, true).is_err());
            assert_eq!(
                decode_step_result_profile(
                    &bytes,
                    selected.contains(&CAPABILITY_PACED_MOVEMENT_V1),
                    selected.contains(&CAPABILITY_DIAGONAL_MOVEMENT_V1),
                )
                .map_err(|e| format!("{e:?}"))?,
                receipt
            );
        }
        Ok(())
    }

    fn id(n: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, n, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n]
    }
    pub(super) fn owner() -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        crate::content::QualifiedNativeEntryRoom,
        ExactActorRef,
        GameSessionId,
    ) {
        let world = WorldId::decode(&id(1)).unwrap();
        let room = crate::content::qualify_native_entry_room(world).unwrap();
        let start = room.entry_start();
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).unwrap(),
            NodeId::decode(&id(3)).unwrap(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .unwrap();
        let session = GameSessionId::decode(&id(4)).unwrap();
        let reservation = runtime.reserve_fresh_session(session).unwrap();
        let actor = runtime.commit_fresh_session(reservation).unwrap();
        runtime.initialize_first_entry_position(actor).unwrap();
        (runtime, ChannelSpellStates::default(), room, actor, session)
    }
    /// MAP-FLOOR-1: a Channel booted from `floor_bundle`, with one actor at its start (`z` 8).
    fn bundle_owner() -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        NativeEntryMovementCells,
        ExactActorRef,
        GameSessionId,
    ) {
        bundle_owner_of(crate::map::boot::tests::floor_bundle)
    }

    /// [`bundle_owner`] over another fixture bundle starting on the same tile.
    fn bundle_owner_of(
        fixture: fn() -> (Vec<u8>, crate::map::BundlePins),
    ) -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        NativeEntryMovementCells,
        ExactActorRef,
        GameSessionId,
    ) {
        bundle_owner_at(
            fixture,
            crate::map::overlay::TilePos {
                x: 0,
                y: 0,
                floor: -8,
            },
        )
    }

    fn bundle_owner_at(
        fixture: fn() -> (Vec<u8>, crate::map::BundlePins),
        start: crate::map::overlay::TilePos,
    ) -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        NativeEntryMovementCells,
        ExactActorRef,
        GameSessionId,
    ) {
        use crate::map::boot::tests::{floor_items, floor_pins};
        let world = WorldId::decode(&id(1)).unwrap();
        let channel = ChannelId::decode(&id(2)).unwrap();
        let room = crate::content::qualify_native_entry_room(world).unwrap();
        let (bytes, load) = fixture();
        let pins = crate::map::boot::BootPins {
            start,
            ..floor_pins(load)
        };
        let booted = crate::map::boot::boot(&bytes, &pins, world, channel, floor_items).unwrap();
        let cells = booted.movement_cells(room.movement_cells()).unwrap();
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            booted.frame_binding_digest(world),
            booted.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(3)).unwrap(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .unwrap();
        let session = GameSessionId::decode(&id(4)).unwrap();
        let reservation = runtime.reserve_fresh_session(session).unwrap();
        let actor = runtime.commit_fresh_session(reservation).unwrap();
        runtime.initialize_first_entry_position(actor).unwrap();
        (
            runtime,
            ChannelSpellStates::default(),
            cells,
            actor,
            session,
        )
    }

    fn at(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef) -> (i32, i32, i16) {
        let position = runtime
            .borrow_movement_position()
            .read(actor)
            .unwrap()
            .position();
        (position.x, position.y, position.floor)
    }

    #[test]
    fn qn1_environment_energy_field_step_commits_hit_only_with_movement() {
        use super::super::{NonPlayerFieldContact, NonPlayerFieldOrigin};
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/native-field-profiles.json"
        ))
        .unwrap();
        let record = document["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|record| {
                record["source"]["server"] == "crystal"
                    && record["source"]["server_item_id"] == 2126
            })
            .unwrap();
        let recipe: oteryn_gameplay_content::content::field_condition::QualifiedFieldCondition =
            serde_json::from_value(record.clone()).unwrap();
        for (origin, blocked, accepted) in [
            (NonPlayerFieldOrigin::Environment, false, true),
            (NonPlayerFieldOrigin::Environment, true, false),
            (NonPlayerFieldOrigin::Creature, false, false),
        ] {
            let (mut runtime, mut states, room, actor, session) = owner();
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        vocation: crate::spell::Vocation::Knight,
                        level: 100,
                        magic_level: 10,
                        max_health: 1000,
                        max_mana: 500,
                        max_soul: 100,
                    },
                    (0, 0),
                    SemanticTimeMicros::from_micros(0),
                )
                .unwrap();
            let before = states.get(&runtime, actor, session).unwrap().clone();
            let position = at(&mut runtime, actor);
            let mut blocking = std::collections::BTreeSet::new();
            if blocked {
                blocking.insert(LogicalCell {
                    x: position.0 + 1,
                    y: position.1,
                    z: i32::from(position.2),
                });
            }
            let contact = NonPlayerFieldContact {
                origin,
                source: "environment:field:fixture2126".into(),
                definition: crate::foundation::ConditionDefinition::new(
                    "native.field.i2126",
                    1,
                    recipe.condition_values().unwrap().unwrap(),
                )
                .unwrap(),
                element: recipe.element().unwrap(),
                content: runtime.content_pin().server_artifact_digest(),
            };
            let result = states.step_with_non_player_field_contact(
                &mut runtime,
                room.movement_cells(),
                actor,
                session,
                1,
                CardinalStep::East,
                &blocking,
                None,
                None,
                Some(contact),
                &|| 1,
            );
            assert_eq!(result.is_ok(), accepted);
            if accepted {
                assert_eq!(
                    at(&mut runtime, actor),
                    (position.0 + 1, position.1, position.2)
                );
                assert_eq!(
                    states
                        .get(&runtime, actor, session)
                        .unwrap()
                        .vitals()
                        .health,
                    900
                );
            } else {
                assert_eq!(at(&mut runtime, actor), position);
                assert_eq!(states.get(&runtime, actor, session), Some(&before));
            }
        }
    }

    #[test]
    fn shared_cardinal_deltas_drive_baseline_and_initialized_steps() {
        for initialized in [false, true] {
            let (mut runtime, mut states, room, actor, session) = owner();
            if initialized {
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        CharacterCastFacts {
                            vocation: crate::spell::Vocation::Knight,
                            level: 291,
                            magic_level: 10,
                            max_health: 1000,
                            max_mana: 500,
                            max_soul: 100,
                        },
                        (0, 0),
                        SemanticTimeMicros::from_micros(0),
                    )
                    .unwrap();
            }
            // Reach the den before stepping north: the tile north of the entry is blocked.
            for (direction, dx, dy) in [
                (CardinalStep::East, 1, 0),
                (CardinalStep::East, 1, 0),
                (CardinalStep::North, 0, -1),
                (CardinalStep::South, 0, 1),
                (CardinalStep::West, -1, 0),
            ] {
                let before = at(&mut runtime, actor);
                let (snapshot, _) = step_in_channel(
                    &mut runtime,
                    &mut states,
                    room.movement_cells(),
                    actor,
                    session,
                    1,
                    direction,
                    &std::collections::BTreeSet::new(),
                    None,
                )
                .unwrap();
                assert_eq!(
                    snapshot.position(),
                    MovementLocalPosition {
                        x: before.0 + dx,
                        y: before.1 + dy,
                        floor: before.2,
                    },
                );
            }
        }
    }

    fn assert_bundle_pacing(grounds: &[u16]) -> Result<(), MovementError> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        use crate::gameplay_transport::{
            bundle_world_map, item_view::SessionItemView, world_map::MapUpdate,
            world_spatial::moved_step_wait_ms,
        };
        use crate::map::{
            boot::BundleCollisionIndexExt,
            overlay::TilePos,
            view::{MapFacts, placement_key},
        };
        use crate::movement::speed::{SERVER_BEAT_MS, StepSpeedTable};
        use oteryn_protocol_oteryn::world_spatial::{
            CAPABILITY_PACED_MOVEMENT_V1, StepDisposition, decode_step_result_receipt,
            encode_step_outcome,
        };

        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::pacing_bundle);
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            panic!("bundle fixture");
        };
        let map = index.map();
        let zero = TilePos {
            x: 2,
            y: 1,
            floor: -8,
        };
        let key = placement_key(zero, 0).expect("ground key");
        let source = placement_key(TilePos { x: 1, ..zero }, 0).expect("source");
        let tile = map
            .overlay
            .base()
            .tile(zero.x, zero.y, zero.floor)
            .expect("ground");
        let entry = map
            .facts
            .base_entry(zero, 0, tile.ids()[0])
            .expect("ground facts");
        // The format only admits stored zero on initially blocked ground.
        // A world callback opens it before the walk.
        assert!(map.facts.apply_quest_callback(
            source,
            0,
            entry,
            &[],
            &[(key, entry, true)],
            false,
            None
        ));

        let empty = std::collections::BTreeSet::new();
        // SPEED-1 embeds content/movement/step_speed_v1.json.
        let table = StepSpeedTable::embedded().expect("step speed table");
        for (x, &ground) in (0_u16..).zip(grounds) {
            let (direction, slot) = if x == 0 {
                (CardinalStep::South, 2)
            } else {
                (CardinalStep::East, 1)
            };
            if ground == 1 {
                runtime
                    .set_riding(actor, session, 139, 1_000)
                    .expect("fast actor");
            }
            let speed = baseline_speed(&runtime, actor, session, 0).expect("actor speed");
            let forecast =
                prewalk_forecast(&runtime, &states, &cells, actor, session, 0, None, &empty);
            let (snapshot, duration) = step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                0,
                direction,
                &empty,
                None,
            )?;
            assert_eq!(
                snapshot.position(),
                MovementLocalPosition {
                    x: i32::from(x),
                    y: 1,
                    floor: 8
                }
            );
            let stored = map
                .overlay
                .base()
                .tile(x, 1, -8)
                .expect("fixture tile")
                .stored_ground_speed();
            assert_eq!(stored, ground);
            let pace = if stored == 0 {
                EngineeringGroundSpeed.ground_speed(cell(snapshot.position()))
            } else {
                stored
            };
            let calculated = table.step_duration(speed, pace).expect("paced ground");
            match ground {
                100 => assert_eq!(calculated, Duration::from_millis(400)),
                1 => assert_eq!(calculated, Duration::ZERO),
                _ => {}
            }
            assert_eq!(
                duration,
                calculated.max(Duration::from_millis(SERVER_BEAT_MS))
            );
            let payload = encode_step_outcome(
                &[CAPABILITY_PACED_MOVEMENT_V1],
                StepDisposition::Moved,
                moved_step_wait_ms(Some(duration)),
            );
            let outcome = decode_step_result_receipt(&payload, true).expect("walk receipt");
            assert_eq!(outcome.disposition, StepDisposition::Moved);
            assert!(outcome.step_wait_ms > 0);
            assert_eq!(outcome.step_wait_ms, forecast[slot]);
            let (revision, step_duration_ms, _, _) = runtime.actor_motion(actor).expect("motion");
            assert_eq!(revision, snapshot.last_translation_revision());
            assert!(step_duration_ms > 0);
            assert_eq!(step_duration_ms, outcome.step_wait_ms);
            if stored == 0 {
                let mut items = SessionItemView::resume(Default::default()).with_map_view();
                let Some(MapUpdate::Snapshot(joined)) = bundle_world_map(
                    &mut runtime,
                    &cells,
                    actor,
                    &mut Default::default(),
                    &mut items,
                )
                .expect("bundle view")
                .expect("map update") else {
                    panic!("expected a map snapshot");
                };
                let view =
                    oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&joined.payload)
                        .expect("map snapshot");
                let tile = view
                    .tiles
                    .iter()
                    .find(|tile| tile.position == view.header.origin)
                    .expect("walked tile");
                assert_eq!(tile.ground_speed, pace);
            }
        }
        Ok(())
    }

    #[test]
    fn bundle_step_on_tile_without_stored_ground_speed_walks_at_150() -> Result<(), MovementError> {
        assert_bundle_pacing(&[100, 150, 0])
    }

    #[test]
    fn bundle_step_on_white_marble_takes_400ms_at_base_speed() -> Result<(), MovementError> {
        assert_bundle_pacing(&[100])
    }

    #[test]
    fn bundle_steps_publish_nonzero_wait_and_motion_durations() -> Result<(), MovementError> {
        assert_bundle_pacing(&[100, 150, 0, 1])
    }

    fn assert_callback_pacing(
        start: crate::map::overlay::TilePos,
        direction: CardinalStep,
        from_speed: u16,
        appearance: u16,
        ground_speed: u16,
        wait_ms: u32,
    ) -> Result<(), MovementError> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        use crate::gameplay_transport::{
            bundle_world_map, item_view::SessionItemView, world_map::MapUpdate,
            world_spatial::moved_step_wait_ms,
        };
        use crate::map::{
            boot::BundleCollisionIndexExt,
            view::{MapFacts, placement_key},
        };
        use oteryn_protocol_oteryn::world_map::decode_world_map_snapshot;

        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_at(crate::map::boot::tests::pacing_bundle, start);
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            panic!("bundle fixture");
        };
        let map = index.map();
        let (dx, dy) = if direction == CardinalStep::East {
            (1, 0)
        } else {
            (0, 1)
        };
        let onto = crate::map::overlay::TilePos {
            x: start.x + dx,
            y: start.y + dy,
            ..start
        };
        let key = placement_key(onto, 0).expect("ground key");
        let tile = map
            .overlay
            .base()
            .tile(onto.x, onto.y, onto.floor)
            .expect("ground");
        assert_eq!(tile.stored_ground_speed(), from_speed);
        if appearance == 12113 {
            let before = map
                .facts
                .base_entry(onto, 0, tile.ids()[0])
                .expect("base ground");
            let after = map
                .facts
                .movement_item_facts(appearance)
                .expect("endcap ground");
            assert!(
                map.facts
                    .install_cake_bridge_state(key, 1, before, Some(after))
            );
        } else {
            assert!(map.facts.transform_movement_item(key, appearance));
        }
        assert_eq!(baseline_speed(&runtime, actor, session, 0), Some(110));
        let (landed, duration) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            0,
            direction,
            &std::collections::BTreeSet::new(),
            None,
        )?;
        assert_eq!(
            (landed.position().x, landed.position().y),
            (i32::from(onto.x), i32::from(onto.y))
        );
        let mut items = SessionItemView::resume(Default::default()).with_map_view();
        let Some(MapUpdate::Snapshot(snapshot)) = bundle_world_map(
            &mut runtime,
            &cells,
            actor,
            &mut Default::default(),
            &mut items,
        )
        .expect("bundle view")
        .expect("view update") else {
            panic!("map snapshot");
        };
        let view = decode_world_map_snapshot(&snapshot.payload).expect("domain 17");
        let tile = view
            .tiles
            .iter()
            .find(|tile| tile.position == view.header.origin)
            .expect("landing");
        assert_eq!(tile.items[0].appearance_id, appearance);
        assert_eq!(
            (moved_step_wait_ms(Some(duration)), tile.ground_speed),
            (wait_ms, ground_speed)
        );
        Ok(())
    }

    #[test]
    fn q_m01d_vortex_restored_ground_paces_step_and_map() -> Result<(), MovementError> {
        use crate::map::overlay::TilePos;
        assert_callback_pacing(
            TilePos {
                x: 0,
                y: 0,
                floor: -8,
            },
            CardinalStep::South,
            100,
            23049,
            150,
            550,
        )
    }

    #[test]
    fn q_m01d_white_marble_paces_step_and_map() -> Result<(), MovementError> {
        use crate::map::overlay::TilePos;
        assert_callback_pacing(
            TilePos {
                x: 0,
                y: 1,
                floor: -8,
            },
            CardinalStep::East,
            150,
            409,
            100,
            400,
        )
    }

    #[test]
    fn q_m01d_cake_endcap_paces_step_and_map() -> Result<(), MovementError> {
        use crate::map::overlay::TilePos;
        assert_callback_pacing(
            TilePos {
                x: 33299,
                y: 32052,
                floor: -7,
            },
            CardinalStep::East,
            0,
            12113,
            100,
            400,
        )
    }

    #[test]
    fn q_m01d_blocked_feroxa_ground_keeps_zero_minimap_speed() {
        use crate::content::{
            feroxa_source_maps::FeroxaSourceMaps, native_cell_lookup::NativeMovementCollisionIndex,
        };
        use crate::gameplay_transport::{
            item_view::SessionItemView,
            world_map::{MapViewSource, SessionMapView},
            world_spatial::ActorPosition,
        };
        use crate::map::{
            boot::BundleCollisionIndexExt, facts::FeroxaPhaseTile, overlay::TilePos,
            view::EntryFacts,
        };
        use oteryn_protocol_oteryn::world_map::{MapDefinition, decode_world_map_snapshot};
        use oteryn_world_bundle::bundle::TerrainKind;

        let (_, _, cells, _, _) = bundle_owner();
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            panic!("bundle fixture");
        };
        let map = index.map();
        let maps = FeroxaSourceMaps::embedded().expect("Feroxa capture");
        let phase = maps.due(u64::MAX).expect("final phase");
        let pos = TilePos {
            x: 33415,
            y: 31538,
            floor: -11,
        };
        let source = phase
            .tiles
            .iter()
            .find(|tile| (tile.0, tile.1, tile.2) == (pos.x, pos.y, 11))
            .expect("phase tile");
        assert_eq!(source.4, [1128]);
        let spell = maps.spell_tile(source).expect("phase spell facts");
        assert!(spell.flags().block_solid);
        assert_eq!(spell.ground_speed(), Some(0));
        assert!(map.publish_feroxa_phase(
            id(5),
            phase.phase,
            maps.capture_digest(),
            vec![FeroxaPhaseTile {
                position: pos,
                entries: vec![EntryFacts {
                    definition: MapDefinition::Terrain(std::num::NonZeroU32::MIN),
                    appearance_id: 1128,
                    terrain_kind: Some(TerrainKind::Ground),
                    blocks_projectile: spell.flags().block_projectile,
                    pickupable: false,
                    bound: false,
                    count: 1,
                    sub_type: 0,
                }],
                spell,
                no_logout: false,
                teleport: None,
            },]
        ));
        let mut items = SessionItemView::resume(Default::default()).with_map_view();
        let snapshot = SessionMapView::default()
            .snapshot(
                &mut items,
                &MapViewSource {
                    overlay: &map.overlay,
                    facts: &map.facts.pinned(),
                    content_generation: [1; 32],
                    reset_epoch: 0,
                },
                ActorPosition {
                    x: i32::from(pos.x),
                    y: i32::from(pos.y),
                    floor: i16::from(pos.floor),
                },
            )
            .expect("phase snapshot");
        let view = decode_world_map_snapshot(&snapshot.payload).expect("domain 17");
        let tile = view
            .tiles
            .iter()
            .find(|tile| tile.position == view.header.origin)
            .expect("phase ground");
        assert_eq!(tile.items[0].appearance_id, 1128);
        assert_eq!(tile.ground_speed, 0);
    }

    #[test]
    fn map_floor_a_bundle_step_climbs_a_stair_and_drops_through_a_hole() {
        let (mut runtime, mut states, cells, actor, session) = bundle_owner();
        let none = std::collections::BTreeSet::new();
        let mut step = |runtime: &mut ChannelRuntimeV1, direction| {
            step_in_channel(
                runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                direction,
                &none,
                None,
            )
        };
        assert_eq!(at(&mut runtime, actor), (0, 0, 8));
        // Onto the east stair at x 1: one step east and one floor up.
        let (_, duration) = step(&mut runtime, CardinalStep::East).unwrap();
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
        // SPEED-1: level 1 on 150 ground, 1000 x 150 / 278 -> 550 ms.
        assert_eq!(duration, Duration::from_millis(550));
        // Onto the hole at x 3: one floor down in place.
        step(&mut runtime, CardinalStep::East).unwrap();
        assert_eq!(at(&mut runtime, actor), (3, 0, 8));
        // A plain step keeps the floor.
        step(&mut runtime, CardinalStep::West).unwrap();
        assert_eq!(at(&mut runtime, actor), (2, 0, 8));
        // The stair works from its other side.
        step(&mut runtime, CardinalStep::West).unwrap();
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
        // A solid box, then the edge of the map, refuse and leave the actor in place.
        assert!(matches!(
            step(&mut runtime, CardinalStep::West),
            Err(MovementError::Blocked)
        ));
        assert!(matches!(
            step(&mut runtime, CardinalStep::North),
            Err(MovementError::Cell(
                crate::content::static_cell_engine::StaticCellEngineError::Absent
            ))
        ));
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
    }

    #[test]
    fn newhaven_teleport_a_bundle_step_onto_a_teleport_moves_the_actor() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        let none = std::collections::BTreeSet::new();
        let mut step = |runtime: &mut ChannelRuntimeV1, direction| {
            step_in_channel(
                runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                direction,
                &none,
                None,
            )
        };
        assert_eq!(at(&mut runtime, actor), (0, 0, 8));
        // Onto the forcefield at (0, 1): the actor ends on its destination, paced onto it.
        let (_, duration) = step(&mut runtime, CardinalStep::South).unwrap();
        assert_eq!(at(&mut runtime, actor), (5, 1, 8));
        assert_eq!(duration, Duration::from_millis(550));
        // A teleport whose destination a solid box blocks leaves the actor on the teleport.
        step(&mut runtime, CardinalStep::West).unwrap();
        assert_eq!(at(&mut runtime, actor), (4, 1, 8));
        // So does one whose destination tile the bundle lacks.
        step(&mut runtime, CardinalStep::West).unwrap();
        assert_eq!(at(&mut runtime, actor), (3, 1, 8));
    }

    #[test]
    fn bundle_teleport_landing_can_share_a_cell_with_a_creature() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        let landing = MovementLocalPosition {
            x: 5,
            y: 1,
            floor: 8,
        };
        let creature = runtime.admit_pinned_test_creature(landing).unwrap();
        let (after, _) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::South,
            &std::collections::BTreeSet::new(),
            None,
        )
        .unwrap();
        assert_eq!(after.position(), landing);
        assert_eq!(
            runtime.read_actor_position(creature).unwrap().position(),
            landing
        );
    }

    #[test]
    fn newhaven_teleport_a_step_onto_a_teleport_keeps_the_step_rules() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        // The proof carries the teleport destination, not the entered tile.
        let expected = runtime.borrow_movement_position().read(actor).unwrap();
        let destination = |pz_blocked| {
            let onto = crate::map::floor::prepare_bundle_step(
                &runtime,
                &cells,
                actor,
                session,
                expected,
                CardinalStep::South,
                pz_blocked,
                &std::collections::BTreeSet::new(),
            )
            .unwrap()
            .destination();
            (onto.x, onto.y, onto.floor)
        };
        assert_eq!(destination(false), (5, 1, 8));
        // WORLD-INTERACTION-0 §6.6: the destination is a protection-zone tile, so an actor under
        // a PZ block stays on the teleport tile.
        assert_eq!(destination(true), (0, 1, 8));
        // A door closed on the destination refuses the landing like a static block: the actor
        // stays on the teleport tile (Codex 4255311243).
        let closed = std::collections::BTreeSet::from([LogicalCell { x: 5, y: 1, z: 8 }]);
        assert!(
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                CardinalStep::South,
                &closed,
                None,
            )
            .is_ok()
        );
        assert_eq!(at(&mut runtime, actor), (0, 1, 8));
        // A player without control does not step onto it.
        runtime
            .record_control_loss(
                actor,
                session,
                crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: 100,
                },
            )
            .unwrap();
        assert!(!runtime.player_step_allowed(actor, session, (0, 1)));
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                CardinalStep::South,
                &std::collections::BTreeSet::new(),
                None,
            ),
            Err(MovementError::NotQualified)
        ));
        let expected = runtime.borrow_movement_position().read(actor).unwrap();
        assert!(
            crate::map::floor::prepare_bundle_step(
                &runtime,
                &cells,
                actor,
                session,
                expected,
                CardinalStep::South,
                false,
                &std::collections::BTreeSet::new(),
            )
            .is_err()
        );
        assert_eq!(at(&mut runtime, actor), (0, 1, 8));
    }

    #[test]
    fn newhaven_teleport_a_closed_door_on_the_entered_teleport_tile_blocks_the_step() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        // The entered tile (0, 1, 8) is a teleport whose destination is open, yet a door closed
        // on the entered tile itself refuses the step (Codex 4264376553).
        let closed = std::collections::BTreeSet::from([LogicalCell { x: 0, y: 1, z: 8 }]);
        let before = at(&mut runtime, actor);
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                CardinalStep::South,
                &closed,
                None,
            ),
            Err(MovementError::Blocked)
        ));
        assert_eq!(at(&mut runtime, actor), before);
    }

    #[test]
    fn newhaven_teleport_a_closed_door_on_the_floor_change_landing_blocks_the_step() {
        let (mut runtime, mut states, cells, actor, session) = bundle_owner();
        // The stair resolves onto (2, 0, 7); a door closed there refuses the step before any
        // teleport on that tile applies (WORLD-INTERACTION-0 §6.6, Codex review of 49fc686).
        let closed = std::collections::BTreeSet::from([LogicalCell { x: 2, y: 0, z: 7 }]);
        let before = at(&mut runtime, actor);
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                CardinalStep::East,
                &closed,
                None,
            ),
            Err(MovementError::Blocked)
        ));
        assert_eq!(at(&mut runtime, actor), before);
    }

    #[test]
    fn map_floor_an_initialized_player_changes_floors_at_its_own_speed() {
        let (mut runtime, mut states, cells, actor, session) = bundle_owner();
        let facts = CharacterCastFacts {
            vocation: crate::spell::Vocation::Knight,
            level: 291,
            magic_level: 10,
            max_health: 1000,
            max_mana: 500,
            max_soul: 100,
        };
        states
            .initialize(
                &runtime,
                actor,
                session,
                facts,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        let (_, duration) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::East,
            &std::collections::BTreeSet::new(),
            None,
        )
        .unwrap();
        // Base speed 400 on 150 ground: 200 ms.
        assert_eq!(duration, Duration::from_millis(200));
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
    }

    #[test]
    fn map_floor_a_proof_is_bound_to_the_position_it_was_made_for() {
        let (mut runtime, mut states, cells, actor, session) = bundle_owner();
        let expected = runtime.borrow_movement_position().read(actor).unwrap();
        let no_doors = std::collections::BTreeSet::new();
        let proof = crate::map::floor::prepare_bundle_step(
            &runtime,
            &cells,
            actor,
            session,
            expected,
            CardinalStep::East,
            false,
            &no_doors,
        )
        .unwrap();
        assert_eq!(proof.destination().floor, 7);
        // The actor steps elsewhere first: the old proof no longer commits.
        step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::South,
            &std::collections::BTreeSet::new(),
            None,
        )
        .unwrap_err();
        step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::West,
            &std::collections::BTreeSet::new(),
            None,
        )
        .unwrap_err();
        // Move for real, then replay the stale proof.
        step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::East,
            &std::collections::BTreeSet::new(),
            None,
        )
        .unwrap();
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
        assert!(runtime.commit_source_step(proof).is_err());
        assert_eq!(at(&mut runtime, actor), (2, 0, 7));
    }

    #[test]
    fn real_first_entry_without_spell_state_keeps_baseline_and_door_blocking() {
        let (mut runtime, mut states, room, actor, session) = owner();
        let blocked = std::collections::BTreeSet::from([LogicalCell { x: 1, y: 0, z: 0 }]);
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                room.movement_cells(),
                actor,
                session,
                0,
                CardinalStep::East,
                &blocked,
                None
            ),
            Err(MovementError::Blocked)
        ));
        let empty = std::collections::BTreeSet::new();
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                room.movement_cells(),
                actor,
                session,
                0,
                CardinalStep::East,
                &empty,
                None
            ),
            // SPEED-1: level 1 on 150 ground, 1000 × 150 / 278 → 550 ms.
            Ok((_, duration)) if duration == Duration::from_millis(550)
        ));
        assert!(states.actors.is_empty());
        assert_eq!(
            runtime
                .borrow_movement_position()
                .read(actor)
                .unwrap()
                .position()
                .x,
            1
        );
    }

    #[test]
    fn actor_motion_forecast_matches_real_step_and_riding_is_independent() {
        let (mut runtime, mut states, room, actor, session) = owner();
        let empty = std::collections::BTreeSet::new();
        let forecast = prewalk_forecast(
            &runtime,
            &states,
            room.movement_cells(),
            actor,
            session,
            0,
            None,
            &empty,
        );
        assert_eq!(forecast[1], 550);
        let blocked = std::collections::BTreeSet::from([LogicalCell { x: 1, y: 0, z: 0 }]);
        assert_eq!(
            prewalk_forecast(
                &runtime,
                &states,
                room.movement_cells(),
                actor,
                session,
                0,
                None,
                &blocked
            )[1],
            0
        );
        assert_eq!(runtime.actor_motion(actor).unwrap().2, 0);
        let wrong = GameSessionId::decode(&id(99)).unwrap();
        assert!(runtime.set_riding(actor, wrong, 139, 10).is_err());
        runtime.set_riding(actor, session, 139, 10).unwrap();
        assert_eq!(runtime.actor_motion(actor).unwrap().2, 139);
        let riding = prewalk_forecast(
            &runtime,
            &states,
            room.movement_cells(),
            actor,
            session,
            0,
            None,
            &empty,
        );
        let (snapshot, duration) = step_in_channel(
            &mut runtime,
            &mut states,
            room.movement_cells(),
            actor,
            session,
            0,
            CardinalStep::East,
            &empty,
            None,
        )
        .unwrap();
        assert_eq!(u128::from(riding[1]), duration.as_millis());
        assert!(riding[1] < forecast[1]);
        let motion = runtime.actor_motion(actor).unwrap();
        assert_eq!(
            (motion.0, motion.1),
            (snapshot.last_translation_revision(), riding[1])
        );
        runtime.set_riding(actor, session, 0, 0).unwrap();
        assert_eq!(runtime.actor_motion(actor).unwrap().2, 0);
    }

    #[test]
    fn prewalk_forecast_is_zero_while_pending_spell_commit() {
        let (mut runtime, mut states, room, actor, session) = owner();
        let empty = std::collections::BTreeSet::new();
        let forecast = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| {
            prewalk_forecast(
                runtime,
                states,
                room.movement_cells(),
                actor,
                session,
                1,
                None,
                &empty,
            )
        };
        assert!(forecast(&runtime, &states)[1] > 0);
        states.enchanting_pending.push((actor, session));
        assert_eq!(forecast(&runtime, &states), [0; 8]);
        assert!(matches!(
            states.step_with_non_player_field_contact(
                &mut runtime,
                room.movement_cells(),
                actor,
                session,
                1,
                CardinalStep::East,
                &empty,
                None,
                None,
                None,
                &|| 1,
            ),
            Err(MovementError::NotQualified)
        ));
        assert_eq!(at(&mut runtime, actor), (0, 0, 0));
    }

    #[test]
    fn prewalk_forecast_matches_drunk_step_owner() {
        use oteryn_gameplay_domain::domain::condition::{ConditionValues, StatusKind};
        use oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionDefinition, ConditionSourceKind,
        };
        use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
        let (mut runtime, mut states, room, actor, session) = owner();
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: crate::spell::Vocation::Knight,
                    level: 8,
                    magic_level: 0,
                    max_health: 150,
                    max_mana: 50,
                    max_soul: 100,
                },
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        let definition = ConditionDefinition::new(
            "fixture.drunk",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Drunk,
                duration_ms: 1000,
            },
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        states
            .get_mut(&runtime, actor, session)
            .unwrap()
            .conditions
            .apply(
                &definition,
                Some("fixture:drunk".into()),
                ConditionSourceKind::Field,
                &[],
                &ApplicationFacts {
                    now: 1,
                    base_speed: 100,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([77; 16]),
                },
            )
            .unwrap();
        let empty = std::collections::BTreeSet::new();
        assert_eq!(
            prewalk_forecast(
                &runtime,
                &states,
                room.movement_cells(),
                actor,
                session,
                1,
                None,
                &empty
            ),
            [0; 8],
        );

        use crate::gameplay_transport::paced_movement::drunk::admitted_direction;
        use oteryn_protocol_oteryn::world_spatial::StepDirection;
        let redirected = (0..128).any(|_| {
            admitted_direction(
                &mut runtime,
                &states,
                actor,
                session,
                StepDirection::West,
                1,
            ) == (StepDirection::East, true)
        });
        assert!(
            redirected,
            "the ordinary Drunk owner must steer a request east"
        );
        states
            .step_with_non_player_field_contact(
                &mut runtime,
                room.movement_cells(),
                actor,
                session,
                1,
                CardinalStep::East,
                &empty,
                None,
                None,
                None,
                &|| 1,
            )
            .unwrap();
        assert_eq!(at(&mut runtime, actor), (1, 0, 0));
    }

    #[test]
    fn bundle_pz_prewalk_forecast_matches_step_onto_player() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        let other_session = GameSessionId::decode(&id(5)).unwrap();
        let reservation = runtime.reserve_fresh_session(other_session).unwrap();
        let other = runtime.commit_fresh_session(reservation).unwrap();
        runtime.initialize_first_entry_position(other).unwrap();
        let empty = std::collections::BTreeSet::new();
        let mut step = |actor, session, direction| {
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                1,
                direction,
                &empty,
                None,
            )
            .unwrap()
        };
        step(actor, session, CardinalStep::South);
        step(actor, session, CardinalStep::North);
        let (occupied, _) = step(other, other_session, CardinalStep::South);

        let forecast =
            prewalk_forecast(&runtime, &states, &cells, actor, session, 1, None, &empty)[2];
        assert!(forecast > 0);
        let (after, duration) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            CardinalStep::South,
            &empty,
            None,
        )
        .unwrap();
        assert_eq!(after.position(), occupied.position());
        assert_eq!(u128::from(forecast), duration.as_millis());
    }

    #[test]
    fn actor_motion_teleport_is_not_a_walk_receipt_or_prewalk_destination() {
        let (mut runtime, mut states, cells, actor, session) =
            bundle_owner_of(crate::map::boot::tests::teleport_bundle);
        let empty = std::collections::BTreeSet::new();
        assert_eq!(
            prewalk_forecast(&runtime, &states, &cells, actor, session, 0, None, &empty)[2],
            0
        );
        let (snapshot, _) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            0,
            CardinalStep::South,
            &empty,
            None,
        )
        .unwrap();
        let motion = runtime.actor_motion(actor).unwrap();
        assert_eq!(motion.0, snapshot.last_translation_revision());
        assert_eq!(motion.1, 0);
    }
    #[test]
    fn initialized_player_on_engineering_ground_is_paced_from_its_base_speed() {
        let (mut runtime, mut states, room, actor, session) = owner();
        let facts = CharacterCastFacts {
            vocation: crate::spell::Vocation::Knight,
            level: 291,
            magic_level: 10,
            max_health: 1000,
            max_mana: 500,
            max_soul: 100,
        };
        states
            .initialize(
                &runtime,
                actor,
                session,
                facts,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                room.movement_cells(),
                actor,
                session,
                1,
                CardinalStep::East,
                &std::collections::BTreeSet::new(),
                None
            ),
            // Base speed 400 on 150 ground: 200 ms.
            Ok((_, duration)) if duration == Duration::from_millis(200)
        ));
    }
    #[test]
    fn actual_speed_condition_enters_the_effective_speed_of_the_paced_step() {
        let (mut runtime, mut states, room, actor, session) = owner();
        let facts = CharacterCastFacts {
            vocation: crate::spell::Vocation::Knight,
            level: 291,
            magic_level: 10,
            max_health: 1000,
            max_mana: 500,
            max_soul: 100,
        };
        states
            .initialize(
                &runtime,
                actor,
                session,
                facts,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/native-spell-profiles.json"
        ))
        .unwrap();
        let row = document["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Haste")
            .unwrap();
        let spell = crate::spell::native::spell_from_bundle(
            &serde_json::json!({"spell":row["spell"]}),
            &row["dependencies"],
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let application = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now: 0,
            base_speed: 400,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([2; 16]),
        };
        crate::spell::companion_execution::stage_haste(
            states.get_mut(&runtime, actor, session).unwrap(),
            &spell,
            &[],
            actor,
            &application,
            0,
        )
        .unwrap();
        let state = states.get(&runtime, actor, session).unwrap();
        let hasted = spell_state_speed(&runtime, state, actor, session, 1, None, false).unwrap();
        assert!(hasted > 400, "{hasted}");
        // On qualified source ground the equipment speed must come from its owner.
        assert_eq!(
            spell_state_speed(&runtime, state, actor, session, 1, None, true),
            None
        );
        let expected = crate::movement::speed::player_step_duration(
            &EngineeringGroundSpeed,
            LogicalCell { x: 1, y: 0, z: 0 },
            hasted,
        )
        .unwrap();
        assert!(matches!(
            step_in_channel(
                &mut runtime,
                &mut states,
                room.movement_cells(),
                actor,
                session,
                1,
                CardinalStep::East,
                &std::collections::BTreeSet::new(),
                None
            ),
            Ok((_, duration)) if duration == expected
        ));
    }
    #[path = "../floor_exhaust_tests.rs"]
    mod floor_exhaust;
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(in crate::gameplay_transport) mod creature_field_step_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    pub(in crate::gameplay_transport) fn ready() -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        crate::content::QualifiedNativeEntryRoom,
        ExactActorRef,
        GameSessionId,
    ) {
        let (runtime, mut states, room, actor, session) = super::tests::owner();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Knight,
                    level: 291,
                    magic_level: 10,
                    max_health: 1000,
                    max_mana: 500,
                    max_soul: 100,
                },
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        (runtime, states, room, actor, session)
    }
    pub(in crate::gameplay_transport) fn contact(
        runtime: &ChannelRuntimeV1,
    ) -> super::super::NonPlayerFieldContact {
        // Real immutable qualified field recipe, actual Player/movement owner fixture.
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/native-field-profiles.json"
        ))
        .unwrap();
        let recipe = catalog["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                serde_json::from_value::<
                    oteryn_gameplay_content::content::field_condition::QualifiedFieldCondition,
                >(v.clone())
                .unwrap()
            })
            .find(|r| r.source.server == "canary" && r.source.server_item_id == 2118)
            .unwrap();
        let values = recipe.condition_values().unwrap().unwrap();
        super::super::NonPlayerFieldContact {
            origin: super::super::NonPlayerFieldOrigin::Creature,
            source: "creature:field:owner-component-fixture".into(),
            definition:
                oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                    "native.field.i2118",
                    1,
                    values,
                )
                .unwrap(),
            element: recipe.element().unwrap(),
            content: runtime.content_pin().server_artifact_digest(),
        }
    }
    #[test]
    fn actual_step_and_creature_field_initial_hp_dot_publish_together() {
        let (mut runtime, mut states, room, actor, session) = ready();
        let field = contact(&runtime);
        let before = states.get(&runtime, actor, session).unwrap().clone();
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    0,
                    CardinalStep::East,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                    Some(field),
                    &|| 0,
                )
                .is_ok()
        );
        let next = states.get(&runtime, actor, session).unwrap();
        assert!(next.vitals().health < before.vitals().health);
        assert_eq!(next.revision(), before.revision() + 1);
        assert!(
            next.owned_conditions()
                .instances()
                .iter()
                .any(|i| i.provenance().source_kind
                    == oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::Creature)
        );
        assert_eq!(runtime.read_actor_position(actor).unwrap().position().x, 1);
    }
    #[test]
    fn creature_field_lethal_step_retains_creature_final_blow() {
        let (mut runtime, mut states, room, actor, session) = ready();
        let field = contact(&runtime);
        states
            .get_mut(&runtime, actor, session)
            .unwrap()
            .restore_saved_vitals(1, 0);
        states
            .step_with_non_player_field_contact(
                &mut runtime,
                room.movement_cells(),
                actor,
                session,
                0,
                CardinalStep::East,
                &std::collections::BTreeSet::new(),
                None,
                None,
                Some(field),
                &|| 0,
            )
            .unwrap();
        let death = states.player_death(&runtime, actor, session).unwrap();
        assert_eq!(
            death.public_cause,
            Some(crate::durability::character_death::PublicDeathCause::UnidentifiedCreature),
        );
    }

    #[test]
    fn blocked_step_leaves_initial_hp_condition_cursor_and_position_unchanged() {
        let (mut runtime, mut states, room, actor, session) = ready();
        let field = contact(&runtime);
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let position = runtime.read_actor_position(actor).unwrap();
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    0,
                    CardinalStep::East,
                    &std::collections::BTreeSet::from([LogicalCell { x: 1, y: 0, z: 0 }]),
                    None,
                    None,
                    Some(field),
                    &|| 0,
                )
                .is_err()
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&before));
        assert_eq!(runtime.read_actor_position(actor).unwrap(), position);
        assert!(states.deaths.is_empty());
    }
    #[test]
    fn older_field_contact_clock_refuses_before_next_position_or_hp_publication() {
        let (mut runtime, mut states, room, actor, session) = ready();
        let field = contact(&runtime);
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    10,
                    CardinalStep::East,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                    Some(field),
                    &|| 10,
                )
                .is_ok()
        );
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let position = runtime.read_actor_position(actor).unwrap();
        let field = contact(&runtime);
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    0,
                    CardinalStep::West,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                    Some(field),
                    &|| 0,
                )
                .is_err()
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&before));
        assert_eq!(runtime.read_actor_position(actor).unwrap(), position);
        assert!(states.deaths.is_empty());
    }
    #[test]
    fn failed_lethal_mint_does_not_move_or_install_dot_then_retry_mints_one_actual_death() {
        let (mut runtime, mut states, room, actor, session) = ready();
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let (next, _) =
            crate::spell::actor_conditions::stage_creature_hit(&before, 999, 0).unwrap();
        let index = states.index(actor, session).unwrap();
        states.actors[index].2 = next;
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let position = runtime.read_actor_position(actor).unwrap();
        let mint = states.mint_death;
        states.mint_death = || None;
        let field = contact(&runtime);
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    0,
                    CardinalStep::East,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                    Some(field),
                    &|| 0,
                )
                .is_err()
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&before));
        assert_eq!(runtime.read_actor_position(actor).unwrap(), position);
        assert!(states.deaths.is_empty());
        states.mint_death = mint;
        let field = contact(&runtime);
        assert!(
            states
                .step_with_non_player_field_contact(
                    &mut runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    0,
                    CardinalStep::East,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                    Some(field),
                    &|| 0,
                )
                .is_ok()
        );
        assert_eq!(states.deaths.len(), 1);
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .unwrap()
                .vitals()
                .health,
            0
        );
        assert!(
            states
                .get(&runtime, actor, session)
                .unwrap()
                .owned_conditions()
                .instances()
                .is_empty()
        );
    }
}
