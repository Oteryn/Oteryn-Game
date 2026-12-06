//! Exercise the published Quarry–Cistern passage through the native movement owner.

use super::fixture::{debug, id};
use super::{TestResult, death_ml_loss_composed_fixtures, source_world_crop};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CharacterId, CharacterLease, GameSessionId, MovementLocalPosition,
    NodeId, WorldId,
};
use crate::map::floor::{BundleDoors, current_teleport, prepare_bundle_step};
use crate::map::overlay::TilePos;
use crate::movement::CardinalStep::{East, North, South, West};

const PORTAL: u16 = 1949;
const START: TilePos = tile(32515, 31026, -10);
const INGRESS: TilePos = tile(32513, 31025, -10);
const CISTERN_LANDING: TilePos = tile(32513, 31025, -11);
const EGRESS: TilePos = tile(32513, 31034, -11);
const QUARRY_LANDING: TilePos = tile(32513, 31034, -10);

const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

fn local(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

#[test]
fn native_step_crosses_the_cistern_seam_walks_both_circuits_and_returns() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("siltglass-cistern-step", exercise)
}

fn exercise() -> TestResult {
    // Every expected landing is authored in the source regions. The two
    // displacements happen on the STEP into INGRESS and EGRESS.
    let mut route = vec![
        (West, tile(32514, 31026, -10)),
        (West, tile(32513, 31026, -10)),
        (North, CISTERN_LANDING),
    ];
    route.extend((32514..=32516).map(|x| (East, tile(x, 31025, -11))));

    // Walk the short circuit from the west aisle through the shelf gauge at
    // (32523, 31026), then return to the same aisle waypoint.
    route.push((South, tile(32516, 31026, -11)));
    route.extend((32517..=32523).map(|x| (East, tile(x, 31026, -11))));
    route.extend((31027..=31031).map(|y| (South, tile(32523, y, -11))));
    route.extend((32516..=32522).rev().map(|x| (West, tile(x, 31031, -11))));
    route.extend((31023..=31030).rev().map(|y| (North, tile(32516, y, -11))));

    // Walk from the settling stair around the intake screen, spillway and
    // drain bench, then turn back down the west aisle toward the exit.
    route.extend((32517..=32534).map(|x| (East, tile(x, 31023, -11))));
    route.extend((31024..=31036).map(|y| (South, tile(32534, y, -11))));
    route.extend((32516..=32533).rev().map(|x| (West, tile(x, 31036, -11))));
    route.extend((31023..=31035).rev().map(|y| (North, tile(32516, y, -11))));
    route.extend((31024..=31034).map(|y| (South, tile(32516, y, -11))));
    route.extend([
        (West, tile(32515, 31034, -11)),
        (West, tile(32514, 31034, -11)),
        (West, QUARRY_LANDING),
    ]);
    route.extend((31031..=31033).rev().map(|y| (North, tile(32513, y, -10))));
    route.extend([
        (East, tile(32514, 31031, -10)),
        (East, tile(32515, 31031, -10)),
    ]);

    // source_world_crop boots the selected source B3 for these fixture IDs.
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, activation) =
        death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay activation")?;
    let room = activation.qualified_room();
    let bundle = source_world_crop::compile_regions(
        tile(32513, 31023, -11),
        tile(32534, 31036, -10),
        START,
        native,
        |diagnostic| {
            [START, INGRESS, EGRESS]
                .into_iter()
                .chain(route.iter().map(|&(_, at)| at))
                .any(|at| (at.x, at.y, at.floor) == (diagnostic.x, diagnostic.y, diagnostic.floor))
        },
    )?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let floors = bundle.floors();
    for (trigger, landing) in [(INGRESS, CISTERN_LANDING), (EGRESS, QUARRY_LANDING)] {
        assert_eq!(
            floors.teleport_for_source(trigger, |_| Some(PORTAL)),
            Some(landing)
        );
        assert_eq!(floors.teleport_for_source(trigger, |_| None), None);
        assert_eq!(current_teleport(&cells, trigger), Some(landing));
        assert_eq!(floors.teleport(landing), None);
        assert!(bundle.enterable(landing), "inert landing {landing:?}");
    }

    let start = local(START);
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        bundle.frame_binding_digest(world),
        bundle.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(44)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let session = GameSessionId::decode(&id(45)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let character = CharacterId::decode(&id(46)).map_err(debug)?;
    runtime
        .bind_attacker_lease(
            actor,
            session,
            CharacterLease::new(character, 1).map_err(debug)?,
        )
        .map_err(debug)?;
    assert_eq!(
        runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        start
    );

    let doors = BundleDoors(bundle.facts());
    for (direction, expected) in route {
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        let step = prepare_bundle_step(
            &runtime, &cells, actor, session, before, direction, false, &doors,
        )
        .map_err(|error| {
            format!(
                "STEP {direction:?} from {:?} to {expected:?}: {error:?}",
                before.position()
            )
        })?;
        let committed = runtime.commit_source_step(step).map_err(debug)?;
        assert_eq!(committed.position(), local(expected), "STEP {direction:?}");
        assert_eq!(
            runtime.read_actor_position(actor).map_err(debug)?,
            committed
        );
    }
    Ok(())
}
