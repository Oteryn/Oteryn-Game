//! MAP-DOOR-1: one `USE_INTENT` on a door of a bundle World (decision
//! `OTERYN_GAME_WORLD_INTERACTION0_DOORS_LEVERS_FIELDS_AND_WORLD_CLOCK_DECISION` §4).
//!
//! The client names a base entry by the 40-byte map target and the object revision it last saw
//! (`WorldObjectTargetV1`, contract §4). The server resolves the target, reaches it (same floor,
//! Chebyshev distance <= 1 from the door's tile) and toggles the door's state once, refusing to
//! close a door whose tile an actor stands on. The new state reaches every session through the
//! next map view update (the connection loop refreshes it every 250 ms and after its own steps);
//! the overlay stays empty (MAP track packets §1.2), so a commit sends no domain 2 delta.

use super::command_write::current_command;
use super::connection::{EarnedNotice, UseOutcome};
use super::world_map::{MapTargetRefusal, MapViewSource, resolve_map_target};
use crate::content::NativeEntryMovementCells;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    MovementPositionSnapshot,
};
use crate::map::boot::BundleMap;
use crate::map::door::{DoorUse, KeyDoorOpening, KeyDoorOpeningDecision};
use crate::map::facts::BundleFacts;
use crate::map::overlay::ChannelOverlay;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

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

/// `WORLDINT0-RL-02`: the per-actor `world_action` cooldown.
pub(super) const WORLD_ACTION_COOLDOWN: std::time::Duration =
    std::time::Duration::from_millis(super::item_use::WORLD_ACTION_MS);
/// The per-actor cooldown for a fresh World USE-WITH action.
pub(super) const WORLD_USE_WITH_COOLDOWN: std::time::Duration =
    std::time::Duration::from_secs(super::item_use::WORLD_USE_WITH_SECONDS);
/// `WORLDINT0-RL-08`: world interactions admitted per Channel per owner turn.
const WORLD_ACTIONS_PER_TURN: u32 = 512;
/// Crystal 201189f config.lua.dist:469 and game.cpp:11325-11396: 500 - 10 ms.
/// PR #2771 ANSWER6544165094 exempts the two read-only native panel projections.
const WHEEL_EX_ACTION_COOLDOWN: std::time::Duration =
    std::time::Duration::from_millis(super::item_use::WHEEL_ACTION_MS);

/// One running clock: whose it is, when it started and the wire command that started it.
#[derive(Debug)]
struct Started<T> {
    who: T,
    at: std::time::Duration,
    command: Option<CommandRef>,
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
    started: Vec<Started<ExactActorRef>>,
    use_with_started: Vec<Started<ExactActorRef>>,
    /// One shared ExAction clock for a session's fresh Wheel and Atelier mutations.
    /// Kept separate from the existing 200 ms world-action and jewelry clocks.
    wheel_mutations: Vec<Started<GameSessionId>>,
    /// D3: necklace and ring equip clocks are independent of ordinary actions.
    jewelry: Vec<(ExactActorRef, u8, std::time::Duration)>,
    /// Interactions admitted since the owner's current turn began ([`Self::begin_turn`]).
    admitted: u32,
}

impl WorldActionGate {
    /// Called synchronously only after an immutable receipt lookup misses. Refused
    /// fresh attempts keep the source interval, while an exhausted attempt does not
    /// extend it. Exact replay and read-only panel projections never call this.
    pub(super) fn admit_wheel_mutation(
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
    pub(super) fn equip_delay(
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
    pub(super) fn equip_committed(
        &mut self,
        actor: ExactActorRef,
        slot: u8,
        now: std::time::Duration,
    ) {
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
    pub(super) fn admit_use_with(
        &mut self,
        actor: ExactActorRef,
        now: std::time::Duration,
    ) -> bool {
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

/// Whether `actor` can reach a door at `door`: same floor, Chebyshev distance <= 1.
pub(super) fn reachable(actor: TilePos, door: TilePos) -> bool {
    actor.floor == door.floor && actor.x.abs_diff(door.x) <= 1 && actor.y.abs_diff(door.y) <= 1
}

/// Whether a live actor stands on `door`: the acting actor on `actor_tile`, or any other actor
/// the Channel's own collision census counts (Codex 4238971357, 4239177729): committed players,
/// live creatures, placed NPCs, a companion reserved for an unresolved spawn and a pending
/// relocation's destination. A census that cannot read a position fails closed (occupied), as
/// movement does.
pub(super) fn doorway_occupied(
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
pub(super) fn use_owned_door(
    map: &BundleMap,
    cells: &NativeEntryMovementCells,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    actor_tile: TilePos,
    states: &super::actor_spell::ChannelSpellStates,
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
pub(super) fn use_door(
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
#[cfg(test)]
pub(super) fn use_key_observed(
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

pub(super) fn use_key_checked(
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

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic)]
    use super::super::item_view::{ItemViewContinuity, SessionItemView};
    use super::super::world_map::{MapUpdate, SessionMapView};
    use super::*;
    use crate::map::boot::BundleWorld;
    use crate::map::boot::tests::{DOOR_AT, door_key, door_world};
    use oteryn_protocol_oteryn::world_map::{
        MapOrigin, MapViewHeader, decode_world_map_delta, decode_world_map_snapshot,
    };
    use oteryn_protocol_oteryn::world_spatial::ActorPosition;

    const GENERATION: [u8; 32] = [9; 32];

    fn target(digest: [u8; 32], key: u64, revision: u64) -> WorldObjectTarget {
        let mut placement = digest.to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        WorldObjectTarget {
            placement,
            expected_revision: revision,
        }
    }

    fn at(x: u16) -> TilePos {
        TilePos { x, y: 0, floor: -7 }
    }

    fn run(
        world: &BundleWorld,
        actor: TilePos,
        others: &[TilePos],
        t: &WorldObjectTarget,
    ) -> UseOutcome {
        use_door(
            world.overlay(),
            world.facts(),
            GENERATION,
            actor,
            |pos| others.contains(&pos),
            u32::MAX,
            true,
            t,
        )
    }

    #[test]
    fn key_opening_source_stays_behind_native_target_admission()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = door_world()?;
        let key = door_key();
        for (actor, target, expected) in [
            (at(5), target([7; 32], key, 0), UseDisposition::StaleState),
            (
                at(4),
                target(world.base().digest(), key, 0),
                UseDisposition::TooFar,
            ),
            (
                at(5),
                target(world.base().digest(), key, 1),
                UseDisposition::StaleState,
            ),
            (
                at(5),
                target(world.base().digest(), key, 0),
                UseDisposition::KeyMismatch,
            ),
        ] {
            let (outcome, opening) = use_key_observed(
                world.overlay(),
                world.facts(),
                GENERATION,
                actor,
                3520,
                &target,
                || {
                    assert_eq!(expected, UseDisposition::KeyMismatch);
                    true
                },
            );
            assert_eq!(outcome.disposition, expected);
            assert!(
                opening.is_none(),
                "refused target cannot manufacture a door opening"
            );
            assert_eq!(world.facts().doors().revision(key), 0);
        }
        Ok(())
    }

    #[test]
    fn key_cannot_relock_an_occupied_open_door() -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                (|| -> Result<(), Box<dyn std::error::Error>> {
                    use crate::map::boot::{BootPins, boot, tests::bundle_with_items};
                    use crate::map::facts::ItemDefinition;
                    use crate::map::overlay::{VolatileItem, map_revision};
                    use oteryn_world_bundle::{bundle, writer};

                    let (bytes, mut pins) =
                        bundle_with_items("oteryn:item.tibia.i5097", "oteryn:item.tibia.i1000");
                    let mut authored = bundle::read(&bytes)?;
                    let number = 3520;
                    let tile = authored
                        .sectors
                        .iter_mut()
                        .flat_map(|sector| &mut sector.tiles)
                        .find(|tile| (tile.x, tile.y) == (DOOR_AT.x, DOOR_AT.y))
                        .ok_or("authored doorway")?;
                    tile.items.get_mut(1).ok_or("authored door")?.attrs.action = Some(number);
                    let bytes =
                        writer::write(&authored.manifest, &authored.sectors, &Default::default())?;
                    pins.digest = bundle::read(&bytes)?.digest;
                    let base = crate::map::load(&bytes, &pins)?;
                    let ids = door_world()?;
                    let world_id = ids.overlay().runtime_scope().world_id();
                    let channel_id = ids
                        .overlay()
                        .runtime_scope()
                        .channel_id()
                        .ok_or("door channel")?;
                    let world = boot(
                        &bytes,
                        &BootPins {
                            bundle: pins,
                            map_revision: map_revision(&base),
                            start: at(2),
                        },
                        world_id,
                        channel_id,
                        |key| {
                            let (reference, solid, door) = match key {
                                "oteryn:item.tibia.i5097" => (1, true, true),
                                "oteryn:item.tibia.i5098" => (5098, true, true),
                                "oteryn:item.tibia.i5099" => (5099, false, false),
                                "oteryn:item.tibia.i1000" => (2, false, false),
                                _ => return None,
                            };
                            Some(ItemDefinition {
                                reference: std::num::NonZeroU32::new(reference)?,
                                solid: Some(solid),
                                blocks_projectile: solid,
                                pickupable: !door,
                                door,
                            })
                        },
                    )?;
                    let mut overlay = ChannelOverlay::new(
                        std::sync::Arc::clone(world.base()),
                        world_id,
                        channel_id,
                    );
                    let key = door_key();
                    let use_at = |overlay: &ChannelOverlay, actor, revision, action| {
                        use_key_observed(
                            overlay,
                            world.facts(),
                            GENERATION,
                            actor,
                            action,
                            &target(world.base().digest(), key, revision),
                            || true,
                        )
                        .0
                        .disposition
                    };
                    let doors = world.facts().doors();
                    assert_eq!(
                        use_at(&overlay, at(7), 0, number + 1),
                        UseDisposition::KeyMismatch
                    );
                    assert_eq!(
                        use_at(&overlay, at(7), 0, number),
                        UseDisposition::Committed
                    );
                    assert_eq!(doors.revision(key), 1);
                    assert!(!doors.blocks(DOOR_AT));
                    assert_eq!(
                        use_at(&overlay, DOOR_AT, 1, number),
                        UseDisposition::Occupied
                    );
                    assert_eq!(doors.revision(key), 1);
                    assert!(!doors.blocks(DOOR_AT));

                    let item = overlay.add_volatile(
                        DOOR_AT,
                        VolatileItem {
                            id: 1,
                            count: 1,
                            attributes: Vec::new(),
                        },
                        None,
                    )?;
                    assert_eq!(use_at(&overlay, at(7), 1, number), UseDisposition::Occupied);
                    assert_eq!(doors.revision(key), 1);
                    assert!(!doors.blocks(DOOR_AT));
                    overlay.remove(DOOR_AT, item)?;

                    assert_eq!(
                        use_at(&overlay, at(7), 1, number),
                        UseDisposition::Committed
                    );
                    assert_eq!(doors.revision(key), 2);
                    assert!(doors.blocks(DOOR_AT));
                    assert_eq!(
                        use_at(&overlay, at(7), 1, number),
                        UseDisposition::StaleState
                    );
                    assert_eq!(doors.revision(key), 2);
                    Ok(())
                })()
                .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "key door scenario panicked")??;
        Ok(())
    }

    #[test]
    fn reach_is_same_floor_chebyshev_one() {
        assert!(reachable(at(5), DOOR_AT) && reachable(at(6), DOOR_AT));
        assert!(!reachable(at(4), DOOR_AT));
        assert!(!reachable(TilePos { floor: -6, ..at(5) }, DOOR_AT));
        assert!(reachable(TilePos { y: 1, ..at(7) }, DOOR_AT));
    }

    /// PARITY-REFUSAL-DETAIL-1 (Canary `actions.cpp:183`): a door on another floor is out of
    /// reach with the floor to go to; one too far on the same floor carries no floor detail.
    #[test]
    fn a_door_on_another_floor_names_the_floor_to_go_to() {
        let world = door_world().expect("world");
        let t = target(world.base().digest(), door_key(), 0);
        let above = TilePos {
            floor: DOOR_AT.floor + 1,
            ..DOOR_AT
        };
        let below = TilePos {
            floor: DOOR_AT.floor - 1,
            ..DOOR_AT
        };
        for (actor, detail) in [
            (above, Some(RefusalDetail::FirstGoDownstairs)),
            (below, Some(RefusalDetail::FirstGoUpstairs)),
            (at(3), None),
        ] {
            let refused = run(&world, actor, &[], &t);
            assert_eq!(refused.disposition, UseDisposition::TooFar, "{actor:?}");
            assert_eq!(refused.refusal_detail, detail, "{actor:?}");
            let (key_refused, _) = use_key_observed(
                world.overlay(),
                world.facts(),
                GENERATION,
                actor,
                3520,
                &t,
                || false,
            );
            assert_eq!(key_refused.disposition, UseDisposition::TooFar);
            assert_eq!(key_refused.refusal_detail, detail);
        }
        assert!(!world.enterable(DOOR_AT));
        assert_eq!(run(&world, at(7), &[], &t).refusal_detail, None);
    }

    #[test]
    fn use_toggles_a_door_once_per_revision_and_refuses_the_rest() {
        let world = door_world().expect("world");
        let digest = world.base().digest();
        let key = door_key();
        let go = |actor: TilePos, others: &[TilePos], revision: u64| {
            run(&world, actor, others, &target(digest, key, revision)).disposition
        };

        // Out of reach, then in reach.
        assert_eq!(go(at(3), &[], 0), UseDisposition::TooFar);
        assert!(!world.enterable(DOOR_AT));
        assert_eq!(go(at(7), &[at(7)], 0), UseDisposition::Committed);
        assert!(world.enterable(DOOR_AT));
        // The same revision again is stale, and nothing changed.
        assert_eq!(go(at(7), &[at(7)], 0), UseDisposition::StaleState);
        assert!(world.enterable(DOOR_AT));
        // An actor on the open door's tile keeps it open, whoever issues the USE.
        assert_eq!(go(at(7), &[at(7), DOOR_AT], 1), UseDisposition::Occupied);
        assert!(world.enterable(DOOR_AT));
        assert_eq!(go(at(7), &[at(7)], 1), UseDisposition::Committed);
        assert!(!world.enterable(DOOR_AT));
        assert_eq!(world.facts().doors().revision(key), 2);

        // Another bundle, an entry that is no door, a tile with no such entry, a short target.
        let other = run(&world, at(7), &[], &target([7; 32], key, 2));
        assert_eq!(other.disposition, UseDisposition::StaleState);
        let grass = crate::map::view::placement_key(DOOR_AT, 0).expect("key");
        let plain = run(&world, at(7), &[], &target(digest, grass, 0));
        assert_eq!(plain.disposition, UseDisposition::NothingToUse);
        let missing = crate::map::view::placement_key(at(2), 5).expect("key");
        let none = run(&world, at(2), &[], &target(digest, missing, 0));
        assert_eq!(none.disposition, UseDisposition::NothingToUse);
        let short = WorldObjectTarget {
            placement: vec![0; 8],
            expected_revision: 0,
        };
        let bad = run(&world, at(7), &[], &short);
        assert_eq!(bad.disposition, UseDisposition::NothingToUse);
        assert!(bad.committed.is_none());
    }

    #[test]
    fn a_movable_item_census_keeps_an_open_door_open() {
        let world = door_world().expect("world");
        let digest = world.base().digest();
        let key = door_key();
        let target = |revision| target(digest, key, revision);

        assert_eq!(
            use_door(
                world.overlay(),
                world.facts(),
                GENERATION,
                at(7),
                |_| false,
                u32::MAX,
                true,
                &target(0),
            )
            .disposition,
            UseDisposition::Committed
        );
        assert_eq!(
            use_door(
                world.overlay(),
                world.facts(),
                GENERATION,
                at(7),
                // Production supplies the overlay's movable-item census through this callback.
                |_| true,
                u32::MAX,
                true,
                &target(1),
            )
            .disposition,
            UseDisposition::Occupied
        );
        assert!(world.enterable(DOOR_AT));
    }

    /// The client path at the wire level: two sessions join and see the closed door, one reads
    /// the door's ordinal and object revision from domain 17 and sends them back as a map target;
    /// both sessions then receive the open door in their next map delta with revision 1, and the
    /// echo of the revision they saw closes it again.
    #[test]
    fn a_client_uses_the_door_it_saw_and_every_session_sees_the_change() {
        let world = door_world().expect("world");
        let source = MapViewSource {
            overlay: world.overlay(),
            facts: world.facts(),
            content_generation: GENERATION,
            reset_epoch: 0,
        };
        let actor = ActorPosition {
            x: 7,
            y: 0,
            floor: -7,
        };
        let door_tile = ActorPosition {
            x: 6,
            y: 0,
            floor: 7,
        };
        let session = || {
            (
                SessionMapView::default(),
                SessionItemView::resume(ItemViewContinuity::default()).with_map_view(),
            )
        };
        let door_item = |tile: &oteryn_protocol_oteryn::world_map::MapTile| {
            *tile.items.get(1).expect("the door is the second entry")
        };
        let (mut first, mut first_items) = session();
        let (mut second, mut second_items) = session();
        let joined = first
            .snapshot(&mut first_items, &source, actor)
            .expect("snapshot");
        second
            .snapshot(&mut second_items, &source, actor)
            .expect("snapshot");
        let snapshot = decode_world_map_snapshot(&joined.payload).expect("decodes");
        let header: MapViewHeader = snapshot.header;
        let tile = snapshot
            .tiles
            .iter()
            .find(|tile| tile.position == door_tile)
            .expect("the door tile");
        let seen = door_item(tile);
        assert_eq!(seen.appearance_id, 1629);
        let MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        } = seen.origin
        else {
            panic!("a door is a base entry without a handle");
        };
        assert_eq!((ordinal, object_revision), (1, 0));

        // The client builds the 40-byte target from what it saw.
        let key = crate::map::view::placement_key(DOOR_AT, ordinal).expect("key");
        let used = run(
            &world,
            at(7),
            &[at(7)],
            &target(header.bundle_digest, key, object_revision),
        );
        assert_eq!(used.disposition, UseDisposition::Committed);

        for (view, items) in [
            (&mut first, &mut first_items),
            (&mut second, &mut second_items),
        ] {
            let Some(MapUpdate::Delta(delta)) = view.update(items, &source, actor).expect("update")
            else {
                panic!("the door change is a map delta");
            };
            let decoded = decode_world_map_delta(&header, &delta.payload).expect("decodes");
            let tile = decoded
                .tiles
                .iter()
                .find(|tile| tile.position == door_tile)
                .expect("the changed tile");
            let open = door_item(tile);
            assert_eq!(open.appearance_id, 1630);
            assert_eq!(
                open.origin,
                MapOrigin::BaseOrdinal {
                    ordinal: 1,
                    object_revision: 1
                }
            );
            // Nothing else about the window changed.
            assert_eq!(decoded.tiles.len(), 1);
        }

        // The stale echo of revision 0 is refused; the revision just seen closes the door.
        let stale = run(&world, at(7), &[], &target(header.bundle_digest, key, 0));
        assert_eq!(stale.disposition, UseDisposition::StaleState);
        let closed = run(&world, at(7), &[], &target(header.bundle_digest, key, 1));
        assert_eq!(closed.disposition, UseDisposition::Committed);
        let Some(MapUpdate::Delta(delta)) = first
            .update(&mut first_items, &source, actor)
            .expect("update")
        else {
            panic!("the door change is a map delta");
        };
        let decoded = decode_world_map_delta(&header, &delta.payload).expect("decodes");
        let back = door_item(&decoded.tiles[0]);
        assert_eq!(back.appearance_id, 1629);
        assert_eq!(
            back.origin,
            MapOrigin::BaseOrdinal {
                ordinal: 1,
                object_revision: 2
            }
        );
    }

    /// A Channel runtime with one player at native `(5, 0, -7)`, beside [`DOOR_AT`], and a rat
    /// companion policy.
    fn runtime_beside_the_door() -> (
        ChannelRuntimeV1,
        ExactActorRef,
        crate::foundation::GameSessionId,
    ) {
        use {
            crate::foundation::{ChannelId, GameSessionId, NodeId, WorldId},
            oteryn_gameplay_content::content::{
                channel_content_pin::ChannelContentPin,
                creature_policy::{
                    CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
                },
            },
        };
        let id = |tag: u8| [1, 0x92, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world = WorldId::decode(&id(1)).expect("world");
        let pin = ChannelContentPin::test(world);
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).expect("channel"),
            NodeId::decode(&id(3)).expect("node"),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin.clone(),
        )
        .expect("runtime");
        let rat = CompiledCreaturePolicy {
            definition_key: "fixture:rat".into(),
            definition_revision: "fixture:1".into(),
            display_name: "fixture Rat".into(),
            maximum_health: 20,
            forge_difficulty: None,
            base_speed: 110,
            outfit_look_type: 21,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            condition_immunities: vec![],
            defense: Some(1),
            armor: Some(1),
            mitigation: None,
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        };
        runtime
            .install_companion_policies(
                CompiledCreaturePolicies::from_active_artifact(
                    pin.server_artifact_digest(),
                    vec![rat],
                )
                .expect("policies"),
            )
            .expect("installed");
        let session = GameSessionId::decode(&id(4)).expect("session");
        let reserved = runtime.reserve_fresh_session(session).expect("reserve");
        let actor = runtime.commit_fresh_session(reserved).expect("commit");
        runtime
            .initialize_pinned_test_position(actor, movement(at(5)))
            .expect("position");
        (runtime, actor, session)
    }

    fn movement(tile: TilePos) -> MovementLocalPosition {
        MovementLocalPosition {
            x: i32::from(tile.x),
            y: i32::from(tile.y),
            floor: -i16::from(tile.floor),
        }
    }

    /// Codex 4239177729: a companion whose spawn is reserved for an unresolved durable COMMIT
    /// holds the doorway like a live actor, so the open door does not close on it; the census
    /// is the carrier's own collision census, so a live creature and the acting player count too.
    #[test]
    fn a_reserved_companion_or_a_creature_keeps_the_open_door_open() {
        let world = door_world().expect("world");
        let digest = world.base().digest();
        let key = door_key();
        let (mut runtime, actor, session) = runtime_beside_the_door();
        let actor_tile = at(5);
        let go = |runtime: &ChannelRuntimeV1, revision: u64| {
            use_door(
                world.overlay(),
                world.facts(),
                GENERATION,
                actor_tile,
                |door| doorway_occupied(runtime, actor, actor_tile, door),
                u32::MAX,
                true,
                &target(digest, key, revision),
            )
            .disposition
        };
        assert!(!doorway_occupied(&runtime, actor, actor_tile, DOOR_AT));
        assert!(doorway_occupied(&runtime, actor, DOOR_AT, DOOR_AT));
        assert_eq!(go(&runtime, 0), UseDisposition::Committed);

        // The companion's spawn is reserved on the open doorway: it is not visible yet, but
        // the doorway is occupied and the door refuses to close.
        let mut prepared = runtime
            .prepare_companion_spawn(
                actor,
                session,
                "fixture:rat",
                movement(DOOR_AT),
                None,
                None,
                0,
                0,
                false,
            )
            .expect("prepared");
        runtime
            .reserve_companion_spawn(&mut prepared)
            .expect("reserved");
        assert!(runtime.visible_entities().creatures.is_empty());
        assert!(doorway_occupied(&runtime, actor, actor_tile, DOOR_AT));
        assert_eq!(go(&runtime, 1), UseDisposition::Occupied);
        assert!(world.enterable(DOOR_AT));

        // Once the reservation rolls back, nobody stands there and the door closes.
        runtime
            .rollback_companion_spawn(&prepared)
            .expect("rolled back");
        assert!(!doorway_occupied(&runtime, actor, actor_tile, DOOR_AT));

        // A live creature on the doorway holds it as well.
        runtime
            .realize_native_qualification_spawn(
                runtime.content_pin().clone(),
                "fixture:rat",
                movement(DOOR_AT),
            )
            .expect("rat");
        assert_eq!(go(&runtime, 1), UseDisposition::Occupied);
        assert!(world.enterable(DOOR_AT));
    }

    #[test]
    fn wheel_and_atelier_share_exact_490ms_without_changing_world_action_200ms() {
        use crate::foundation::GameSessionId;
        use std::time::Duration;
        let (_runtime, actor, _) = runtime_beside_the_door();
        let mut bytes = [1; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        let session = GameSessionId::decode(&bytes).expect("session");
        bytes[15] = 2;
        let other = GameSessionId::decode(&bytes).expect("other session");
        let us = Duration::from_micros;
        let mut gate = WorldActionGate::default();
        assert!(gate.admit_wheel_mutation(session, us(1_000_000)));
        assert!(gate.admit(actor, us(1_000_000)));
        assert!(!gate.admit(actor, us(1_199_999)));
        assert!(gate.admit(actor, us(1_200_000)));
        assert!(gate.admit_wheel_mutation(other, us(1_200_000)));
        gate.begin_turn();
        assert!(!gate.admit_wheel_mutation(session, us(1_489_999)));
        assert!(gate.admit_wheel_mutation(session, us(1_490_000)));
        assert!(!gate.admit_wheel_mutation(session, us(1_979_999)));
        assert!(gate.admit_wheel_mutation(session, us(1_980_000)));
    }

    #[test]
    fn a_repeated_command_passes_the_clock_that_it_started_itself() {
        use super::super::{PendingCommand, with_command_identity};
        use crate::foundation::GameSessionId;
        use std::time::Duration;
        let (_runtime, actor, _) = runtime_beside_the_door();
        let mut bytes = [1; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        let session = GameSessionId::decode(&bytes).expect("session");
        let command = |command_id| {
            PendingCommand::from_wire(
                session,
                oteryn_protocol_oteryn::ClientCommandView {
                    command_id,
                    command_type: 1,
                    payload: &[],
                },
            )
            .expect("command")
        };
        let ms = Duration::from_millis;
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(async {
                let mut gate = WorldActionGate::default();
                for (id, at, admitted) in [(1, 1_000, true), (1, 1_020, true), (2, 1_040, false)] {
                    let answers = with_command_identity(command(id), async {
                        [
                            gate.admit(actor, ms(at)),
                            gate.admit_use_with(actor, ms(at)),
                            gate.admit_wheel_mutation(session, ms(at)),
                        ]
                    })
                    .await;
                    assert_eq!(answers, [admitted; 3], "command {id} at {at}");
                }
                assert_eq!(
                    gate.admitted, 2,
                    "a repeat takes no further share of the turn"
                );
                // Without an identity nobody passes a running clock.
                assert!(!gate.admit(actor, ms(1_050)));
            });
    }

    #[test]
    fn the_world_action_gate_applies_the_cooldown_and_the_owner_turn_cap() {
        use std::time::Duration;
        let (_runtime, actor, _) = runtime_beside_the_door();
        let ms = Duration::from_millis;
        let mut gate = WorldActionGate::default();
        assert!(gate.admit(actor, ms(1_000)));
        // Inside the 200 ms cooldown: refused, and the refusal does not restart it.
        assert!(!gate.admit(actor, ms(1_100)));
        assert!(!gate.admit(actor, ms(1_199)));
        assert!(gate.admit(actor, ms(1_200)));
        // The per-turn cap: the cooldown is per actor, the cap per Channel. Wall time never
        // resets it; only the owner's next turn does.
        let mut gate = WorldActionGate {
            admitted: WORLD_ACTIONS_PER_TURN,
            ..WorldActionGate::default()
        };
        assert!(!gate.admit(actor, ms(5_010)));
        assert!(!gate.admit(actor, ms(9_000)));
        gate.begin_turn();
        assert!(gate.admit(actor, ms(9_100)));
    }
}
