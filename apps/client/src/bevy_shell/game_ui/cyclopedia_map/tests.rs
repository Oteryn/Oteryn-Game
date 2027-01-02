//! The Map tab driven by the player's pointer and keys, against a scripted server.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        game_ui::parts::{Combo, HoverText},
    },
    combat_input::PlayCommand,
    play::feature_local_minimap::input::AtlasFlagIcon,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    text::EditableText,
    ui::{Checked, InteractionDisabled},
};
use oteryn_client_runtime::{
    cyclopedia_map::{self as map, geometry as wire},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};

const REGION: &str = "cyclopedia.map.region";
const SUBAREA: &str = "cyclopedia.map.subarea";
const STATUS: &str = "cyclopedia.map.status";
const NOTICE: &str = "cyclopedia.map.notice";
const GOLD: &str = "cyclopedia.map.gold";
const VIEW: &str = "cyclopedia.map.view";
const TINT: &str = "cyclopedia.map.tint";
const HARBOUR: u32 = 1;
const QUAYS: u32 = 2;
const WAREHOUSE: u32 = 3;
/// Where the pinned satellite files cover floor 6 with floor 7 seen below it.
const COVERED: [u16; 4] = [32064, 30994, 32113, 31043];

fn reads(app: &mut App, name: &str) -> String {
    named(app, name)
        .and_then(|entity| app.world().get::<Text>(entity))
        .map(|text| text.0.clone())
        .unwrap_or_default()
}
fn has_text(app: &mut App, part: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility)>()
        .iter(world)
        .any(|(text, shown)| shown.get() && text.0.contains(part))
}
fn control(app: &mut App, wanted: Control) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (*control == wanted).then_some(entity))
}
fn press(client: &mut Client, wanted: Control) -> TestResult {
    client.option_press(&format!("{wanted:?}"), |app| control(app, wanted))
}
fn is_checked(client: &mut Client, wanted: Control) -> bool {
    control(&mut client.app, wanted)
        .is_some_and(|entity| client.app.world().get::<Checked>(entity).is_some())
}
fn is_disabled(app: &mut App, entity: Option<Entity>) -> bool {
    entity.is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_some())
}
fn state(client: &Client) -> &State {
    client.app.world().resource::<State>()
}
/// Chooses an entry of a combo box by its text.
fn pick(client: &mut Client, combo: &str, option: &str) -> TestResult {
    client.wait(option, |app| {
        named(app, combo)
            .and_then(|entity| app.world().get::<Combo>(entity))
            .is_some_and(|combo| combo.options.iter().any(|found| found == option))
    })?;
    client.option_press(combo, |app| named(app, combo))?;
    client.click(option, |app| {
        let menu = named(app, "Combo box menu")?;
        let world = app.world();
        let frame = *world.get::<Children>(menu)?.first()?;
        let entries = *world.get::<Children>(frame)?.first()?;
        world.get::<Children>(entries)?.iter().find(|entry| {
            world.get::<Children>(*entry).is_some_and(|texts| {
                texts
                    .iter()
                    .any(|text| world.get::<Text>(text).is_some_and(|text| text.0 == option))
            })
        })
    })
}
fn chosen(app: &mut App, combo: &str) -> String {
    named(app, combo)
        .and_then(|entity| app.world().get::<Combo>(entity))
        .and_then(|combo| combo.options.get(combo.selected).cloned())
        .unwrap_or_default()
}

/// The next command of the map; the server gets nothing else from the tab.
fn command(client: &mut Client, what: &str) -> TestResult<FeatureCommand> {
    let outbox = client.outbox.clone();
    client.command(what, |command| {
        outbox
            .fixture_feature_command(command)
            .filter(|command| command.capability == 57)
    })
}
fn answer(client: &Client, command: &FeatureCommand, payload: Vec<u8>) {
    respond(client, command, CommandStatus::Accepted, payload);
}
fn respond(client: &Client, command: &FeatureCommand, status: CommandStatus, payload: Vec<u8>) {
    client.outbox.bevy_cyclopedia_map_reply(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload,
        },
    );
}
/// The atlas request of the area and floor (127 is the list of areas).
fn atlas(client: &mut Client, area: u32, floor: i8, after: u16) -> TestResult<FeatureCommand> {
    let command = command(client, "atlas request")?;
    let request = wire::decode_request(&command.payload)
        .map_err(|error| format!("{error:?}: {command:?}"))?;
    assert_eq!(request, Request { area, floor, after });
    Ok(command)
}
fn encode(reply: &wire::Reply) -> TestResult<Vec<u8>> {
    wire::encode_reply(reply).map_err(|error| format!("{error:?}").into())
}
/// `cyclopedia::atlas::project` of the server sends the areas of a parent in this form.
fn areas(parent: u32, after: u16, next: Option<u16>, areas: &[(u32, &str)]) -> TestResult<Vec<u8>> {
    encode(&wire::Reply::Areas(wire::AreaPage {
        parent,
        after,
        next,
        areas: areas
            .iter()
            .map(|(id, name)| Area {
                id: *id,
                parent,
                name: (*name).into(),
            })
            .collect(),
    }))
}
/// One row of tiles in the upper left corner of the bounds.
fn tiles(area: u32, floor: i8, bounds: [u16; 4], subareas: &[u32]) -> TestResult<Vec<u8>> {
    encode(&wire::Reply::Geometry(wire::GeometryPage {
        area,
        floor,
        page: 0,
        next: None,
        total: subareas.len() as u32,
        bounds,
        runs: (bounds[0]..)
            .zip(subareas)
            .map(|(x, subarea)| wire::Run {
                y: bounds[1],
                begin: x,
                end: x + 1,
                subarea: *subarea,
            })
            .collect(),
    }))
}
fn result(found: u8, pool: u64, visible: Vec<(u16, u16, i8)>) -> map::MapResult {
    map::MapResult {
        code: 0,
        revision: 1,
        discovered: false,
        found,
        area_percent: 20,
        pool,
        epoch: 1,
        improved: false,
        visible,
    }
}
/// Answers an exploration command and the question for the discovery speed that follows it.
fn explore(client: &Client, command: &FeatureCommand, result: &map::MapResult) -> TestResult {
    let payload = map::encode_wire_result(result).map_err(|error| format!("{error:?}"))?;
    answer(client, command, payload);
    let speed = client.outbox.fixture_next_feature().ok_or("speed query")?;
    assert_eq!(speed.kind, map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY);
    answer(client, &speed, 0_u16.to_le_bytes().to_vec());
    Ok(())
}
/// The next command is this operation of the exploration.
fn operation(client: &mut Client, operation: u8, amount: u32) -> TestResult<FeatureCommand> {
    let command = command(client, "exploration")?;
    let expected = map::request(operation, amount).map_err(|error| format!("{error:?}"))?;
    assert_eq!((command.kind, command.payload.clone()), expected);
    Ok(command)
}

/// The open tab; the server has named one region and the state of the exploration.
fn tab(size: [u32; 2]) -> TestResult<Client> {
    with(size, |_| {})
}
fn with(size: [u32; 2], prepare: impl FnOnce(&crate::play::Outbox)) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        outbox.bevy_cyclopedia_map_selected();
        prepare(outbox);
        Ok(())
    })?;
    open(&mut client)?;
    Ok(client)
}
/// The open tab with the pinned map files of the repository.
fn with_files(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        outbox.bevy_cyclopedia_map_selected();
        Ok(())
    })?;
    client.app.world_mut().resource_mut::<terrain::Cache>().root =
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    open(&mut client)?;
    Ok(client)
}
fn open(client: &mut Client) -> TestResult {
    client.link()?.cyclopedia_atlas_open();
    let regions = atlas(client, 0, 127, 0)?;
    answer(
        client,
        &regions,
        areas(0, 0, None, &[(HARBOUR, "Harbour")])?,
    );
    let query = operation(client, 0, 0)?;
    explore(client, &query, &result(0, 0, Vec::new()))?;
    client.wait("the exploration", |app| {
        reads(app, STATUS).contains("Points of interest: 0/7")
    })
}
/// Chooses the harbour, whose subareas and tiles the server sends.
fn harbour(client: &mut Client, floor: i8, bounds: [u16; 4], subareas: &[u32]) -> TestResult {
    pick(client, REGION, "Harbour")?;
    let list = atlas(client, HARBOUR, 127, 0)?;
    let names = [(QUAYS, "Quays"), (WAREHOUSE, "Warehouse")];
    answer(client, &list, areas(HARBOUR, 0, None, &names)?);
    let footprint = atlas(client, HARBOUR, floor, 0)?;
    answer(client, &footprint, tiles(HARBOUR, floor, bounds, subareas)?);
    Ok(())
}
/// The map shows this place in the middle.
fn at(client: &mut Client, camera: (i32, i32), floor: i8) -> TestResult {
    client.wait(&format!("the map at {camera:?}, {floor}"), |app| {
        let state = app.world().resource::<State>();
        (state.camera, state.floor) == (camera, floor)
    })
}
/// The colours of the tinted tiles.
fn tints(app: &mut App) -> Vec<[u8; 4]> {
    let Some(tint) = named(app, TINT) else {
        return Vec::new();
    };
    let world = app.world();
    if world
        .get::<Node>(tint)
        .is_none_or(|node| node.display == Display::None)
    {
        return Vec::new();
    }
    let mut found: Vec<[u8; 4]> = world
        .get::<ImageNode>(tint)
        .and_then(|node| world.resource::<Assets<Image>>().get(&node.image))
        .and_then(|image| image.data.as_ref())
        .map(|data| data.as_chunks::<4>().0.to_vec())
        .unwrap_or_default();
    found.retain(|pixel| pixel[3] != 0);
    found.sort_unstable();
    found.dedup();
    found
}
/// The marks on the map with their texts.
fn flags(app: &mut App) -> Vec<((i32, i32), String)> {
    let world = app.world_mut();
    let mut flags: Vec<_> = world
        .query::<(&overlay::Flag, &HoverText)>()
        .iter(world)
        .map(|(flag, text)| (flag.0, text.0.clone()))
        .collect();
    flags.sort();
    flags
}
fn is_open(client: &Client) -> TestResult<bool> {
    Ok(client.link()?.cyclopedia_map_panel().geometry.open)
}
fn silent(client: &mut Client, frames: usize) -> TestResult {
    for _ in 0..frames {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            let shown = format!("{command:?}");
            if client
                .outbox
                .fixture_feature_command(command)
                .is_some_and(|command| command.capability == 57)
            {
                return Err(format!("unexpected {shown}").into());
            }
        }
    }
    Ok(())
}
fn moved(client: &Client, sequence: u64, x: i32, y: i32, floor: i16) {
    client
        .outbox
        .push(vec![oteryn_session::SessionEvent::WorldSpatial(
            oteryn_session::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::WorldSpatialObservation {
                    content_generation: [1; 32],
                    actor_position: oteryn_session::ActorPosition { x, y, floor },
                },
            },
        )]);
}
fn mark(client: &mut Client, at: (i32, i32, i16), label: &str, icon: u8) -> TestResult {
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    let view = &mut owner.play.as_mut().ok_or("play")?.view;
    Ok(view.edit_minimap_marker(at, label.into(), icon)?)
}
#[test]
fn cyclopedia_map_opens_in_bevy_and_closes_on_session_end() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.link()?.cyclopedia_atlas_open();
        client.wait("the reason", |app| {
            reads(app, NOTICE).contains("Unavailable in this session")
        })?;
        client.shown("the map", |app| named(app, VIEW))?;
        client.app.world_mut().non_send_mut::<HostOwner>().play = None;
        client.wait("no window", |app| named(app, VIEW).is_none())
    })
}

#[test]
fn cyclopedia_map_bevy_browses_subareas_and_submits_poi_exploration() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            harbour(&mut client, 7, [100, 100, 142, 100], &[QUAYS, WAREHOUSE])?;
            at(&mut client, (121, 100), 7)?;
            client.wait("the tint", |app| tints(app).len() == 2)?;

            pick(&mut client, SUBAREA, "Quays")?;
            let quays = atlas(&mut client, QUAYS, 7, 0)?;
            let row = [100, 100, 102, 100];
            answer(&client, &quays, tiles(QUAYS, 7, row, &[QUAYS; 3])?);
            at(&mut client, (101, 100), 7)?;
            client.wait("one tint", |app| tints(app).len() == 1)?;
            // Another floor asks for the tiles of the same subarea there.
            press(&mut client, Control::Floor(1))?;
            let below = atlas(&mut client, QUAYS, 8, 0)?;
            answer(&client, &below, tiles(QUAYS, 8, row, &[QUAYS; 3])?);
            press(&mut client, Control::Floor(-1))?;
            let above = atlas(&mut client, QUAYS, 7, 0)?;
            answer(&client, &above, tiles(QUAYS, 7, row, &[QUAYS; 3])?);

            press(&mut client, Control::Explore(Intent::Start))?;
            let start = operation(&mut client, 1, 0)?;
            explore(&client, &start, &result(1, 0, vec![(101, 100, 7)]))?;
            client.wait("the found point", |app| {
                reads(app, STATUS).contains("Points of interest: 1/7")
                    && flags(app) == [((101, 100), "Point of interest".to_owned())]
            })?;
            press(&mut client, Control::Explore(Intent::Find))?;
            let find = operation(&mut client, 3, 0)?;
            explore(&client, &find, &result(1, 0, Vec::new()))?;
            client.wait("no point", |app| flags(app).is_empty())?;
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_map_bevy_resets_pois_donates_and_pages_the_region_atlas() -> TestResult {
    use oteryn_client_runtime::cyclopedia_map::region_atlas;
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            press(&mut client, Control::Explore(Intent::Shuffle))?;
            let reset = operation(&mut client, 2, 0)?;
            explore(&client, &reset, &result(0, 0, Vec::new()))?;

            gold(&mut client, "500")?;
            press(&mut client, Control::Explore(Intent::Donate))?;
            let donate = operation(&mut client, 4, 500)?;
            let paid = map::encode_wire_result(&result(0, 1_500, Vec::new()))
                .map_err(|error| format!("{error:?}"))?;
            answer(&client, &donate, paid);
            client.wait("the pool", |app| {
                reads(app, STATUS).contains("Gold pool: 1,500")
            })?;

            // Every page of the atlas comes by itself.
            press(&mut client, Control::Areas)?;
            let page = |next, area, name: &str| {
                region_atlas::encode(&region_atlas::Page {
                    next,
                    areas: vec![
                        region_atlas::Area {
                            id: HARBOUR,
                            parent: 0,
                            name: "Harbour".into(),
                        },
                        region_atlas::Area {
                            id: area,
                            parent: HARBOUR,
                            name: name.into(),
                        },
                    ],
                    runs: vec![region_atlas::Run {
                        area,
                        x: 100 + area as u16,
                        end: 101 + area as u16,
                        y: 100,
                        floor: 7,
                    }],
                })
                .map_err(|error| format!("{error:?}"))
            };
            let first = operation(&mut client, 5, 0)?;
            answer(&client, &first, page(Some(9), QUAYS, "Quays")?);
            let second = operation(&mut client, 5, 9)?;
            answer(&client, &second, page(None, WAREHOUSE, "Warehouse")?);
            client.wait("both areas", |app| tints(app).len() == 2)?;
            silent(&mut client, 5)?;
            press(&mut client, Control::Areas)?;
            client.wait("no tint", |app| tints(app).is_empty())?;
        }
        Ok(())
    })
}

/// The window blocks everything under it, so both ways out must work at any moment.
#[test]
fn cyclopedia_map_closes_with_escape_and_with_close_while_a_page_loads() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for close in [true, false] {
                let mut client = tab(size)?;
                pick(&mut client, REGION, "Harbour")?;
                atlas(&mut client, HARBOUR, 127, 0)?;
                if close {
                    client.click("Close", |app| button_captioned(app, "Close"))?;
                } else {
                    client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
                    client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
                }
                client.wait("no window", |app| named(app, VIEW).is_none())?;
                assert!(!is_open(&client)?);
            }
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_map_renders_the_confirmed_discovery_speed_bonus() -> TestResult {
    const SPEED: &str = "cyclopedia.map.speed";
    fn hint(app: &mut App) -> String {
        named(app, SPEED)
            .and_then(|entity| app.world().get::<HoverText>(entity))
            .map(|text| text.0.clone())
            .unwrap_or_default()
    }
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        let progress = map::encode_wire_result(&result(7, 0, Vec::new()))
            .map_err(|error| format!("{error:?}"))?;
        for (status, payload, shown, text) in [
            (
                CommandStatus::Accepted,
                147_u16.to_le_bytes().to_vec(),
                "Discovery speed: +147",
                "Current discovery speed bonus: +147",
            ),
            (
                CommandStatus::Rejected,
                Vec::new(),
                "",
                "Current discovery speed unavailable",
            ),
            (
                CommandStatus::Rejected,
                147_u16.to_le_bytes().to_vec(),
                "",
                "Current discovery speed unavailable",
            ),
            (
                CommandStatus::Accepted,
                vec![0],
                "",
                "Current discovery speed unavailable",
            ),
        ] {
            press(&mut client, Control::Explore(Intent::Query))?;
            let query = operation(&mut client, 0, 0)?;
            answer(&client, &query, progress.clone());
            let speed = client.outbox.fixture_next_feature().ok_or("speed query")?;
            assert_eq!(speed.kind, map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY);
            respond(&client, &speed, status, payload);
            client.wait(text, |app| {
                reads(app, SPEED) == shown && hint(app).contains(text)
            })?;
        }
        Ok(())
    })
}

/// Waits for the picture of the present view and returns its pixels.
fn ground(client: &mut Client) -> TestResult<Vec<u8>> {
    let mut found = None;
    client.wait("the painted map", |app| {
        let world = app.world();
        let state = world.resource::<State>();
        let Some((look, explored, image)) = world.resource::<terrain::Cache>().painted() else {
            return false;
        };
        let opacity = if state.surface == Some(true) && state.floor < SEA {
            state.separator
        } else {
            100
        };
        let now = terrain::Look {
            sight: state.sight(),
            surface: state.surface == Some(true),
            opacity,
        };
        if look == now && !explored {
            found = world
                .resource::<Assets<Image>>()
                .get(image)
                .and_then(|image| image.data.clone());
        }
        found.is_some()
    })?;
    found.ok_or_else(|| "map pixels".into())
}

#[test]
fn area_view_and_separator_change_the_rendered_map_pixels() -> TestResult {
    scenario(|| {
        let mut client = with_files(SIZES[0])?;
        client.wait("the satellite view", |app| {
            app.world().resource::<State>().surface == Some(true)
        })?;
        press(&mut client, Control::Floor(-1))?;
        harbour(&mut client, 6, COVERED, &[QUAYS])?;
        let full = ground(&mut client)?;
        assert!(is_checked(&mut client, Control::Surface));

        press(&mut client, Control::Map)?;
        let plain = ground(&mut client)?;
        assert!(
            is_checked(&mut client, Control::Map) && !is_checked(&mut client, Control::Surface)
        );
        assert!(plain != full, "both views need distinct imagery");
        let slider = named(&mut client.app, "cyclopedia.map.separator");
        assert!(is_disabled(&mut client.app, slider));
        press(&mut client, Control::Surface)?;
        assert!(ground(&mut client)? == full);

        client.option_slide("cyclopedia.map.separator", 0.1)?;
        let part = state(&client).separator;
        assert!((1..100).contains(&part), "{part}");
        let faded = ground(&mut client)?;
        client.option_slide("cyclopedia.map.separator", 0.9)?;
        assert_eq!(state(&client).separator, 0);
        let clear = ground(&mut client)?;
        let mut compared = 0;
        for ((full, faded), clear) in full
            .as_chunks::<4>()
            .0
            .iter()
            .zip(faded.as_chunks::<4>().0)
            .zip(clear.as_chunks::<4>().0)
        {
            // Only the floor below shows here.
            if clear[3] == 0 && full[0] > 40 {
                compared += 1;
                let expected = i32::from(full[0]) * i32::from(part) / 100;
                assert!(
                    (i32::from(faded[0]) - expected).abs() <= 2,
                    "{part}%: {faded:?} from {full:?}"
                );
            }
        }
        assert!(compared > 0);

        // Underground there is only the Map View, which stays when the player comes back up.
        for _ in 0..2 {
            press(&mut client, Control::Floor(1))?;
        }
        client.wait("the map view", |app| {
            let surface = control(app, Control::Surface);
            app.world().resource::<State>().surface == Some(false) && is_disabled(app, surface)
        })?;
        press(&mut client, Control::Floor(-1))?;
        client.wait("the choice", |app| {
            let surface = control(app, Control::Surface);
            !is_disabled(app, surface)
        })?;
        assert!(is_checked(&mut client, Control::Map));
        Ok(())
    })
}

#[test]
fn atlas_flag_filters_group_additional_local_icons_under_tick() {
    use overlay::mark_of;
    // Each of the client's twenty icons has its own box, an unknown one counts as the first.
    for id in 0..20 {
        assert_eq!(mark_of(AtlasFlagIcon::Local(id)), id);
    }
    for id in [20, 21, u8::MAX] {
        assert_eq!(mark_of(AtlasFlagIcon::Local(id)), 0);
    }
    assert_eq!(mark_of(AtlasFlagIcon::Quest), QUEST);
    assert_eq!(mark_of(AtlasFlagIcon::Personal), PERSONAL);
}

/// The dots of a drawn mark with their colour.
fn dots(world: &World, mark: Entity) -> TestResult<(Vec<(Val, Val)>, Color)> {
    let drawing = world
        .get::<Children>(mark)
        .and_then(|children| children.first())
        .ok_or("the drawn mark")?;
    let mut places = Vec::new();
    let mut ink = Color::NONE;
    for dot in world.get::<Children>(*drawing).ok_or("dots")? {
        let node = world.get::<Node>(*dot).ok_or("dot node")?;
        ink = world.get::<BackgroundColor>(*dot).ok_or("dot colour")?.0;
        assert_eq!((node.width, node.height), (px(2.), px(2.)));
        places.push((node.left, node.top));
    }
    Ok((places, ink))
}

#[test]
fn cyclopedia_map_flag_renderer_draws_local_pixels_and_unknown_fallback() -> TestResult {
    use overlay::{mark_of, symbol};
    let mut world = World::new();
    for (icon, rows, color) in [
        (
            AtlasFlagIcon::Local(12),
            [15, 9, 15, 6],
            Some(Color::srgb_u8(255, 255, 204)),
        ),
        (
            AtlasFlagIcon::Local(4),
            [9, 6, 6, 9],
            Some(Color::srgb_u8(255, 0, 51)),
        ),
    ] {
        let flag = world.spawn(Node::default()).id();
        symbol(&mut world.commands(), flag, mark_of(icon));
        world.flush();
        let (mut places, ink) = dots(&world, flag)?;
        assert_eq!(Some(ink), color, "{icon:?}");
        for (y, row) in rows.into_iter().enumerate() {
            for x in 0..4 {
                if row & (8 >> x) != 0 {
                    let place = (px(x as f32 * 2.), px(y as f32 * 2.));
                    let index = places
                        .iter()
                        .position(|found| *found == place)
                        .ok_or_else(|| format!("{icon:?} has no dot at {place:?}"))?;
                    places.swap_remove(index);
                }
            }
        }
        assert!(places.is_empty(), "{icon:?}: {places:?}");
    }
    let drawn: Vec<_> = [
        AtlasFlagIcon::Local(0),
        AtlasFlagIcon::Local(u8::MAX),
        AtlasFlagIcon::Quest,
        AtlasFlagIcon::Personal,
    ]
    .into_iter()
    .map(|icon| {
        let flag = world.spawn(Node::default()).id();
        symbol(&mut world.commands(), flag, mark_of(icon));
        world.flush();
        dots(&world, flag)
    })
    .collect::<TestResult<_>>()?;
    assert_eq!(drawn[0], drawn[1], "an unknown icon looks like the first");
    assert!(drawn[2] != drawn[3] && drawn[2] != drawn[0]);
    Ok(())
}

/// Each box shows and hides its marks; every mark is hidden when the tab opens.
#[test]
fn cyclopedia_map_renders_shared_local_marker_shapes_and_palettes() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            for (x, label, icon) in [(95, "Skull", 12), (100, "North", 14), (105, "South", 15)] {
                mark(&mut client, (x, 97, 7), label, icon)?;
            }
            for _ in 0..3 {
                client.app.update();
            }
            assert!(flags(&mut client.app).is_empty(), "nothing is ticked yet");
            press(&mut client, Control::Mark(12))?;
            client.wait("the skull", |app| {
                flags(app) == [((95, 97), "Skull".to_owned())]
            })?;
            assert!(is_checked(&mut client, Control::Mark(12)));
            press(&mut client, Control::ShowAll)?;
            client.wait("all marks", |app| flags(app).len() == 3)?;
            for icon in [12, 14, 15] {
                assert!(is_checked(&mut client, Control::Mark(icon)));
                let world = client.app.world_mut();
                let place = 95
                    + if icon == 12 {
                        0
                    } else {
                        (i32::from(icon) - 13) * 5
                    };
                let flag = world
                    .query::<(Entity, &overlay::Flag)>()
                    .iter(world)
                    .find_map(|(entity, flag)| (flag.0.0 == place).then_some(entity))
                    .ok_or("flag")?;
                let shown = dots(client.app.world(), flag)?;
                let button = control(&mut client.app, Control::Mark(icon)).ok_or("box")?;
                assert_eq!(shown, dots(client.app.world(), button)?, "{icon}");
            }
            press(&mut client, Control::Mark(12))?;
            client.wait("two marks", |app| flags(app).len() == 2)?;
            assert!(!is_checked(&mut client, Control::ShowAll), "one is hidden");
            press(&mut client, Control::Mark(12))?;
            client.wait("all marks again", |app| flags(app).len() == 3)?;
            assert!(is_checked(&mut client, Control::ShowAll));
            press(&mut client, Control::ShowAll)?;
            client.wait("no marks", |app| flags(app).is_empty())?;
        }
        Ok(())
    })
}

#[test]
fn cyclopedia_map_queries_and_draws_area_and_subarea_raid_warnings() -> TestResult {
    use oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_QUERY;
    use oteryn_protocol_oteryn::cyclopedia::raid_warnings::{self, Warning};
    fn raids(client: &mut Client) -> TestResult<FeatureCommand> {
        client.command("raid warnings", |command| match command {
            PlayCommand::Feature(command)
                if command.capability == raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1 =>
            {
                Some(command)
            }
            _ => None,
        })
    }
    fn tell(client: &Client, warnings: &[Warning]) -> TestResult {
        client
            .outbox
            .cyclopedia_raid_warnings_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: raid_warnings::encode(warnings).map_err(|error| format!("{error:?}"))?,
            });
        Ok(())
    }
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        harbour(&mut client, 7, [100, 100, 103, 100], &[QUAYS, WAREHOUSE])?;
        client.wait("the tint", |app| tints(app).len() == 2)?;
        assert!(!has_text(&mut client.app, "Raids"));
        client.outbox.cyclopedia_raid_warnings_initialize(true);
        let first = raids(&mut client)?;
        assert_eq!(first.kind, COMMAND_TYPE_CYCLOPEDIA_QUERY);
        assert_eq!(first.payload, raid_warnings::QUERY);
        let button = control(&mut client.app, Control::Raids);
        assert!(
            is_disabled(&mut client.app, button),
            "one question at a time"
        );
        let warning = |subarea| Warning {
            area: HARBOUR,
            subarea,
        };
        tell(&client, &[warning(None), warning(Some(QUAYS))])?;
        client.wait("the raids", |app| {
            tints(app) == [[242, 31, 20, 191], [255, 128, 13, 153]]
                && reads(app, NOTICE).contains("Raids: Harbour")
        })?;
        press(&mut client, Control::Raids)?;
        assert_eq!(raids(&mut client)?, first);
        tell(&client, &[])?;
        client.wait("no raids", |app| {
            reads(app, NOTICE).contains("No active raid warnings")
                && tints(app).iter().all(|tint| tint[3] == 82)
        })
    })
}

#[test]
fn atlas_reflows_long_captions_and_refreshes_when_language_changes() -> TestResult {
    use oteryn_client_ui::localization::with_language;
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        gold(&mut client, "750")?;
        assert!(has_text(&mut client.app, "Navigation"));
        with_language(Language::Pl, || {
            client.app.update();
            client.app.update();
            for text in ["Nawigacja", "Widok mapy", "Filtr znaczników"] {
                assert!(has_text(&mut client.app, text), "{text}");
            }
            assert!(!has_text(&mut client.app, "Navigation"));
        });
        // The texts wrap in the column and the typed amount stays.
        let status = named(&mut client.app, STATUS).ok_or("status")?;
        let world = client.app.world();
        let node = world.get::<Node>(status).ok_or("status node")?;
        assert_eq!(node.width, percent(100.));
        assert_eq!(state(&client).gold, 750);
        Ok(())
    })
}

#[path = "donation_cases.rs"]
mod donation_cases;
use donation_cases::gold;

#[path = "batch24_subarea.rs"]
mod batch24_subarea;

#[path = "view_tests.rs"]
mod view_tests;

#[path = "batch35_walk.rs"]
mod batch35_walk;

#[path = "places_cases.rs"]
mod places_cases;
