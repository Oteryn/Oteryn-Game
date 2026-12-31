//! Core part of `gameplay_transport::map_door`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
use super::command_write::current_command;
use super::connection::EarnedNotice;
use super::connection::UseOutcome;
use super::world_map::MapTargetRefusal;
use super::world_map::MapViewSource;
use super::world_map::resolve_map_target;
use crate::content::NativeEntryMovementCells;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CommandRef;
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

/// The words of a closed gated door that refuses a player (Crystal level_door.lua:30,
/// quest_door.lua:22).
pub const fn gate_refusal(requirement: crate::map::door::DoorEntryRequirement) -> &'static str {
    match requirement {
        crate::map::door::DoorEntryRequirement::Level(_) => "Only the worthy may pass.",
        _ => "The door seems to be sealed against unwanted intruders.",
    }
}

/// Crystal `SOUND_EFFECT_TYPE_ACTION_OPEN_DOOR` and `_CLOSE_DOOR` (creatures_definitions.hpp:1311).
const fn door_sound(open: bool) -> u16 {
    if open { 2674 } else { 2675 }
}

/// Plays the sound of a door that a USE opened or closed (key_door.lua:29-40).
pub fn play_door_sound(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    door: TilePos,
    open: bool,
) {
    let at = MovementLocalPosition {
        x: i32::from(door.x),
        y: i32::from(door.y),
        floor: -i16::from(door.floor),
    };
    states
        .sounds
        .record(runtime, actor, at, door_sound(open), 0);
}

/// Plays the sound of a door that a key opened. A door that still waits for its quest write is
/// silent. Closing by key makes no sound (key_door.lua:54-63).
pub fn play_key_opening(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    facts: &BundleFacts,
    opening: KeyDoorOpening,
) {
    if facts.doors().open_at(opening.placement_key())
        && let Some((door, _)) = crate::map::view::placement_of(opening.placement_key())
    {
        play_door_sound(states, runtime, actor, door, true);
    }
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

/// `WORLDINT0-RL-02`: the per-actor `world_action` cooldown.
pub const WORLD_ACTION_COOLDOWN: std::time::Duration =
    std::time::Duration::from_millis(super::item_use::WORLD_ACTION_MS);

/// The per-actor cooldown for a fresh World USE-WITH action.
pub const WORLD_USE_WITH_COOLDOWN: std::time::Duration =
    std::time::Duration::from_secs(super::item_use::WORLD_USE_WITH_SECONDS);

/// `WORLDINT0-RL-08`: world interactions admitted per Channel per owner turn.
pub const WORLD_ACTIONS_PER_TURN: u32 = 512;

/// Crystal 201189f config.lua.dist:469 and game.cpp:11325-11396: 500 - 10 ms.
/// PR #2771 ANSWER6544165094 exempts the two read-only native panel projections.
const WHEEL_EX_ACTION_COOLDOWN: std::time::Duration =
    std::time::Duration::from_millis(super::item_use::WHEEL_ACTION_MS);

/// One running clock: whose it is, when it started and the wire command that started it.
#[derive(Debug)]
pub struct Started<T> {
    who: T,
    pub at: std::time::Duration,
    pub command: Option<CommandRef>,
}

/// Drops the clocks that ran out and tells whether `who` may act: `None` without a running
/// clock, and otherwise whether the running clock belongs to this same command.
fn running<T: PartialEq>(
    clocks: &mut Vec<Started<T>>,
    who: &T,
    now: std::time::Duration,
    cooldown: std::time::Duration,
    command: Option<CommandRef>,
) -> Option<bool> {
    clocks.retain(|clock| now.saturating_sub(clock.at) < cooldown);
    clocks
        .iter()
        .find(|clock| clock.who == *who)
        .map(|clock| command.is_some() && clock.command == command)
}

/// The world-interaction admission gate of one Channel (`WORLD_INTERACTION0` §3.4): the
/// `world_action` cooldown per actor, started at admission and kept after a refused act, and the
/// per-owner-turn cap. A refused act is `EXHAUSTED`, queues nothing and changes nothing.
///
/// A command that met a busy database is parked and runs again from its start. It is still the
/// one act that was admitted, so the clocks that it started itself do not refuse it.
#[derive(Debug, Default)]
pub struct WorldActionGate {
    pub started: Vec<Started<ExactActorRef>>,
    pub use_with_started: Vec<Started<ExactActorRef>>,
    /// One shared ExAction clock for a session's fresh Wheel and Atelier mutations.
    /// Kept separate from the existing 200 ms world-action and jewelry clocks.
    pub wheel_mutations: Vec<Started<GameSessionId>>,
    /// D3: necklace and ring equip clocks are independent of ordinary actions.
    pub jewelry: Vec<(ExactActorRef, u8, std::time::Duration)>,
    /// Interactions admitted since the owner's current turn began ([`Self::begin_turn`]).
    pub admitted: u32,
}

impl WorldActionGate {
    /// Called synchronously only after an immutable receipt lookup misses. Refused
    /// fresh attempts keep the source interval, while an exhausted attempt does not
    /// extend it. Exact replay and read-only panel projections never call this.
    pub fn admit_wheel_mutation(
        &mut self,
        session: crate::foundation::GameSessionId,
        now: std::time::Duration,
    ) -> bool {
        let command = current_command();
        if let Some(own) = running(
            &mut self.wheel_mutations,
            &session,
            now,
            WHEEL_EX_ACTION_COOLDOWN,
            command,
        ) {
            return own;
        }
        self.wheel_mutations.push(Started {
            who: session,
            at: now,
            command,
        });
        true
    }

    /// Canary 52550d5e game.cpp:4171-4190,4272-4278: jewelry refuses; other
    /// hotkey slots wait for the shared action clock. Slot codes are the durable ABI.
    pub fn equip_delay(
        &self,
        actor: ExactActorRef,
        slot: u8,
        now: std::time::Duration,
    ) -> Option<std::time::Duration> {
        let at = if matches!(slot, 7 | 8) {
            self.jewelry
                .iter()
                .find(|(who, kind, _)| *who == actor && *kind == slot)
                .map(|(_, _, at)| *at)
        } else {
            self.started
                .iter()
                .find(|clock| clock.who == actor)
                .map(|clock| clock.at)
        }?;
        (at + WORLD_ACTION_COOLDOWN)
            .checked_sub(now)
            .filter(|delay| !delay.is_zero())
    }

    /// Called only after the equipment receipt commits; refusals never start a timer.
    pub fn equip_committed(&mut self, actor: ExactActorRef, slot: u8, now: std::time::Duration) {
        if matches!(slot, 7 | 8) {
            self.jewelry.retain(|(who, kind, at)| {
                now.saturating_sub(*at) < WORLD_ACTION_COOLDOWN && (*who != actor || *kind != slot)
            });
            self.jewelry.push((actor, slot, now));
        } else {
            self.started.retain(|clock| {
                now.saturating_sub(clock.at) < WORLD_ACTION_COOLDOWN && clock.who != actor
            });
            self.started.push(Started {
                who: actor,
                at: now,
                command: None,
            });
        }
    }

    /// Starts a new owner turn: the Channel owner calls it once per owner pass
    /// (`run_source_owner_cycles`), so the cap counts in the owner's own turns and not in
    /// elapsed wall time (FND-03 defines no fixed quantum).
    pub fn begin_turn(&mut self) {
        self.admitted = 0;
    }

    /// Admits a fresh World USE-WITH using its one-second actor clock and the shared turn cap.
    pub fn admit_use_with(&mut self, actor: ExactActorRef, now: std::time::Duration) -> bool {
        let command = current_command();
        if let Some(own) = running(
            &mut self.use_with_started,
            &actor,
            now,
            WORLD_USE_WITH_COOLDOWN,
            command,
        ) {
            return own;
        }
        if self.admitted >= WORLD_ACTIONS_PER_TURN {
            return false;
        }
        self.admitted += 1;
        self.use_with_started.push(Started {
            who: actor,
            at: now,
            command,
        });
        true
    }

    /// Admits one `USE` of `actor` at owner-clock time `now`, or refuses it.
    pub fn admit(&mut self, actor: ExactActorRef, now: std::time::Duration) -> bool {
        let command = current_command();
        if let Some(own) = running(
            &mut self.started,
            &actor,
            now,
            WORLD_ACTION_COOLDOWN,
            command,
        ) {
            return own;
        }
        if self.admitted >= WORLD_ACTIONS_PER_TURN {
            return false;
        }
        self.admitted += 1;
        self.started.push(Started {
            who: actor,
            at: now,
            command,
        });
        true
    }
}

#[cfg(test)]
mod cue_tests {
    use super::{door_sound, gate_refusal};
    use crate::map::door::DoorEntryRequirement;

    #[test]
    fn a_gated_door_names_its_refusal_and_a_door_its_sound() {
        assert_eq!(
            gate_refusal(DoorEntryRequirement::Level(50)),
            "Only the worthy may pass."
        );
        for sealed in [
            DoorEntryRequirement::Storage(7),
            DoorEntryRequirement::MissingAction,
        ] {
            assert_eq!(
                gate_refusal(sealed),
                "The door seems to be sealed against unwanted intruders."
            );
        }
        assert_eq!((door_sound(true), door_sound(false)), (2674, 2675));
    }
}
