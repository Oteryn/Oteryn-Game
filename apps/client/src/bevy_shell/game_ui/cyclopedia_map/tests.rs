use super::*;
use crate::{
    bevy_shell::owner::{ActivePlay, HostOwner, Phase},
    play::{PlayView, play_channel},
};
fn fixture(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.phase = Phase::Playing;
    owner.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .add_plugins(bevy::text::TextPlugin)
        .init_resource::<bevy::input_focus::InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    Ok(app)
}
fn has_text(app: &mut App, text: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|t| t.0.contains(text))
}
fn has_window_title(app: &mut App) -> bool {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .any(|(text, parent)| {
            text.0 == "Cyclopedia Map"
                && app
                    .world()
                    .get::<ChildOf>(parent.parent())
                    .is_some_and(|header| {
                        app.world()
                            .get::<crate::bevy_shell::window_drag::DraggableDialog>(header.parent())
                            .is_some()
                    })
        })
}
#[test]
fn cyclopedia_map_opens_in_bevy_and_closes_on_session_end() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, _receiver, _outbox) = play_channel();
    link.use_shared_frontend();
    link.cyclopedia_atlas_open();
    let mut app = fixture(link)?;
    assert!(has_window_title(&mut app));
    assert!(has_text(&mut app, "Unavailable in this session"));
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert!(!has_window_title(&mut app));
    Ok(())
}

#[test]
fn cyclopedia_map_bevy_browses_subareas_and_submits_poi_exploration()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{combat_input::PlayCommand, play::Outbox};
    use oteryn_client_runtime::{
        cyclopedia_map::{self as map, geometry as wire},
        raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
    };
    fn receive(
        outbox: &Outbox,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
        let Some(command) = outbox.fixture_feature_command(rx.try_recv()?) else {
            return Err("feature command".into());
        };
        assert_eq!(command.capability, 57);
        Ok(command)
    }
    fn reply(outbox: &Outbox, command: &FeatureCommand, payload: Vec<u8>) {
        outbox.bevy_cyclopedia_map_reply(
            command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
    }
    fn click(app: &mut App, kind: Kind) -> Result<(), Box<dyn std::error::Error>> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(e, a)| (a.kind == kind).then_some(e))
            .ok_or("missing control")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    }
    let (link, mut rx, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_cyclopedia_map_selected();
    link.cyclopedia_atlas_open();
    let mut app = fixture(link)?;
    let regions = receive(&outbox, &mut rx)?;
    assert_eq!(
        wire::decode_request(&regions.payload)
            .map_err(|e| format!("{e:?}"))?
            .area,
        0
    );
    reply(
        &outbox,
        &regions,
        wire::encode_reply(&wire::Reply::Areas(wire::AreaPage {
            parent: 0,
            after: 0,
            next: None,
            areas: vec![wire::Area {
                id: 1,
                parent: 0,
                name: "Harbour".into(),
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    click(&mut app, Kind::Atlas(3))?;
    let subareas = receive(&outbox, &mut rx)?;
    assert_eq!(
        wire::decode_request(&subareas.payload)
            .map_err(|e| format!("{e:?}"))?
            .area,
        1
    );
    reply(
        &outbox,
        &subareas,
        wire::encode_reply(&wire::Reply::Areas(wire::AreaPage {
            parent: 1,
            after: 0,
            next: None,
            areas: vec![wire::Area {
                id: 2,
                parent: 1,
                name: "Quays".into(),
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    assert!(has_text(&mut app, "Quays"));
    click(&mut app, Kind::Atlas(5))?;
    let geometry = receive(&outbox, &mut rx)?;
    let request = wire::decode_request(&geometry.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.area, request.floor), (2, 7));
    let geometry_data = |floor| -> Result<Vec<u8>, String> {
        wire::encode_reply(&wire::Reply::Geometry(wire::GeometryPage {
            area: 2,
            floor,
            page: 0,
            next: None,
            total: 1,
            bounds: [100, 100, 102, 100],
            runs: vec![wire::Run {
                y: 100,
                begin: 100,
                end: 103,
                subarea: 2,
            }],
        }))
        .map_err(|e| format!("{e:?}"))
    };
    reply(&outbox, &geometry, geometry_data(7)?);
    app.update();
    click(&mut app, Kind::Surface)?;
    assert!(has_text(&mut app, "Surface view"));
    click(&mut app, Kind::Atlas(7))?;
    let down = receive(&outbox, &mut rx)?;
    reply(&outbox, &down, geometry_data(8)?);
    app.update();
    assert!(has_text(&mut app, "Map view"));
    click(&mut app, Kind::Atlas(6))?;
    let up = receive(&outbox, &mut rx)?;
    reply(&outbox, &up, geometry_data(7)?);
    app.update();
    assert!(has_text(&mut app, "Surface view"));
    click(&mut app, Kind::Opacity)?;
    assert!(has_text(&mut app, "Background floors: 100%"));
    click(&mut app, Kind::Atlas(6))?;
    let upstairs = receive(&outbox, &mut rx)?;
    reply(&outbox, &upstairs, geometry_data(6)?);
    app.update();
    click(&mut app, Kind::Opacity)?;
    assert!(has_text(&mut app, "Background floors: 75%"));
    click(&mut app, Kind::Surface)?;
    assert!(has_text(&mut app, "Map view"));
    click(&mut app, Kind::Atlas(7))?;
    let downstairs = receive(&outbox, &mut rx)?;
    reply(&outbox, &downstairs, geometry_data(7)?);
    app.update();
    click(&mut app, Kind::Explore(Intent::Start))?;
    let start = receive(&outbox, &mut rx)?;
    assert_eq!(
        (start.kind, &start.payload),
        (
            map::request(1, 0).map_err(|e| format!("{e:?}"))?.0,
            &map::request(1, 0).map_err(|e| format!("{e:?}"))?.1
        )
    );
    reply(
        &outbox,
        &start,
        map::encode_wire_result(&map::MapResult {
            code: 0,
            revision: 1,
            discovered: false,
            found: 1,
            area_percent: 20,
            pool: 0,
            epoch: 1,
            improved: false,
            visible: vec![(101, 100, 7)],
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    let speed = outbox.fixture_next_feature().ok_or("speed continuation")?;
    reply(&outbox, &speed, 0u16.to_le_bytes().to_vec());
    app.update();
    assert!(has_text(&mut app, "◆"));
    assert!(has_text(&mut app, "Found 1/7"));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .edit_minimap_marker((100, 100, 7), "Harbour flag".into(), 1)?;
    }
    app.update();
    assert!(has_text(&mut app, "Harbour flag"));
    click(&mut app, Kind::Flag(1))?;
    assert!(!has_text(&mut app, "Harbour flag"));
    click(&mut app, Kind::ShowFlags)?;
    assert!(has_text(&mut app, "Harbour flag"));
    click(&mut app, Kind::Explore(Intent::Find))?;
    let find = receive(&outbox, &mut rx)?;
    assert_eq!(
        find.payload,
        map::request(3, 0).map_err(|e| format!("{e:?}"))?.1
    );
    click(&mut app, Kind::Close)?;
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_map_panel()
            .geometry
            .open
    );
    Ok(())
}

#[test]
fn cyclopedia_map_bevy_resets_pois_donates_and_pages_the_region_atlas()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{
        cyclopedia_map::{self as map, region_atlas},
        raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
    };
    let (link, mut rx, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_cyclopedia_map_selected();
    link.cyclopedia_atlas_open();
    let mut app = fixture(link)?;
    let receive = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>|
     -> Result<FeatureCommand, Box<dyn std::error::Error>> {
        let Some(command) = outbox.fixture_feature_command(rx.try_recv()?) else {
            return Err("feature command".into());
        };
        assert_eq!(command.capability, 57);
        Ok(command)
    };
    let reply = |command: &FeatureCommand, payload: Vec<u8>| {
        outbox.bevy_cyclopedia_map_reply(
            command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
    };
    let click = |app: &mut App, kind: Kind| -> Result<(), Box<dyn std::error::Error>> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(e, a)| (a.kind == kind).then_some(e))
            .ok_or("missing control")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    let regions = receive(&mut rx)?;
    reply(
        &regions,
        map::geometry::encode_reply(&map::geometry::Reply::Areas(map::geometry::AreaPage {
            parent: 0,
            after: 0,
            next: None,
            areas: vec![map::geometry::Area {
                id: 1,
                parent: 0,
                name: "Harbour".into(),
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    let result = map::encode_result(&map::MapResult {
        code: 0,
        revision: 2,
        discovered: false,
        found: 0,
        area_percent: 20,
        pool: 0,
        epoch: 2,
        improved: false,
        visible: vec![],
    })
    .map_err(|e| format!("{e:?}"))?;
    click(&mut app, Kind::Explore(Intent::Shuffle))?;
    let shuffle = receive(&mut rx)?;
    assert_eq!(
        (shuffle.kind, &shuffle.payload),
        (73, &map::request(2, 0).map_err(|e| format!("{e:?}"))?.1)
    );
    reply(&shuffle, result.clone());
    let speed = outbox.fixture_next_feature().ok_or("speed continuation")?;
    assert_eq!(speed.kind, 6178);
    reply(&speed, 0u16.to_le_bytes().to_vec());
    app.update();
    assert!(has_text(&mut app, "Found 0/7"));
    for mut gold in app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Donation>>()
        .iter_mut(app.world_mut())
    {
        *gold = EditableText::new("500");
    }
    click(&mut app, Kind::Explore(Intent::Donate))?;
    let donate = receive(&mut rx)?;
    assert_eq!(
        (donate.kind, &donate.payload),
        (73, &map::request(4, 500).map_err(|e| format!("{e:?}"))?.1)
    );
    reply(&donate, result);
    app.update();
    click(&mut app, Kind::Explore(Intent::RegionAtlas))?;
    let atlas = receive(&mut rx)?;
    assert_eq!(
        (atlas.kind, &atlas.payload),
        (73, &map::request(5, 0).map_err(|e| format!("{e:?}"))?.1)
    );
    reply(
        &atlas,
        region_atlas::encode(&region_atlas::Page {
            next: None,
            areas: vec![
                region_atlas::Area {
                    id: 1,
                    parent: 0,
                    name: "Harbour".into(),
                },
                region_atlas::Area {
                    id: 2,
                    parent: 1,
                    name: "Quays".into(),
                },
            ],
            runs: vec![region_atlas::Run {
                area: 2,
                x: 100,
                end: 103,
                y: 100,
                floor: 7,
            }],
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    assert!(has_text(&mut app, "Harbour > Quays [#2]"));
    assert!(has_text(&mut app, "(complete)"));
    Ok(())
}

/// The window blocks everything under it, so both ways out must work at any moment.
#[test]
fn cyclopedia_map_closes_with_escape_and_with_close_while_a_page_loads()
-> Result<(), Box<dyn std::error::Error>> {
    use bevy::input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    };
    let atlas_open = |app: &App| -> Result<bool, Box<dyn std::error::Error>> {
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        Ok(play.link.cyclopedia_map_panel().geometry.open)
    };
    let (mut app, _receiver, _outbox) = ready()?;
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Escape,
        logical_key: Key::Escape,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    assert!(!atlas_open(&app)?);
    assert!(!has_window_title(&mut app));

    let (mut app, _receiver, _outbox) = ready()?;
    // The shown page is already behind the session when the player clicks.
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_map_edit(0, "5".into());
    press(&mut app, Kind::Close)?;
    assert!(!atlas_open(&app)?);
    assert!(!has_window_title(&mut app));
    Ok(())
}

type Ready = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    crate::play::Outbox,
);
/// An open, selected Cyclopedia Map window whose region list the server already answered.
fn ready() -> Result<Ready, Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map::geometry as wire;
    let (link, mut rx, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_cyclopedia_map_selected();
    link.cyclopedia_atlas_open();
    let mut app = fixture(link)?;
    let regions = feature(&outbox, &mut rx)?;
    reply(
        &outbox,
        &regions,
        wire::encode_reply(&wire::Reply::Areas(wire::AreaPage {
            parent: 0,
            after: 0,
            next: None,
            areas: vec![wire::Area {
                id: 1,
                parent: 0,
                name: "Harbour".into(),
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    Ok((app, rx, outbox))
}
fn feature(
    outbox: &crate::play::Outbox,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, Box<dyn std::error::Error>> {
    let Some(command) = outbox.fixture_feature_command(rx.try_recv()?) else {
        return Err("feature command".into());
    };
    assert_eq!(command.capability, 57);
    Ok(command)
}
fn reply(
    outbox: &crate::play::Outbox,
    command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    payload: Vec<u8>,
) {
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    outbox.bevy_cyclopedia_map_reply(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        },
    );
}
fn press(app: &mut App, kind: Kind) -> Result<(), Box<dyn std::error::Error>> {
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == kind).then_some(e))
        .ok_or("missing control")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn gold(app: &mut App) -> Result<String, Box<dyn std::error::Error>> {
    Ok(app
        .world_mut()
        .query_filtered::<&EditableText, With<Donation>>()
        .single(app.world())?
        .value()
        .to_string())
}

#[test]
fn cyclopedia_map_renders_the_confirmed_discovery_speed_bonus()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map as map;

    let (mut app, mut rx, outbox) = ready()?;
    fn link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
        Ok(&app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link)
    }
    let progress = map::encode_wire_result(&map::MapResult {
        code: 0,
        revision: 1,
        discovered: true,
        found: 7,
        area_percent: 100,
        pool: 0,
        epoch: 1,
        improved: false,
        visible: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let assert_unconfirmed = |app: &mut App| {
        app.update();
        assert!(!has_text(app, "Current discovery speed bonus:"));
    };

    link(&app)?.cyclopedia_map_edit(0, "100".into());
    link(&app)?.cyclopedia_map_request(Intent::Donate);
    reply(&outbox, &feature(&outbox, &mut rx)?, progress.clone());
    assert_unconfirmed(&mut app);

    press(&mut app, Kind::Explore(Intent::Query))?;
    let query = feature(&outbox, &mut rx)?;
    let (kind, payload) = map::request(0, 0).map_err(|error| format!("{error:?}"))?;
    assert_eq!((query.kind, &query.payload), (kind, &payload));
    reply(&outbox, &query, progress.clone());
    let speed = outbox.fixture_next_feature().ok_or("speed continuation")?;
    assert_eq!(speed.kind, map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY);
    reply(&outbox, &speed, 147u16.to_le_bytes().to_vec());
    app.update();
    assert!(has_text(&mut app, "Current discovery speed bonus: +147"));

    link(&app)?.cyclopedia_atlas_close();
    outbox.push(vec![oteryn_session::SessionEvent::WorldSpatial(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::WorldSpatialObservation {
                content_generation: [1; 32],
                actor_position: oteryn_session::ActorPosition {
                    x: 110,
                    y: 100,
                    floor: 7,
                },
            },
        },
    )]);
    link(&app)?.cyclopedia_atlas_open();
    let atlas = feature(&outbox, &mut rx)?;
    assert_unconfirmed(&mut app);
    reply(&outbox, &atlas, vec![]);
    app.update();

    for (status, payload) in [
        (oteryn_client_runtime::CommandStatus::Rejected, Vec::new()),
        (
            oteryn_client_runtime::CommandStatus::Rejected,
            147u16.to_le_bytes().to_vec(),
        ),
        (oteryn_client_runtime::CommandStatus::Accepted, vec![0]),
    ] {
        press(&mut app, Kind::Explore(Intent::Query))?;
        reply(&outbox, &feature(&outbox, &mut rx)?, progress.clone());
        let speed = outbox.fixture_next_feature().ok_or("speed continuation")?;
        outbox.bevy_cyclopedia_map_reply(
            &speed,
            &oteryn_session::GatedCommandResult {
                command_id: 3,
                server_sequence: 3,
                status,
                payload,
            },
        );
        assert_unconfirmed(&mut app);
        assert!(has_text(&mut app, "Current discovery speed unavailable"));
    }
    Ok(())
}

include!("donation_cases.rs");

#[test]
fn area_view_and_separator_change_the_rendered_map_pixels() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_runtime::cyclopedia_map::geometry as wire;
    fn layer(app: &mut App) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < until {
            app.update();
            let handle = app
                .world_mut()
                .query_filtered::<&ImageNode, With<terrain::Terrain>>()
                .iter(app.world())
                .next()
                .map(|node| node.image.clone());
            if let Some(image) =
                handle.and_then(|h| app.world().resource::<Assets<Image>>().get(&h))
            {
                return image.data.clone().ok_or_else(|| "image bytes".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("atlas terrain raster did not reach the canvas".into())
    }
    let (mut app, mut rx, outbox) = ready()?;
    app.world_mut().resource_mut::<terrain::Cache>().root =
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    press(&mut app, Kind::Atlas(6))?;
    let cmd = feature(&outbox, &mut rx)?;
    reply(
        &outbox,
        &cmd,
        wire::encode_reply(&wire::Reply::Geometry(wire::GeometryPage {
            area: 1,
            floor: 6,
            page: 0,
            next: None,
            total: 1,
            bounds: [32064, 30994, 32113, 31043],
            runs: vec![wire::Run {
                y: 31012,
                begin: 32080,
                end: 32083,
                subarea: 1,
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    let original = layer(&mut app)?;
    assert!(
        has_text(&mut app, "Surface view"),
        "a covered above-ground area opens with satellite imagery"
    );
    press(&mut app, Kind::Surface)?;
    let first = layer(&mut app)?;
    assert!(has_text(&mut app, "Map view"));
    press(&mut app, Kind::Surface)?;
    let second = layer(&mut app)?;
    assert_eq!(original.as_slice(), second.as_slice());
    assert!(
        first != second,
        "map and satellite must use distinct imagery"
    );
    press(&mut app, Kind::Opacity)?;
    let faded = layer(&mut app)?;
    assert!(
        faded != second,
        "background floors must change in the composited image"
    );
    for _ in 0..3 {
        press(&mut app, Kind::Opacity)?;
        layer(&mut app)?;
    }
    let clear = layer(&mut app)?;
    let mut compared = 0;
    for ((full, partial), foreground) in second
        .as_chunks::<4>()
        .0
        .iter()
        .zip(faded.as_chunks::<4>().0.iter())
        .zip(clear.as_chunks::<4>().0.iter())
    {
        if foreground[..3] == [0; 3] && full[0] > 40 {
            compared += 1;
            assert!(
                (i32::from(partial[0]) - i32::from(full[0]) * 191 / 255).abs() <= 2,
                "75% background: {partial:?} from {full:?}"
            );
        }
    }
    assert!(compared > 0);
    Ok(())
}

#[test]
fn atlas_flag_filters_group_additional_local_icons_under_tick() {
    for id in [4, 12, u8::MAX] {
        assert_eq!(flag_filter(AtlasFlagIcon::Local(id)), 0);
    }
}

#[test]
fn cyclopedia_map_flag_renderer_draws_local_pixels_and_unknown_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, _) = play_channel();
    let mut app = fixture(link)?;
    let world = app.world_mut();

    let canvas = world.spawn(Node::default()).id();
    world.resource_scope(|world, skins: Mut<Skins>| {
        let mut commands = world.commands();
        for (icon, label) in [
            (AtlasFlagIcon::Local(12), "Skull"),
            (AtlasFlagIcon::Local(4), "Cross"),
            (AtlasFlagIcon::Local(u8::MAX), "Unknown"),
            (AtlasFlagIcon::Quest, "Quest"),
        ] {
            spawn_flag(&mut commands, canvas, &skins, [0., 0.], icon, label);
        }
    });
    world.flush();

    let mut labels = world.query::<(&Text, &TextColor, &ChildOf)>();
    for (label, rows, expected_color) in [
        ("Skull", [15, 9, 15, 6], Color::srgb_u8(255, 255, 204)),
        ("Cross", [9, 6, 6, 9], Color::srgb_u8(255, 0, 51)),
    ] {
        let (_, color, parent) = labels
            .iter(world)
            .find(|(text, _, _)| text.0 == label)
            .ok_or_else(|| format!("missing rendered {label} label"))?;
        assert_eq!(color.0, expected_color, "{label} label");
        let children = world.get::<Children>(parent.parent()).ok_or("marker row")?;
        let pixels = children
            .iter()
            .find_map(|child| world.get::<Children>(child))
            .ok_or("marker preview")?;
        let mut pixels = pixels
            .iter()
            .map(|entity| {
                let node = world.get::<Node>(entity).ok_or("pixel node")?;
                let color = world.get::<BackgroundColor>(entity).ok_or("pixel color")?;
                assert_eq!(color.0, expected_color, "{label} pixel");
                assert_eq!((node.width, node.height), (px(2.), px(2.)));
                Ok((node.left, node.top))
            })
            .collect::<Result<Vec<_>, &str>>()?;
        for (y, row) in rows.into_iter().enumerate() {
            for x in 0..4 {
                if row & (8 >> x) != 0 {
                    let position = (px(x as f32 * 2.), px(y as f32 * 2.));
                    let index = pixels
                        .iter()
                        .position(|pixel| *pixel == position)
                        .ok_or_else(|| format!("missing {label} pixel at ({x}, {y})"))?;
                    pixels.swap_remove(index);
                }
            }
        }
        assert!(pixels.is_empty(), "extra {label} pixels: {pixels:?}");
    }

    let (_, color, parent) = labels
        .iter(world)
        .find(|(text, _, _)| text.0 == "■ Unknown")
        .ok_or("missing square fallback label")?;
    assert_eq!(color.0, Color::srgb(1., 0., 0.));
    let row = parent.parent();
    assert_eq!(world.get::<ChildOf>(row).map(ChildOf::parent), Some(canvas));
    let children = world.get::<Children>(row).ok_or("fallback row children")?;
    assert_eq!(children.len(), 1);

    assert!(
        labels
            .iter(world)
            .any(|(text, _, parent)| text.0 == "✚ Quest" && parent.parent() == canvas)
    );
    Ok(())
}

#[test]
fn cyclopedia_map_renders_shared_local_marker_shapes_and_palettes()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map::geometry as wire;
    let (mut app, mut rx, outbox) = ready()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let view = &mut owner.play.as_mut().ok_or("play")?.view;
        for (x, label, id) in [
            (32070, "Skull", 12),
            (32085, "Red north", 14),
            (32100, "Red south", 15),
        ] {
            view.edit_minimap_marker((x, 31012, 6), label.into(), id)?;
        }
    }
    press(&mut app, Kind::Atlas(6))?;
    let cmd = feature(&outbox, &mut rx)?;
    reply(
        &outbox,
        &cmd,
        wire::encode_reply(&wire::Reply::Geometry(wire::GeometryPage {
            area: 1,
            floor: 6,
            page: 0,
            next: None,
            total: 1,
            bounds: [32064, 30994, 32113, 31043],
            runs: vec![wire::Run {
                y: 31012,
                begin: 32080,
                end: 32083,
                subarea: 1,
            }],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    super::super::satellite_map::tests::assert_local_marker_shapes(&mut app);
    Ok(())
}

#[test]
fn cyclopedia_map_queries_and_draws_area_and_subarea_raid_warnings()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{
        cyclopedia_map::{COMMAND_TYPE_CYCLOPEDIA_QUERY, geometry as wire},
        raw_feature::{CommandStatus, GatedCommandResult},
    };
    use oteryn_protocol_oteryn::cyclopedia::raid_warnings::{self, Warning};

    let (mut app, mut rx, outbox) = ready()?;
    press(&mut app, Kind::Atlas(5))?;
    let geometry = feature(&outbox, &mut rx)?;
    reply(
        &outbox,
        &geometry,
        wire::encode_reply(&wire::Reply::Geometry(wire::GeometryPage {
            area: 1,
            floor: 7,
            page: 0,
            next: None,
            total: 2,
            bounds: [100, 100, 103, 100],
            runs: vec![
                wire::Run {
                    y: 100,
                    begin: 100,
                    end: 102,
                    subarea: 2,
                },
                wire::Run {
                    y: 100,
                    begin: 102,
                    end: 104,
                    subarea: 3,
                },
            ],
        }))
        .map_err(|e| format!("{e:?}"))?,
    );
    assert!(!has_text(&mut app, "Raid warnings"));
    assert!(rx.try_recv().is_err());
    outbox.cyclopedia_raid_warnings_initialize(true);
    app.update();

    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Raid warnings").then_some(parent.parent()))
        .ok_or("raid warning control absent")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(button)
            .is_some()
    );
    let PlayCommand::Feature(command) = rx.try_recv()? else {
        return Err("expected raid warning request".into());
    };
    assert_eq!(
        command.capability,
        raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1
    );
    assert_eq!(command.kind, COMMAND_TYPE_CYCLOPEDIA_QUERY);
    assert_eq!(command.payload, raid_warnings::QUERY);

    let warnings = [
        Warning {
            area: 1,
            subarea: None,
        },
        Warning {
            area: 1,
            subarea: Some(2),
        },
    ];
    let warning_reply = |warnings: &[Warning]| -> Result<(), String> {
        outbox.cyclopedia_raid_warnings_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: raid_warnings::encode(warnings).map_err(|e| format!("{e:?}"))?,
        });
        Ok(())
    };
    warning_reply(&warnings)?;
    app.update();
    let overlays = |app: &mut App| {
        let mut query = app.world_mut().query::<&Name>();
        ["Area raid warning", "Subarea raid warning"].map(|name| {
            query
                .iter(app.world())
                .filter(|node| node.as_str() == name)
                .count()
        })
    };
    assert_eq!(overlays(&mut app), [1, 1]);

    press(&mut app, Kind::RaidWarnings)?;
    assert!(matches!(rx.try_recv()?, PlayCommand::Feature(refresh) if refresh == command));
    warning_reply(&[])?;
    app.update();
    assert_eq!(overlays(&mut app), [0, 0]);
    assert!(has_text(&mut app, "No active raid warnings"));
    Ok(())
}

#[test]
fn atlas_reflows_long_captions_and_refreshes_when_language_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _receiver, _outbox) = play_channel();
    link.use_shared_frontend();
    link.cyclopedia_atlas_open();
    let mut app = fixture(link)?;
    oteryn_client_ui::localization::with_language(Language::Pl, || {
        app.update();
        assert!(has_text(&mut app, "Cyklopedia · Mapa świata"));
        assert!(has_text(&mut app, "Wczytaj mapę"));
        assert!(has_text(&mut app, "Eksploracja · piętro"));
        assert!(!has_window_title(&mut app));
    });
    let world = app.world_mut();
    let mut buttons = world.query_filtered::<(&Node, &ChildOf), With<Action>>();
    let (button, parent) = buttons.iter(world).next().ok_or("missing atlas actions")?;
    let bar = world
        .get::<Node>(parent.parent())
        .ok_or("missing button container")?;
    assert_eq!(bar.flex_wrap, FlexWrap::Wrap);
    assert_eq!(bar.flex_shrink, 0.);
    assert_eq!(bar.column_gap, px(4.));
    assert_eq!(button.width, px(164.));
    assert_eq!(button.height, Val::Auto);
    assert_eq!(button.min_height, px(24.));
    Ok(())
}
