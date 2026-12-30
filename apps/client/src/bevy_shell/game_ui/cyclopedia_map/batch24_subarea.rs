//! The map goes to the sub-area that the player picked, in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::{
    cyclopedia_map::geometry as wire,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};

const HARBOUR: u32 = 1;
const QUAYS: u32 = 2;
const WAREHOUSE: u32 = 3;
// Both rows lie where the pinned map art covers floor 7: without art the map gives way to a message.
const QUAYS_BOUNDS: [u16; 4] = [32340, 32200, 32342, 32200];
const WAREHOUSE_BOUNDS: [u16; 4] = [32300, 32150, 32309, 32150];

/// A button that takes a click now.
fn ready_control(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Action), Without<bevy::ui::InteractionDisabled>>()
        .iter(world)
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
}

fn press(client: &mut Client, what: &str, kind: Kind) -> TestResult {
    client.click_scrolled(what, |app| ready_control(app, kind))
}

/// The part of the world that the map shows.
fn shown(app: &mut App) -> Option<([u16; 4], i8)> {
    let world = app.world_mut();
    world
        .query::<&terrain::Terrain>()
        .iter(world)
        .next()
        .map(|terrain| (terrain.bounds, terrain.floor))
}

/// The next map request: a prefix of two bytes, the area, the floor (127 is the area list) and
/// the first page.
fn request(client: &mut Client, area: u8, floor: u8) -> TestResult<FeatureCommand> {
    let outbox = client.outbox.clone();
    let command = client.command("map request", |command| {
        outbox.fixture_feature_command(command)
    })?;
    assert_eq!((command.capability, command.kind), (57, 72));
    assert_eq!(command.payload, [255, 1, area, 0, 0, 0, floor, 0, 0]);
    Ok(command)
}

fn answer(
    client: &Client,
    command: &FeatureCommand,
    status: CommandStatus,
    reply: Option<wire::Reply>,
) -> TestResult {
    let payload = match reply {
        Some(reply) => wire::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        None => Vec::new(),
    };
    client.outbox.bevy_cyclopedia_map_reply(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        },
    );
    Ok(())
}

/// `cyclopedia::atlas::project` of the server sends the areas of a parent and the rows of an
/// area in these forms.
fn areas(parent: u32, areas: &[(u32, &str)]) -> wire::Reply {
    wire::Reply::Areas(wire::AreaPage {
        parent,
        after: 0,
        next: None,
        areas: areas
            .iter()
            .map(|(id, name)| wire::Area {
                id: *id,
                parent,
                name: (*name).into(),
            })
            .collect(),
    })
}

/// A sub-area of one row of tiles.
fn row(area: u32, bounds: [u16; 4]) -> wire::Reply {
    wire::Reply::Geometry(wire::GeometryPage {
        area,
        floor: 7,
        page: 0,
        next: None,
        total: 1,
        bounds,
        runs: vec![wire::Run {
            y: bounds[1],
            begin: bounds[0],
            end: bounds[2] + 1,
            subarea: area,
        }],
    })
}

#[test]
fn the_map_goes_to_the_picked_subarea_after_a_refused_try() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_cyclopedia_map_selected();
                Ok(())
            })?;
            client.app.world_mut().resource_mut::<terrain::Cache>().root =
                Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
            let accepted = CommandStatus::Accepted;
            client.link()?.cyclopedia_atlas_open();
            let regions = request(&mut client, 0, 127)?;
            let harbour = areas(0, &[(HARBOUR, "Harbour")]);
            answer(&client, &regions, accepted, Some(harbour))?;
            client.wait("the region", |app| has_text(app, "> 1: Harbour"))?;

            press(&mut client, "Subareas", Kind::Atlas(3))?;
            let list = request(&mut client, 1, 127)?;
            let names = areas(HARBOUR, &[(QUAYS, "Quays"), (WAREHOUSE, "Warehouse")]);
            answer(&client, &list, accepted, Some(names))?;
            client.wait("the sub-areas", |app| has_text(app, "> 2: Quays"))?;
            press(&mut client, "Load footprint", Kind::Atlas(5))?;
            let quays = request(&mut client, 2, 7)?;
            answer(&client, &quays, accepted, Some(row(QUAYS, QUAYS_BOUNDS)))?;
            client.wait("the map of the quays", |app| {
                shown(app) == Some((QUAYS_BOUNDS, 7))
            })?;

            press(&mut client, "Next area", Kind::Atlas(2))?;
            client.wait("the picked sub-area", |app| {
                has_text(app, "> 3: Warehouse") && shown(app).is_none()
            })?;
            press(&mut client, "Load footprint", Kind::Atlas(5))?;
            let refused = request(&mut client, 3, 7)?;
            answer(&client, &refused, CommandStatus::Rejected, None)?;
            client.wait("the refusal", |app| {
                has_text(app, "Atlas unavailable in this scope") && shown(app).is_none()
            })?;

            press(&mut client, "Load footprint", Kind::Atlas(5))?;
            let warehouse = request(&mut client, 3, 7)?;
            let tiles = row(WAREHOUSE, WAREHOUSE_BOUNDS);
            answer(&client, &warehouse, accepted, Some(tiles))?;
            client.wait("the map of the warehouse", |app| {
                shown(app) == Some((WAREHOUSE_BOUNDS, 7))
                    && has_text(app, "Warehouse — floor 7")
                    && has_text(app, "Area geometry loaded")
            })?;
        }
        Ok(())
    })
}
