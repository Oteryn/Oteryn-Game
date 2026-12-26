//! Core part of `gameplay_transport::map_door`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
use super::connection::EarnedNotice;
use super::connection::UseOutcome;
use super::world_map::MapTargetRefusal;
use super::world_map::MapViewSource;
use super::world_map::resolve_map_target;
use crate::content::NativeEntryMovementCells;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use crate::map::boot::BundleMap;
use crate::map::door::DoorUse;
use crate::map::door::KeyDoorOpening;
use crate::map::door::KeyDoorOpeningDecision;
use crate::map::facts::BundleFacts;
use crate::map::overlay::ChannelOverlay;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        committed: None,
        earned: EarnedNotice::NoneEarned,
        reward_granted: None,
        gate_message_id: None,
        potion_utterance: None,
        refusal_detail: None,
    }
}

/// Whether `actor` can reach a door at `door`: same floor, Chebyshev distance <= 1.
pub fn reachable(actor: TilePos, door: TilePos) -> bool {
    actor.floor == door.floor && actor.x.abs_diff(door.x) <= 1 && actor.y.abs_diff(door.y) <= 1
}

/// Whether a live actor stands on `door`: the acting actor on `actor_tile`, or any other actor
/// the Channel's own collision census counts (Codex 4238971357, 4239177729): committed players,
/// live creatures, placed NPCs, a companion reserved for an unresolved spawn and a pending
/// relocation's destination. A census that cannot read a position fails closed (occupied), as
/// movement does.
pub fn doorway_occupied(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    actor_tile: TilePos,
    door: TilePos,
) -> bool {
    if door == actor_tile {
        return true;
    }
    // The native floor is the runtime's legacy `z` negated.
    let cell = MovementLocalPosition {
        x: i32::from(door.x),
        y: i32::from(door.y),
        floor: i16::from(door.floor).saturating_neg(),
    };
    // The issuer's own unresolved relocation into the doorway (Codex 4240828401): the census
    // above skips the issuer's slot, so a later COMMIT would land it on a solid tile.
    runtime
        .reserved_into_by_own_pending(actor, cell)
        .unwrap_or(true)
        || runtime
            .position_occupied_by_other(actor, cell)
            .unwrap_or(true)
}

/// Resolves the same map target, revision and reach for every native door use.
fn use_resolved_door(
    overlay: &ChannelOverlay,
    facts: &BundleFacts,
    content_generation: [u8; 32],
    actor: TilePos,
    target: &WorldObjectTarget,
    commit: impl FnOnce(u64, TilePos) -> UseOutcome,
) -> UseOutcome {
    let source = MapViewSource {
        overlay,
        facts,
        content_generation,
        reset_epoch: 0,
    };
    let resolved = match resolve_map_target(&source, target, |_| None::<()>) {
        Ok(resolved) => resolved,
        Err(MapTargetRefusal::StateRevisionMismatch) => {
            return outcome(UseDisposition::StaleState);
        }
        Err(MapTargetRefusal::Use(disposition)) => return outcome(disposition),
    };
    let doors = facts.doors();
    if !doors.contains(resolved.placement_key) {
        return outcome(UseDisposition::NothingToUse);
    }
    if !reachable(actor, resolved.pos) {
        // PARITY-REFUSAL-DETAIL-1: Canary `canUse` names the floor of a door on another one.
        return UseOutcome {
            refusal_detail: RefusalDetail::of_floors(
                i32::from(actor.floor),
                i32::from(resolved.pos.floor),
            ),
            ..outcome(UseDisposition::TooFar)
        };
    }
    commit(resolved.placement_key, resolved.pos)
}

/// Gated-door USE moves the authorized player onto the newly open doorway in
/// the same owner turn. If the relocation or door CAS fails, neither commits.
#[allow(
    clippy::too_many_arguments,
    reason = "the move and door toggle bind the same current owner inputs"
)]
pub fn use_owned_door(
    map: &BundleMap,
    cells: &NativeEntryMovementCells,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    actor_tile: TilePos,
    states: &ChannelSpellStates,
    quest_storage_met: bool,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    target: &WorldObjectTarget,
    authorize_step: impl FnOnce() -> bool,
) -> UseOutcome {
    let actor_level = states
        .get(runtime, actor, session)
        .map_or(0, |state| state.character_facts().level);
    let doors = map.facts.doors();
    use_resolved_door(
        &map.overlay,
        &map.facts,
        runtime.content_pin().client_artifact_digest(),
        actor_tile,
        target,
        |key, pos| {
            let occupied = map.overlay.has_added_item(pos)
                || doorway_occupied(runtime, actor, actor_tile, pos);
            if doors.opening_requirement(key).is_some_and(|requirement| {
                use crate::map::door::DoorEntryRequirement;
                match requirement {
                    DoorEntryRequirement::Level(level) => actor_level >= level,
                    DoorEntryRequirement::Storage(_) => quest_storage_met,
                    DoorEntryRequirement::MissingAction | DoorEntryRequirement::WalkBack => false,
                }
            }) {
                if (pos != actor_tile && occupied) || map.overlay.has_added_item(pos) {
                    return outcome(UseDisposition::NotPossible);
                }
                if states.has_pending_spell_commit(actor, session) {
                    return UseOutcome::rejected();
                }
                let pz_blocked = super::pvp_live::pz_blocked(states, actor, session, now);
                let Ok(proof) = crate::map::floor::prepare_quest_door_opening(
                    runtime, cells, map, actor, session, expected, key, pz_blocked,
                ) else {
                    return outcome(UseDisposition::NotPossible);
                };
                if !authorize_step() {
                    return UseOutcome::rejected();
                }
                let moved = runtime.commit_source_step_and_project(proof, || {
                    matches!(
                        doors.toggle(
                            key,
                            target.expected_revision,
                            false,
                            actor_level,
                            quest_storage_met
                        ),
                        Some(DoorUse::Toggled { open: true, .. })
                    )
                });
                return if moved.is_ok() {
                    outcome(UseDisposition::Committed)
                } else {
                    UseOutcome::rejected()
                };
            }
            door_result(doors.toggle(
                key,
                target.expected_revision,
                occupied,
                actor_level,
                quest_storage_met,
            ))
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn use_door(
    overlay: &ChannelOverlay,
    facts: &BundleFacts,
    content_generation: [u8; 32],
    actor: TilePos,
    occupied: impl FnOnce(TilePos) -> bool,
    actor_level: u32,
    quest_storage_met: bool,
    target: &WorldObjectTarget,
) -> UseOutcome {
    use_resolved_door(
        overlay,
        facts,
        content_generation,
        actor,
        target,
        |key, pos| {
            door_result(facts.doors().toggle(
                key,
                target.expected_revision,
                occupied(pos),
                actor_level,
                quest_storage_met,
            ))
        },
    )
}

fn door_result(result: Option<DoorUse>) -> UseOutcome {
    match result {
        Some(DoorUse::Toggled { .. }) => outcome(UseDisposition::Committed),
        Some(DoorUse::Locked) => outcome(UseDisposition::Locked),
        Some(DoorUse::Stale) => outcome(UseDisposition::StaleState),
        Some(DoorUse::Occupied) => outcome(UseDisposition::Occupied),
        None => outcome(UseDisposition::NothingToUse),
    }
}

/// Uses a source-authored key action id on a door target.
#[cfg(any(test, feature = "test-support"))]
pub fn use_key_observed(
    overlay: &ChannelOverlay,
    facts: &BundleFacts,
    content_generation: [u8; 32],
    actor: TilePos,
    key_action: u16,
    target: &WorldObjectTarget,
    admit: impl FnOnce() -> bool,
) -> (UseOutcome, Option<KeyDoorOpening>) {
    use_key_checked(
        overlay,
        facts,
        content_generation,
        actor,
        key_action,
        target,
        (|pos| pos == actor, admit, |_| KeyDoorOpeningDecision::Open),
    )
}

pub fn use_key_checked(
    overlay: &ChannelOverlay,
    facts: &BundleFacts,
    content_generation: [u8; 32],
    actor: TilePos,
    key_action: u16,
    target: &WorldObjectTarget,
    (occupied, admit, before_open): (
        impl FnOnce(TilePos) -> bool,
        impl FnOnce() -> bool,
        impl FnOnce(KeyDoorOpening) -> KeyDoorOpeningDecision,
    ),
) -> (UseOutcome, Option<KeyDoorOpening>) {
    let mut opening = None;
    let result = use_resolved_door(
        overlay,
        facts,
        content_generation,
        actor,
        target,
        |key, pos| {
            if !admit() {
                return outcome(UseDisposition::Exhausted);
            }
            let (used, observed) = facts.doors().use_key_with_opening(
                key,
                target.expected_revision,
                key_action,
                overlay.has_added_item(pos) || occupied(pos),
                before_open,
            );
            opening = observed;
            match used {
                Some(DoorUse::Locked) => outcome(UseDisposition::KeyMismatch),
                _ => door_result(used),
            }
        },
    );
    (result, opening)
}
