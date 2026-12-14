//! Compile the authored Warrens and walk both loops through the native movement owner.

use super::TestResult;
use super::fixture::{debug, id};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelId, ChannelRuntimeV1, GameSessionId, NodeId, WorldId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::actor_spell::actor_movement::step_in_channel;
use crate::gameplay_transport::bundle_map_position::bundle_world_map;
use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::gameplay_transport::world_spatial::ActorPosition;
use crate::map::boot::BundleWorld;
use crate::map::floor::{BundleDoors, Cell, Ground, resolve_landing};
use crate::map::overlay::TilePos;
use crate::movement::CardinalStep::{East, North, South, West};
use oteryn_protocol_oteryn::world_map::decode_world_map_snapshot;
use std::collections::{BTreeSet, VecDeque};

const START: Cell = (32402, 31053, 7);
const ENTRY: Cell = (32401, 31053, 7);
const LANDING: Cell = (32516, 31024, 8);
const EXIT: Cell = (32514, 31024, 8);
const NORTH_DOWN: Cell = (32524, 31023, 8);
const NORTH_UP: Cell = (32524, 31023, 9);
const SOUTH_DOWN: Cell = (32517, 31030, 8);
const SOUTH_UP: Cell = (32517, 31030, 9);

fn tile((x, y, z): Cell) -> Option<TilePos> {
    Some(TilePos {
        x: x.try_into().ok()?,
        y: y.try_into().ok()?,
        floor: -i8::try_from(z).ok()?,
    })
}

#[test]
fn drift_watch_warrens_booted_walk_and_map_projection_round_trip() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("drift-watch-warrens", exercise)
}

fn exercise() -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("active native content")?;
    let bundle = super::source_world_crop::compile_regions(
        tile((ENTRY.0, 31022, 9)).ok_or("minimum")?,
        tile((32525, 31053, 7)).ok_or("maximum")?,
        tile(START).ok_or("approach")?,
        native,
        |diagnostic| {
            let at = (
                i32::from(diagnostic.x),
                i32::from(diagnostic.y),
                -i32::from(diagnostic.floor),
            );
            [START, ENTRY].contains(&at) || warren_floor(at)
        },
    )?;
    for (trigger, landing) in [(ENTRY, LANDING), (EXIT, START)] {
        assert_eq!(
            bundle
                .floors()
                .teleport(tile(trigger).ok_or("portal trigger")?),
            tile(landing)
        );
        assert_eq!(
            bundle
                .floors()
                .teleport(tile(landing).ok_or("portal landing")?),
            None,
            "a portal landing must be an ordinary tile"
        );
    }
    assert_reachable(&bundle)?;

    let room = activated.qualified_room();
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let generation = room.compiled().server_digest();
    let pin = ChannelContentPin::from_activation(
        world,
        activated.activation_sequence(),
        generation,
        room.compiled().client_digest(),
        bundle.frame_binding_digest(world),
        bundle.map_revision_digest(),
        (START.0, START.1, i16::try_from(START.2)?),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let session = GameSessionId::decode(&id(4)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;

    let mut states = ChannelSpellStates::default();
    let doors = BundleDoors(bundle.facts());
    let mut view = SessionMapView::default();
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let initial_map = bundle_world_map(&mut runtime, &cells, actor, &mut view, &mut items)
        .ok_or("surface map unavailable")?
        .map_err(debug)?;
    assert!(matches!(initial_map, Some(MapUpdate::Snapshot(_))));
    let mut now = 1_000_000;
    // At every floor change the owner must land exactly once and project the new window.
    for (direction, count, expected, floor_change) in [
        (West, 1, LANDING, true),
        (North, 2, (32516, 31022, 8), false),
        (East, 8, (32524, 31022, 8), false),
        (South, 1, (32524, 31024, 9), true),
        (West, 4, (32520, 31024, 9), false),
        (South, 5, (32520, 31029, 9), false),
        (West, 3, (32517, 31029, 9), false),
        (South, 1, (32517, 31031, 8), true),
        (West, 1, (32516, 31031, 8), false),
        (East, 1, (32517, 31031, 8), false),
        (North, 1, (32517, 31029, 9), true),
        (East, 3, (32520, 31029, 9), false),
        (North, 5, (32520, 31024, 9), false),
        (East, 4, (32524, 31024, 9), false),
        (North, 1, (32524, 31022, 8), true),
        (East, 1, (32525, 31022, 8), false),
        (South, 9, (32525, 31031, 8), false),
        (West, 9, (32516, 31031, 8), false),
        (North, 7, (32516, 31024, 8), false),
        (West, 1, (32515, 31024, 8), false),
        (West, 1, START, true),
    ] {
        for _ in 0..count {
            step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                now,
                direction,
                &doors,
                None,
            )
            .map_err(|error| format!("step toward {expected:?}: {error:?}"))?;
            now += 1_000_000;
        }
        let at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            (at.x, at.y, i32::from(at.floor)),
            expected,
            "after {count} {direction:?} step(s)"
        );
        if floor_change {
            let origin = ActorPosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            let Some(MapUpdate::Snapshot(snapshot)) =
                bundle_world_map(&mut runtime, &cells, actor, &mut view, &mut items)
                    .ok_or("portal or stair map unavailable")?
                    .map_err(debug)?
            else {
                return Err(format!("missing floor-change snapshot at {expected:?}").into());
            };
            let projected = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
            assert_eq!(projected.header.origin, origin);
            assert!(
                projected.tiles.iter().any(|tile| {
                    tile.position == origin && tile.ground_speed > 0 && !tile.items.is_empty()
                }),
                "landing terrain missing at {expected:?}"
            );
        }
    }
    Ok(())
}

fn warren_floor((x, y, z): Cell) -> bool {
    match z {
        8 => {
            ((32514..=32518).contains(&x) && (31022..=31027).contains(&y))
                || ((32516..=32525).contains(&x) && matches!(y, 31022 | 31031))
                || ((32524..=32525).contains(&x) && (31022..=31031).contains(&y))
                || ((32522..=32525).contains(&x) && (31024..=31027).contains(&y))
                || ((32516..=32517).contains(&x) && (31024..=31031).contains(&y))
        }
        9 => {
            ((32520..=32525).contains(&x) && (31022..=31026).contains(&y))
                || ((32515..=32520).contains(&x) && (31027..=31031).contains(&y))
        }
        _ => false,
    }
}

fn assert_reachable(bundle: &BundleWorld) -> TestResult {
    let triggers = [ENTRY, EXIT, NORTH_DOWN, NORTH_UP, SOUTH_DOWN, SOUTH_UP];
    let mut nodes = BTreeSet::from([START]);
    for z in [8, 9] {
        for x in 32514..=32525 {
            for y in 31022..=31031 {
                let at = (x, y, z);
                if warren_floor(at) {
                    assert!(
                        bundle.enterable(tile(at).ok_or("warren cell")?),
                        "{at:?} is blocked"
                    );
                    if !triggers.contains(&at) {
                        nodes.insert(at);
                    }
                }
            }
        }
    }

    let mut edges = Vec::new();
    for &from in &nodes {
        for direction in [North, East, South, West] {
            let landing = resolve_landing(
                bundle.floors(),
                |at| tile(at).map_or(Ground::Absent, |pos| bundle.qualification_step_ground(pos)),
                |at| tile(at).is_some_and(|pos| bundle.enterable(pos)),
                from,
                direction,
            );
            if let Ok(to) = landing
                && nodes.contains(&to)
            {
                edges.push((from, to));
            }
        }
    }

    for reverse in [false, true] {
        let mut reached = BTreeSet::from([START]);
        let mut pending = VecDeque::from([START]);
        while let Some(at) = pending.pop_front() {
            for &(from, to) in &edges {
                let (from, to) = if reverse { (to, from) } else { (from, to) };
                if from == at && reached.insert(to) {
                    pending.push_back(to);
                }
            }
        }
        let missing: Vec<_> = nodes.difference(&reached).copied().collect();
        assert!(
            missing.is_empty(),
            "unreachable walkable cells (reverse={reverse}): {missing:?}"
        );
    }
    Ok(())
}
