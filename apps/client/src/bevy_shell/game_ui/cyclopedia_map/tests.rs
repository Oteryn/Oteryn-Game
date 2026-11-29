use super::*;
use crate::{
    bevy_shell::owner::{ActivePlay, HostOwner, Phase},
    play::{PlayView, play_channel},
};
fn fixture(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = fixture_before_startup(link)?;
    app.update();
    Ok(app)
}

fn fixture_before_startup(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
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
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    Ok(app)
}
fn has_text(app: &mut App, text: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|t| t.0.contains(text))
}
fn has_text_line(app: &mut App, expected: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0.lines().any(|line| line == expected))
}

fn has_window_title(app: &mut App) -> bool {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .any(|(text, parent)| {
            text.0 == "Cyclopedia Map" && app.world().get::<GameModal>(parent.parent()).is_some()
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
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
        let PlayCommand::Feature(command) = rx.try_recv()? else {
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
    let regions = receive(&mut rx)?;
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
    let subareas = receive(&mut rx)?;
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
    let geometry = receive(&mut rx)?;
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
    let down = receive(&mut rx)?;
    reply(&outbox, &down, geometry_data(8)?);
    app.update();
    assert!(has_text(&mut app, "Map view"));
    click(&mut app, Kind::Atlas(6))?;
    let up = receive(&mut rx)?;
    reply(&outbox, &up, geometry_data(7)?);
    app.update();
    assert!(has_text(&mut app, "Surface view"));
    click(&mut app, Kind::Opacity)?;
    assert!(has_text(&mut app, "Background floors: 100%"));
    click(&mut app, Kind::Atlas(6))?;
    let upstairs = receive(&mut rx)?;
    reply(&outbox, &upstairs, geometry_data(6)?);
    app.update();
    click(&mut app, Kind::Opacity)?;
    assert!(has_text(&mut app, "Background floors: 75%"));
    click(&mut app, Kind::Surface)?;
    assert!(has_text(&mut app, "Map view"));
    click(&mut app, Kind::Atlas(7))?;
    let downstairs = receive(&mut rx)?;
    reply(&outbox, &downstairs, geometry_data(7)?);
    app.update();
    click(&mut app, Kind::Explore(Intent::Start))?;
    let start = receive(&mut rx)?;
    assert_eq!(
        (start.kind, &start.payload),
        (
            map::request(1, 0).map_err(|e| format!("{e:?}"))?.0,
            &map::request(1, 0).map_err(|e| format!("{e:?}"))?.1
        )
    );
    let speed = receive(&mut rx)?;
    reply(&outbox, &speed, 0u16.to_le_bytes().to_vec());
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
    let find = receive(&mut rx)?;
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
        let PlayCommand::Feature(command) = rx.try_recv()? else {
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
    let speed = receive(&mut rx)?;
    assert_eq!(speed.kind, 6178);
    reply(&speed, 0u16.to_le_bytes().to_vec());
    reply(&shuffle, result.clone());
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
    let regions = feature(&mut rx)?;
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
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, Box<dyn std::error::Error>> {
    let crate::combat_input::PlayCommand::Feature(command) = rx.try_recv()? else {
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
    let cmd = feature(&mut rx)?;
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

/// Replays captured command results at the session boundary, using the same
/// feature routing and mailbox delivery as the live shell.
struct W12CapturePeer {
    atlas_open: oteryn_session::GatedCommandResult,
    map: oteryn_session::GatedCommandResult,
    intent: Intent,
    speed: Option<oteryn_session::GatedCommandResult>,
    notice: Option<oteryn_session::SessionEvent>,
    events: Vec<oteryn_session::SessionEvent>,
}

impl crate::play::Stepper for W12CapturePeer {
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        std::mem::take(&mut self.events)
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == 57
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        assert_eq!(command.capability, 57);
        if command.kind == 72 && !command.payload.is_empty() {
            use oteryn_client_runtime::cyclopedia_map::geometry as wire;
            assert_eq!(
                wire::decode_request(&command.payload)
                    .map_err(|_| oteryn_session::SessionError::SessionUnusable)?,
                wire::Request {
                    area: 0,
                    floor: wire::AREA_LIST,
                    after: 0
                }
            );
            return Ok(self.atlas_open.clone());
        }
        let expected = match self.intent {
            Intent::Find => (73, &[3, 1, 0, 0, 0, 0, 0, 0, 0][..]),
            Intent::Start => (73, &[1, 1, 0, 0, 0, 0, 0, 0, 0][..]),
            _ => (72, &[][..]),
        };
        if command.kind == expected.0 {
            assert_eq!(command.payload, expected.1);
            self.events.extend(self.notice.take());
            return Ok(self.map.clone());
        }
        assert!(command.payload.is_empty());
        match command.kind {
            oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY => {
                // Only the final two observations captured a speed reply.
                if let Some(speed) = self.speed.take() {
                    Ok(speed)
                } else {
                    std::future::pending().await
                }
            }
            _ => Err(oteryn_session::SessionError::SessionUnusable),
        }
    }
}

pub(crate) fn assert_w12_native_render(
    cases: &[(
        Intent,
        &oteryn_session::GatedCommandResult,
        &oteryn_session::GatedCommandResult,
        &str,
        &str,
        Option<(&oteryn_session::GatedCommandResult, &str)>,
    )],
    notice: oteryn_session::AppliedDelta<oteryn_client_runtime::tutorial_notices::TutorialNotice>,
    banner_text: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    for &(intent, atlas_open, reply, progress_text, feedback, speed) in cases {
        let (link, rx, outbox) = play_channel();
        link.use_shared_frontend();
        let shows_banner =
            intent == Intent::Query && progress_text == "Found 7/7 | Area 3%" && speed.is_none();
        let mut app = fixture_before_startup(link)?;
        if shows_banner {
            app.add_message::<bevy::input::keyboard::KeyboardInput>();
            super::super::feature_dialogs::install_notice_input_for_test(&mut app);
        }
        app.update();
        assert!(!has_text(&mut app, feedback));
        assert!(!has_text(&mut app, banner_text));
        let peer = W12CapturePeer {
            atlas_open: atlas_open.clone(),
            map: reply.clone(),
            intent,
            speed: speed.map(|(reply, _)| reply.clone()),
            notice: shows_banner
                .then(|| oteryn_session::SessionEvent::TutorialNotice(notice.clone())),
            events: Vec::new(),
        };
        let task = runtime.spawn(crate::play::run_session(peer, rx, outbox));
        let outcome = runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            while !w12_panel(&app).selected {
                if tokio::time::Instant::now() >= deadline {
                    return Err("W12 production session did not select Cyclopedia");
                }
                tokio::task::yield_now().await;
            }
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .expect("play")
                .link
                .cyclopedia_atlas_open();
            while w12_panel(&app).pending || w12_panel(&app).geometry.areas.is_empty() {
                if tokio::time::Instant::now() >= deadline {
                    return Err("W12 production session did not route the atlas open reply");
                }
                tokio::task::yield_now().await;
            }
            app.update();
            press(&mut app, Kind::Explore(intent))
                .map_err(|_| "W12 native exploration control absent")?;
            let expected_speed =
                speed.map(|(_, caption)| format!("Current discovery speed bonus: {caption}"));
            loop {
                if shows_banner {
                    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                    let play = owner.play.as_mut().ok_or("W12 banner missing play state")?;
                    play.view
                        .tick(&play.link)
                        .map_err(|_| "W12 play view tick failed")?;
                }
                app.update();
                if has_window_title(&mut app)
                    && (progress_text.is_empty()
                        || (has_text(&mut app, progress_text)
                            && has_text(
                                &mut app,
                                if progress_text == "Found 6/7" {
                                    "Discovered: false"
                                } else {
                                    "Discovered: true"
                                },
                            )))
                    && !w12_panel(&app).pending
                    && has_text_line(&mut app, feedback)
                    && (!shows_banner
                        || super::super::feature_dialogs::has_exact_w12_banner(
                            &mut app,
                            banner_text,
                        ))
                    && expected_speed.as_ref().is_none_or(|text| {
                        !w12_panel(&app).speed_pending && has_text_line(&mut app, text)
                    })
                {
                    return Ok(());
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("W12 native reply did not render after production session routing");
                }
                tokio::task::yield_now().await;
            }
        });
        task.abort();
        outcome?;
    }
    Ok(())
}

fn w12_panel(app: &App) -> oteryn_client_ui::cyclopedia_map::Panel {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .expect("play")
        .link
        .cyclopedia_map_panel()
}
