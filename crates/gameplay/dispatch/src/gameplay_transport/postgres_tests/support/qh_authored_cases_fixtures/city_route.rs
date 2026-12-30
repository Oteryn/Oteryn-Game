use super::super::admitted_wire_fixtures::{Peer, drive};
use super::{
    AdmittedSession, ComposedFreshAdmission, IRIANA, JIMMY, Position, TestResult, debug, target,
    use_target,
};
use crate::content::{CollisionClass, LogicalCell};
use crate::map::floor::{BundleDoors, Cell, CellBlocker, Ground, resolve_landing, table_of};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use crate::movement::CardinalStep;
use oteryn_gameplay_quests::quest::top_of_the_city::JIMMY_DOOR as JIMMY_DOOR_POSITION;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    StepDirection, StepDisposition, decode_step_result_profile, encode_step_intent,
};
use std::collections::{BTreeMap, VecDeque};
use tokio::time::{Duration, Instant, timeout_at};

const LADDER_UP: TilePos = TilePos {
    x: 32833,
    y: 31331,
    floor: -6,
};
const JIMMY_DOOR: TilePos = super::tile(JIMMY_DOOR_POSITION);
const DOOR_APPROACH: Cell = (32858, 31373, 6);
pub(super) const JIMMY_STOP: Position = Position {
    x: 32858,
    y: 31382,
    floor: JIMMY.floor,
};

// North and south lanes of the first westbound bridge.
const BRIDGE_WEST_NORTH: Cell = (32834, 31314, 6);
const BRIDGE_WEST_SOUTH: Cell = (32834, 31315, 6);
const BRIDGE_SOUTH_EAST: Cell = (32827, 31324, 6);
const UPPER_BRIDGES: [Cell; 7] = [
    (32821, 31346, 5),
    (32823, 31351, 5),
    (32821, 31358, 5),
    (32827, 31363, 5),
    (32835, 31360, 5),
    (32837, 31355, 5),
    (32843, 31359, 5),
];
const LAST_BRIDGE: Cell = (32849, 31363, 5);

pub(super) async fn lose_trail(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deadline: Instant,
) -> TestResult {
    let (x, y, z) = BRIDGE_WEST_SOUTH;
    super::relocate_city(
        owner,
        admitted,
        Position {
            x: u16::try_from(x)?,
            y: u16::try_from(y)?,
            floor: -i8::try_from(z)?,
        },
    )
    .await?;
    step_to(
        owner,
        admitted,
        StepDirection::North,
        BRIDGE_WEST_NORTH,
        deadline,
    )
    .await?;
    // The failed pursuit exercises the gate's USE predicate from its approach tile.
    super::relocate_city(
        owner,
        admitted,
        Position {
            y: JIMMY_DOOR.y - 1,
            ..oteryn_gameplay_quests::quest::top_of_the_city::JIMMY_DOOR
        },
    )
    .await
}

pub(super) async fn roof_to_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deadline: Instant,
) -> TestResult {
    assert_eq!(
        actor_cell(owner, admitted).await?,
        cell(super::city_start())
    );

    let session = *admitted;
    let owner = &*owner;
    drive(owner, admitted, async |peer| {
        let walk =
            async |peer: &mut Peer, stop| walk_path(owner, &session, peer, stop, deadline).await;
        // Walk onto Iriana's north-facing stair (Crystal items.xml:14781-14783).
        walk(peer, (32845, 31300, 7)).await?;
        framed_step(
            owner,
            &session,
            peer,
            StepDirection::East,
            (32846, 31299, 6),
            deadline,
        )
        .await?;
        for stop in [
            (32837, 31315, 6),
            BRIDGE_WEST_SOUTH,
            BRIDGE_SOUTH_EAST,
            (32834, 31331, 6),
        ] {
            walk(peer, stop).await?;
        }

        // The west ladder is disconnected on the pinned map. Use its reachable east ladder.
        let ladder = encode_use_intent(&target(owner, LADDER_UP)?).map_err(debug)?;
        let reply = timeout_at(
            command_deadline(deadline),
            peer.send(peer.next, COMMAND_TYPE_USE_INTENT, &ladder),
        )
        .await??;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(actor_cell(owner, &session).await?, (32833, 31332, 5));
        for bridge in UPPER_BRIDGES.into_iter().chain([LAST_BRIDGE]) {
            walk(peer, bridge).await?;
        }
        walk(peer, (32856, 31362, 5)).await?;
        framed_step(
            owner,
            &session,
            peer,
            StepDirection::South,
            (32856, 31363, 6),
            deadline,
        )
        .await?;
        walk(peer, DOOR_APPROACH).await
    })
    .await
}

pub(super) async fn use_jimmy_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deadline: Instant,
) -> TestResult<UseDisposition> {
    use_placement(owner, admitted, JIMMY_DOOR, deadline).await
}

pub(super) async fn assert_door_watchdog(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let mut stalled = owner.clone();
    let _held = owner.runtime.lock().await;
    let command = admitted.continuity.next_command_id;
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        use_jimmy_door(&mut stalled, admitted, Instant::now()),
    )
    .await
    .map_err(|_| "roof watchdog did not terminate the stalled framed USE")?;
    let Err(error) = result else {
        return Err("a stalled framed USE must hit the roof deadline".into());
    };
    assert_eq!(
        error.to_string(),
        format!("USE_INTENT {command} at {JIMMY_DOOR:?} timed out")
    );
    assert_eq!(admitted.continuity.next_command_id, command);
    Ok(())
}

pub(super) async fn assert_door_does_not_hold_runtime(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("door command window")?;
    let actor = admitted.runtime_actor.ok_or("city actor")?;
    let map = owner.bundle_map().ok_or("city map")?;
    let mut stale = target(owner, JIMMY_DOOR)?;
    // The previous, closed revision cannot toggle the open door.
    stale.expected_revision = stale
        .expected_revision
        .checked_sub(1)
        .ok_or("open door revision")?;
    let reply = super::while_spell_state_is_busy(
        owner,
        owner.use_bundle_door(actor, crate::gameplay_transport::connection::UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: admitted.continuity.next_command_id,
            item_fence: admitted.item_fence,
        }, map, &stale),
    )
    .await?;
    assert_eq!(reply.disposition, UseDisposition::StaleState);

    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    // A stale framed USE never reaches the door: an earlier map route answers the revision
    // mismatch itself. Probe the door owner directly, outside its 200 ms world-action window.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("door command window")?;
    let map = owner.bundle_map().ok_or("city map")?;
    let observer = owner.clone();
    // Boxed so that the await drops its borrow of `owner` before the framed USE below.
    let mut held_use = Box::pin(
        crate::gameplay_transport::composed_admission::DOOR_OPERAND_BARRIER.scope(
            barrier.clone(),
            owner.use_bundle_door(
                actor,
                crate::gameplay_transport::connection::UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: admitted.continuity.next_command_id,
                    item_fence: admitted.item_fence,
                },
                map,
                &stale,
            ),
        ),
    );
    // Stop the USE in its door owner, before that owner takes its operand locks.
    let held = tokio::select! {
        biased;
        reply = &mut held_use => {
            return Err(format!("USE bypassed door probe: {:?}", reply.disposition).into());
        }
        _ = barrier.wait() => observer.states.spell_states.lock().await,
    };
    tokio::select! {
        biased;
        reply = &mut held_use => {
            return Err(format!("USE left door probe early: {:?}", reply.disposition).into());
        }
        _ = barrier.wait() => {}
    }
    std::future::poll_fn(|cx| {
        assert!(held_use.as_mut().poll(cx).is_pending());
        assert!(observer.runtime.try_lock().is_ok(), "door USE held Runtime");
        std::task::Poll::Ready(())
    })
    .await;
    drop(held);
    assert_eq!(held_use.await.disposition, UseDisposition::StaleState);
    // The framed stale USE still answers StaleState and takes its command.
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &stale).await?,
        UseDisposition::StaleState
    );
    Ok(())
}

pub(super) async fn enter_jimmy(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deadline: Instant,
) -> TestResult<Position> {
    assert_eq!(actor_cell(owner, admitted).await?, cell(JIMMY_DOOR_POSITION));
    step_to(
        owner,
        admitted,
        StepDirection::South,
        cell(Position {
            x: JIMMY_DOOR.x,
            y: JIMMY_DOOR.y + 1,
            floor: JIMMY_DOOR.floor,
        }),
        deadline,
    )
    .await?;
    walk_to(owner, admitted, cell(JIMMY_STOP), deadline).await?;
    Ok(JIMMY_STOP)
}

pub(super) async fn rope_out_of_tunnel(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    deadline: Instant,
) -> TestResult {
    use super::super::quest_world_callbacks_fixtures::{input_item, wire};
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
    };

    const ROPE: &str = "oteryn:item.tibia.i3003";
    // The source rope spot in the authored binding's cellar route.
    const SPOT: Position = Position {
        x: 32810,
        y: 31253,
        floor: super::TUNNEL.floor,
    };
    walk_to(owner, admitted, cell(SPOT), deadline).await?;
    let item_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "rope fence")?
        .ok_or("rope fence")?
        .item_fence();
    input_item(
        owner,
        item_fence,
        &Offering {
            position: SPOT,
            item: ROPE.into(),
            count: 1,
        },
        953,
        true,
    )
    .await?;

    let map = owner.bundle_map().ok_or("rope map")?;
    let appearances = super::super::engitem_seal_paint_fixtures::source_appearances(map, SPOT)?;
    let ordinal = appearances
        .iter()
        .position(|&appearance| appearance == 386)
        .ok_or("source rope spot")?;
    let placement_key = crate::map::view::placement_key(super::tile(SPOT), u8::try_from(ordinal)?)
        .ok_or("rope spot placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", ROPE, "definition-r1"))
        .ok_or("rope definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(placement_key),
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let response = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    assert_eq!(
        decode_use_result(&response).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(actor_cell(owner, admitted).await?.2, cell(super::CELLAR).2);
    walk_to(owner, admitted, cell(super::CELLAR), deadline).await
}

pub(super) async fn assert_guest_blocked(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &super::Harness,
    deadline: Instant,
) -> TestResult {
    use crate::foundation::{CharacterId, CharacterLease};
    use crate::gameplay_transport::connection::SessionContinuity;

    // The authorized player's StepOut closed the door. Reopen it from
    // Jimmy's side so the guest faces an open and unoccupied doorway.
    let south = Position {
        y: JIMMY_DOOR_POSITION.y + 1,
        ..JIMMY_DOOR_POSITION
    };
    walk_to(owner, admitted, cell(south), deadline).await?;
    assert_eq!(
        use_jimmy_door(owner, admitted, deadline).await?,
        UseDisposition::Committed
    );

    assert_eq!(actor_cell(owner, admitted).await?, cell(JIMMY_DOOR_POSITION));
    // Clear the doorway without firing its StepOut close callback.
    super::relocate_city(owner, admitted, south).await?;

    let base = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "city fence")?
        .ok_or("city fence")?
        .item_fence();
    let fence = super::super::private_channel_peers::active_peer(
        h,
        owner,
        base,
        617,
        *admitted.world_id.as_bytes(),
        "City Guest",
    )
    .await?;
    let progress = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(progress.tracks().get(super::CITY_STAGE), None);
    let mut guest = AdmittedSession {
        game_session_id: fence.game_session_id,
        item_fence: Some(fence),
        controller: None,
        continuity: SessionContinuity::FRESH,
        ..*admitted
    };
    {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(guest.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                guest.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let facts = owner
            .states
            .spell_states
            .lock()
            .await
            .get(
                &runtime,
                admitted.runtime_actor.ok_or("city actor")?,
                admitted.game_session_id,
            )
            .ok_or("city spell facts")?
            .character_facts();
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    guest.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        runtime
            .initialize_pinned_test_position(
                actor,
                super::quest_world_callbacks_fixtures::local(Position {
                    x: JIMMY_DOOR.x,
                    y: JIMMY_DOOR.y - 2,
                    floor: JIMMY_DOOR.floor,
                }),
            )
            .map_err(debug)?;
        guest.runtime_actor = Some(actor);
    }
    owner.admit_quest_session(&guest).await;
    step_to(
        owner,
        &mut guest,
        StepDirection::South,
        DOOR_APPROACH,
        deadline,
    )
    .await?;
    let door = target(owner, JIMMY_DOOR)?;
    assert!(door.expected_revision > 0, "Jimmy opened the shared door");
    assert!(!owner.bundle_map().ok_or("city map")?.facts.doors().blocks(JIMMY_DOOR));
    let actor = guest.runtime_actor.ok_or("guest actor")?;
    let entities = owner.observe_channel_entities_projected(actor, true).await.ok_or("guest entities")?;
    let motion = entities.entities.iter()
        .find(|entity| entity.identity == entities.observer)
        .and_then(|entity| entity.motion.as_ref())
        .ok_or("guest movement forecast")?;
    assert_eq!(motion.prewalk_ms[StepDirection::South as usize - 1], 0);
    let command = guest.continuity.next_command_id;
    let reply = timeout_at(
        command_deadline(deadline),
        super::quest_world_callbacks_fixtures::wire(
            owner,
            &mut guest,
            command,
            1,
            encode_step_intent(StepDirection::South),
        ),
    )
    .await
    .map_err(|_| format!("STEP_INTENT {command} at {DOOR_APPROACH:?} timed out"))??;
    let step = decode_step_result_profile(
        &reply,
        guest.continuity.selected_capabilities.contains(13),
        false,
    )
    .map_err(debug)?;
    assert_eq!(
        step.disposition,
        StepDisposition::Blocked,
        "a second session cannot follow through the open quest door"
    );
    assert_eq!(actor_cell(owner, &guest).await?, DOOR_APPROACH);
    walk_to(owner, admitted, cell(JIMMY_STOP), deadline).await
}

fn command_deadline(route_deadline: Instant) -> Instant {
    route_deadline.min(Instant::now() + Duration::from_secs(15))
}

fn cell(position: Position) -> Cell {
    (
        i32::from(position.x),
        i32::from(position.y),
        -i32::from(position.floor),
    )
}

async fn actor_cell(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<Cell> {
    let actor = admitted.runtime_actor.ok_or("city actor")?;
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    Ok((origin.x, origin.y, i32::from(origin.floor)))
}

async fn use_placement(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: TilePos,
    deadline: Instant,
) -> TestResult<UseDisposition> {
    let target = target(owner, at)?;
    let command = admitted.continuity.next_command_id;
    timeout_at(
        command_deadline(deadline),
        use_target(owner, admitted, command, &target),
    )
    .await
    .map_err(|_| format!("USE_INTENT {command} at {at:?} timed out"))?
}

async fn step_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    expected: Cell,
    deadline: Instant,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    timeout_at(command_deadline(deadline), async {
        super::super::desert_earned_route_fixtures::step(owner, admitted, direction).await?;
        assert_eq!(
            actor_cell(owner, admitted).await?,
            expected,
            "STEP {direction:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await
    .map_err(|_| format!("STEP_INTENT {command} {direction:?} to {expected:?} timed out"))??;
    Ok(())
}

async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    stop: Cell,
    deadline: Instant,
) -> TestResult {
    let session = *admitted;
    let owner = &*owner;
    drive(owner, admitted, async |peer| {
        walk_path(owner, &session, peer, stop, deadline).await
    })
    .await
}

async fn walk_path(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    peer: &mut Peer,
    stop: Cell,
    deadline: Instant,
) -> TestResult {
    let start = timeout_at(command_deadline(deadline), actor_cell(owner, admitted))
        .await
        .map_err(|_| format!("STEP_INTENT approach to {stop:?} timed out"))??;
    let occupied = [cell(IRIANA), cell(JIMMY)];
    let stairs = table_of(&owner.movement_cells).ok_or("city floor changes")?;
    let doors = BundleDoors(owner.bundle_map().ok_or("city map")?.facts.doors());
    let wrong_lanes = owner
        .callback_content()
        .iter()
        .filter(|callback| {
            callback
                .key
                .starts_with("oteryn:quest-callback/authored-top-of-the-city/")
                && callback.key.ends_with("-lost")
        })
        .flat_map(|callback| {
            callback
                .selector
                .position
                .into_iter()
                .chain(callback.selector.position_aliases.iter().copied())
        })
        .map(cell)
        .collect::<std::collections::BTreeSet<_>>();
    let ground = |(x, y, z)| {
        let cell = LogicalCell { x, y, z };
        if doors.blocks(cell)
            || occupied.contains(&(x, y, z))
            || (x, y, z) != stop && wrong_lanes.contains(&(x, y, z))
        {
            return Ground::Blocked;
        }
        match owner
            .movement_cells
            .index()
            .lookup(owner.movement_cells.scope(), cell)
        {
            Ok(CollisionClass::Walkable) => Ground::Walkable,
            Ok(CollisionClass::Blocked) => Ground::Blocked,
            Err(_) => Ground::Absent,
        }
    };

    // Keep the search within the Yalahar roofs and their approaches.
    let mut queue = VecDeque::from([start]);
    let mut previous = BTreeMap::<Cell, Option<(Cell, StepDirection)>>::from([(start, None)]);
    loop {
        let at = queue
            .pop_front()
            .ok_or_else(|| format!("no source STEP route from {start:?} to {stop:?}"))?;
        if at == stop {
            break;
        }
        for (direction, wire) in [
            (CardinalStep::North, StepDirection::North),
            (CardinalStep::East, StepDirection::East),
            (CardinalStep::South, StepDirection::South),
            (CardinalStep::West, StepDirection::West),
        ] {
            let Ok(next) = resolve_landing(stairs, ground, |_| true, at, direction) else {
                continue;
            };
            if !(32795..=32900).contains(&next.0)
                || !(31235..=31405).contains(&next.1)
                || !(4..=10).contains(&next.2)
            {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = previous.entry(next) {
                entry.insert(Some((at, wire)));
                queue.push_back(next);
            }
        }
    }
    let mut path = Vec::new();
    let mut cursor = stop;
    while let Some(&(parent, direction)) = previous.get(&cursor).and_then(Option::as_ref) {
        path.push((cursor, direction));
        cursor = parent;
    }
    for (expected, direction) in path.into_iter().rev() {
        framed_step(owner, admitted, peer, direction, expected, deadline).await?;
    }
    Ok(())
}

async fn framed_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    peer: &mut Peer,
    direction: StepDirection,
    expected: Cell,
    deadline: Instant,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("city actor")?;
    let caps = admitted.continuity.selected_capabilities;
    let diagonal =
        caps.contains(oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1);
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let command = peer.next;
    let reply = timeout_at(
        command_deadline(deadline),
        peer.send(command, 1, &encode_step_intent(direction)),
    )
    .await
    .map_err(|_| format!("STEP_INTENT {command} to {expected:?} timed out"))??;
    let result = decode_step_result_profile(&reply, caps.contains(13), diagonal).map_err(debug)?;
    assert_eq!(result.disposition, StepDisposition::Moved);
    let after = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let position = after.position();
    assert_eq!(
        (position.x, position.y, i32::from(position.floor)),
        expected,
        "STEP {direction:?}"
    );
    assert_eq!(after.revision(), before.revision() + 1);
    Ok(())
}
