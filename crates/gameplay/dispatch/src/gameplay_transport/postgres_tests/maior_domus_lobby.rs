//! Exercise the published lobby round trip through the native bundle STEP owner.
use super::TestResult;
use super::fixture::{debug, id};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelId, ChannelRuntimeV1, GameSessionId, NodeId, WorldId};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::actor_spell::actor_movement::step_in_channel;
use crate::map::{floor::BundleDoors, overlay::TilePos};
use crate::movement::CardinalStep::{North, West};

const fn at(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

const APPROACH: TilePos = at(33974, 32636, -1);
const ENTRANCE: TilePos = at(33973, 32636, -1);
const ARRIVAL: TilePos = at(33681, 32685, -15);
const LOBBY_WEST: TilePos = at(33680, 32685, -15);
const EXIT_APPROACH: TilePos = at(33679, 32685, -15);
const EXIT: TilePos = at(33679, 32684, -15);
const RETURN: TilePos = at(33975, 32636, -1);

#[test]
fn maior_domus_lobby_round_trip_through_native_step() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("maior-domus-lobby", exercise)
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
        at(EXIT.x, APPROACH.y, EXIT.floor),
        at(RETURN.x, ARRIVAL.y, RETURN.floor),
        APPROACH,
        native,
        |diagnostic| {
            // The entrance retains admitted ground and a canonical portal when
            // the non-production compiler omits this single provisional trim.
            if diagnostic.key == "donor:crystalserver@00ce02a5:item/53890"
                && (ENTRANCE.x, ENTRANCE.y, ENTRANCE.floor)
                    == (diagnostic.x, diagnostic.y, diagnostic.floor)
            {
                return false;
            }
            [
                APPROACH,
                ENTRANCE,
                ARRIVAL,
                LOBBY_WEST,
                EXIT_APPROACH,
                EXIT,
                RETURN,
            ]
            .into_iter()
            .any(|position| {
                (position.x, position.y, position.floor)
                    == (diagnostic.x, diagnostic.y, diagnostic.floor)
            })
        },
    )?;
    let room = activated.qualified_room();
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world,
        activated.activation_sequence(),
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        bundle.frame_binding_digest(world),
        bundle.map_revision_digest(),
        (
            i32::from(APPROACH.x),
            i32::from(APPROACH.y),
            -i16::from(APPROACH.floor),
        ),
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
    for (direction, expected) in [
        (West, ARRIVAL),
        (West, LOBBY_WEST),
        (West, EXIT_APPROACH),
        (North, RETURN),
        (West, APPROACH),
    ] {
        let (after, _) = step_in_channel(
            &mut runtime,
            &mut states,
            &cells,
            actor,
            session,
            1,
            direction,
            &doors,
            None,
        )
        .map_err(|error| format!("step toward {expected:?}: {error:?}"))?;
        let pos = after.position();
        assert_eq!(
            (pos.x, pos.y, pos.floor),
            (
                i32::from(expected.x),
                i32::from(expected.y),
                -i16::from(expected.floor),
            )
        );
    }
    Ok(())
}

#[test]
fn maior_domus_needs_both_vocations_and_three_occupied_energy_floors() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::maior_native_fixtures as maior;
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(maior::NAME, 256 << 20, || {
        super::quest_world_callbacks_fixtures::scenario(maior::NAME, maior::START, false)
    })
}
