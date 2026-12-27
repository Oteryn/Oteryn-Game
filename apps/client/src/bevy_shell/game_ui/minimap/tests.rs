use super::*;
use crate::{
    bevy_shell::owner::{ActivePlay, Phase},
    play::{PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, ui_widgets::Activate};
#[path = "tests/layer_knob.rs"]
mod layer_knob;

type TestResult = Result<(), Box<dyn std::error::Error>>;
fn fixture() -> Result<App, Box<dyn std::error::Error>> {
    fixture_with_link(play_channel().0)
}
fn fixture_with_link(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .init_resource::<ButtonInput<KeyCode>>()
    .insert_non_send(owner)
    .add_systems(
        Startup,
        (crate::bevy_shell::ui::setup, super::super::setup).chain(),
    );
    app.add_systems(Update, super::super::project);
    install(&mut app);
    crate::bevy_shell::text_messages::install(&mut app);
    app.update();
    Ok(app)
}
fn enable_live_minimap(view: &mut PlayView) -> TestResult {
    use oteryn_session::{
        ActorPosition,
        world_map::{MapViewHeader, WorldMapViewSnapshot},
    };

    let (x, y, floor) = view.satellite_player();
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition { x, y, floor },
            first_visible_floor: floor,
        },
        tiles: vec![],
    })?;
    Ok(())
}

fn activate(app: &mut App, label: &str) -> TestResult {
    let name = match label {
        "N" | "W" | "E" | "S" => format!("Rose {label}"),
        "Centre" => "Rose centre".to_owned(),
        "Zoom out" => "minimap-zoom-out".to_owned(),
        "Zoom in" => "minimap-zoom-in".to_owned(),
        "Floor up" => "minimap-floor-up".to_owned(),
        "Floor down" => "minimap-floor-down".to_owned(),
        // Dialog buttons keep their caption text.
        other => {
            let text = app
                .world_mut()
                .query::<(Entity, &Text)>()
                .iter(app.world())
                .find_map(|(e, t)| (t.0 == other).then_some(e))
                .ok_or("missing minimap control")?;
            let button = app
                .world()
                .get::<ChildOf>(text)
                .ok_or("button parent")?
                .parent();
            app.world_mut().trigger(Activate { entity: button });
            app.update();
            return Ok(());
        }
    };
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(e, n)| (n.as_str() == name).then_some(e))
        .ok_or("missing minimap control")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    Ok(())
}
#[test]
fn the_minimap_is_a_tibia_viewport_with_a_rose_and_icon_buttons() -> TestResult {
    let mut app = fixture()?;
    let size = |app: &mut App, wanted: &str| {
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .find(|(name, _)| name.as_str() == wanted)
            .map(|(_, node)| (node.width, node.height))
    };
    assert_eq!(
        size(&mut app, "Minimap viewport"),
        Some((px(115.), px(111.)))
    );
    assert_eq!(size(&mut app, "minimap-rose"), Some((px(43.), px(43.))));
    for key in [
        "minimap-floor-up",
        "minimap-floor-down",
        "minimap-zoom-in",
        "minimap-zoom-out",
        "minimap-centre",
        "minimap-full-map",
    ] {
        assert_eq!(size(&mut app, key), Some((px(20.), px(20.))), "{key}");
    }
    let centre = app
        .world_mut()
        .query::<(&Name, &ChildOf)>()
        .iter(app.world())
        .find(|(name, _)| name.as_str() == "Rose centre")
        .ok_or("centre")?
        .1
        .parent();
    let rose = app.world().get::<ChildOf>(centre).ok_or("rose")?.parent();
    let cells = app.world().get::<Children>(centre).ok_or("grid")?;
    let flow: Vec<_> = cells
        .iter()
        .filter(|id| {
            app.world().get::<Node>(*id).is_some_and(|n| {
                n.position_type == PositionType::Absolute && n.display != Display::None
            })
        })
        .collect();
    assert_eq!(flow.len(), 9);
    assert_eq!(
        app.world()
            .get::<Name>(flow[0])
            .ok_or("centre cell")?
            .as_str(),
        "Rose centre"
    );
    let centre_button = flow[0];
    for (index, expected) in [
        (0, (6., 6., 31., 31.)),
        (1, (14., 0., 15., 8.)),
        (3, (35., 14., 8., 15.)),
    ] {
        let n = app.world().get::<Node>(flow[index]).ok_or("rose button")?;
        assert_eq!(
            (n.left, n.top, n.width, n.height),
            (
                px(expected.0),
                px(expected.1),
                px(expected.2),
                px(expected.3)
            )
        );
    }
    use super::super::pointer_layout;
    app.add_systems(Update, crate::bevy_shell::ui::toolbar::project_toolbar);
    pointer_layout::install(&mut app, UVec2::new(1280, 720));
    app.update();
    app.update();
    let point = pointer_layout::center(&app, rose)?;
    pointer_layout::hit(&mut app, point, centre_button)?;
    let mut names = app.world_mut().query::<(Entity, &Name)>();
    let mut named = |name: &str| {
        names
            .iter(app.world())
            .find_map(|(id, n)| (n.as_str() == name).then_some(id))
            .ok_or("missing control")
    };
    let full = named("minimap-full-map")?;
    let map = named("Minimap")?;
    let bottom = pointer_layout::center(&app, map)?.y
        + app
            .world()
            .get::<ComputedNode>(map)
            .ok_or("map layout")?
            .size()
            .y
            / 2.;
    let point = pointer_layout::center(&app, full)?;
    assert!(point.y + 10. <= bottom);
    let pointers: Vec<_> = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::picking::pointer::PointerId>>()
        .iter(app.world())
        .collect();
    for entity in pointers {
        app.world_mut().despawn(entity);
    }
    pointer_layout::hit(&mut app, point, full)?;
    // No compass text buttons and no camera prose.
    let texts: Vec<String> = app
        .world_mut()
        .query_filtered::<&Text, Without<art::ArtFallback>>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    for prose in ["N", "W", "E", "S", "Centre", "Zoom in"] {
        assert!(!texts.iter().any(|text| text == prose), "{prose}");
    }
    assert!(!texts.iter().any(|text| text.starts_with("Floor")));
    Ok(())
}
#[test]
fn zoom_and_map_fill_the_left_column_and_floor_controls_the_right() -> TestResult {
    let mut app = fixture()?;
    let mut names = app.world_mut().query::<(Entity, &Name)>();
    let zoom_out = names
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "minimap-zoom-out").then_some(entity))
        .ok_or("zoom out")?;
    let grid = app.world().get::<ChildOf>(zoom_out).ok_or("grid")?.parent();
    let order: Vec<String> = app
        .world()
        .get::<Children>(grid)
        .ok_or("buttons")?
        .iter()
        .filter_map(|button| app.world().get::<Name>(button))
        .map(|name| name.as_str().to_owned())
        .collect();
    assert_eq!(
        order,
        [
            "minimap-zoom-out",
            "minimap-floor-up",
            "minimap-zoom-in",
            "minimap-floor-down",
            "minimap-full-map",
            "minimap-centre",
        ]
    );
    Ok(())
}
#[test]
fn sidebar_exposes_all_navigation_controls() -> TestResult {
    let mut app = fixture()?;
    for label in [
        "N",
        "W",
        "Centre",
        "E",
        "S",
        "Zoom out",
        "Zoom in",
        "Floor up",
        "Floor down",
    ] {
        activate(&mut app, label)?;
    }
    Ok(())
}

type CameraState = (i32, i32, i16, i32, bool);
fn camera(app: &App) -> Result<CameraState, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .view
        .minimap_camera())
}
#[test]
fn sidebar_navigation_changes_shared_camera_and_centre_restores_following() -> TestResult {
    let mut app = fixture()?;
    assert_eq!(camera(&app)?, (100, 200, 7, 1, true));
    activate(&mut app, "W")?;
    activate(&mut app, "N")?;
    assert_eq!(camera(&app)?, (95, 195, 7, 1, false));
    activate(&mut app, "Zoom out")?;
    activate(&mut app, "E")?;
    activate(&mut app, "S")?;
    activate(&mut app, "Floor up")?;
    assert_eq!(camera(&app)?, (105, 205, 6, 2, false));
    activate(&mut app, "Centre")?;
    assert_eq!(camera(&app)?, (100, 200, 7, 2, true));
    activate(&mut app, "Zoom in")?;
    activate(&mut app, "Zoom in")?;
    assert_eq!(camera(&app)?.3, 1);
    for _ in 0..20 {
        activate(&mut app, "Zoom out")?;
        activate(&mut app, "Floor up")?;
    }
    assert_eq!(camera(&app)?.2, 0);
    assert_eq!(camera(&app)?.3, 8);
    for _ in 0..20 {
        activate(&mut app, "Floor down")?;
    }
    assert_eq!(camera(&app)?.2, 15);
    Ok(())
}
fn key(app: &mut App, key: KeyCode) {
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(KeyCode::AltLeft);
        keys.press(key);
    }
    app.update();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
}
#[test]
fn alt_navigation_shortcuts_respect_modal_and_hidden_sidebar() -> TestResult {
    let mut app = fixture()?;
    key(&mut app, KeyCode::ArrowLeft);
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::PageDown);
    assert_eq!(camera(&app)?, (95, 200, 8, 2, false));
    let modal = app
        .world_mut()
        .spawn((Node::default(), super::super::GameModal))
        .id();
    key(&mut app, KeyCode::ArrowRight);
    activate(&mut app, "Centre")?;
    assert_eq!(camera(&app)?, (95, 200, 8, 2, false));
    app.world_mut().despawn(modal);
    let region = app.world().resource::<GameRegions>().minimap;
    app.world_mut()
        .get_mut::<Node>(region)
        .ok_or("region")?
        .display = Display::None;
    key(&mut app, KeyCode::PageUp);
    activate(&mut app, "Centre")?;
    assert_eq!(camera(&app)?, (95, 200, 8, 2, false));
    app.world_mut()
        .get_mut::<Node>(region)
        .ok_or("region")?
        .display = Display::Flex;
    activate(&mut app, "Centre")?;
    key(&mut app, KeyCode::End);
    key(&mut app, KeyCode::PageUp);
    assert_eq!(camera(&app)?, (100, 200, 6, 1, false));
    Ok(())
}
mod foreground_click {
    use super::*;
    use bevy::{
        input_focus::{FocusCause, InputFocus},
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerButton, PointerId},
        },
    };
    #[test]
    fn minimap_click_respects_foreground_modal() -> Result<(), Box<dyn std::error::Error>> {
        let mut host = HostOwner::new(None)?;
        use oteryn_session::{
            ActorPosition,
            world_map::{MapTile, MapViewHeader, WorldMapViewSnapshot},
        };
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.bevy_target_walk_selected();
        let position = ActorPosition {
            x: 100,
            y: 100,
            floor: -7,
        };
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), -7, &[])?;
        view.set_live_map(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [0; 32],
                bundle_digest: [0; 32],
                reset_epoch: 1,
                origin: position,
                first_visible_floor: -7,
            },
            tiles: vec![MapTile {
                position,
                items: vec![],
                more: false,
                ground_speed: 0,
            }],
        })?;
        host.phase = Phase::Playing;
        host.play = Some(ActivePlay { view, link });
        let generation = host.generation();
        let mut app = App::new();
        app.insert_non_send(host).init_resource::<InputFocus>();
        let image = app
            .world_mut()
            .spawn((
                MiniImage(generation),
                mouse::DragState::default(),
                RelativeCursorPosition {
                    normalized: Some(Vec2::new(0.25, -0.25)),
                    ..default()
                },
                Node::default(),
            ))
            .observe(click)
            .id();
        let focused = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(focused, FocusCause::Navigated);
        let modal = app
            .world_mut()
            .spawn((
                super::super::super::GameModal,
                Node::default(),
                GlobalZIndex(999),
            ))
            .id();
        let click = || PointerClick {
            entity: image,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 100,
                        height: 100,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        };
        app.world_mut().trigger(click());
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(focused));
        app.world_mut().despawn(modal);
        app.world_mut().trigger(click());
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            commands.try_recv()?,
            crate::combat_input::PlayCommand::TargetWalk(ActorPosition {
                x: 108,
                y: 94,
                floor: -7
            })
        );
        Ok(())
    }
}

fn open_marker_editor(app: &mut App) -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let image = app
        .world_mut()
        .query_filtered::<Entity, With<MiniImage>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(image)
        .insert(RelativeCursorPosition {
            normalized: Some(Vec2::ZERO),
            ..default()
        });
    app.world_mut().trigger(PointerClick {
        entity: image,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 124,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    Ok(())
}

include!("marker_editor_tests.rs");

#[test]
fn read_only_minimap_cannot_edit_or_remove_remembered_marks() -> TestResult {
    for action in ["Save mark", "Remove mark"] {
        let root = tempfile::tempdir()?;
        let mut app = fixture()?;
        let make_read_only = root.path().join("cache");
        let mut writer = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
        writer.bind_test_minimap(make_read_only.clone());
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("play")?;
            let (x, y, floor) = play.view.satellite_player();
            play.view
                .set_live_map(&oteryn_session::world_map::WorldMapViewSnapshot {
                    header: oteryn_session::world_map::MapViewHeader {
                        content_generation: [1; 32],
                        bundle_digest: [2; 32],
                        reset_epoch: 1,
                        origin: oteryn_session::ActorPosition { x, y, floor },
                        first_visible_floor: floor,
                    },
                    tiles: vec![],
                })?;
            play.view.bind_test_minimap(make_read_only);
            assert!(play.view.require_minimap_preferences_writer().is_err());
            let mut preferences = play.view.preferences().clone();
            preferences.minimap.add_mark(crate::play::MinimapMark {
                x,
                y,
                floor,
                label: "Imported camp".into(),
            })?;
            play.view.set_preferences(preferences.clone())?;
            owner.settings.apply(preferences);
        }
        open_marker_editor(&mut app)?;
        *app.world_mut()
            .query::<&mut bevy::text::EditableText>()
            .single_mut(app.world_mut())? = bevy::text::EditableText::new("Renamed camp");
        activate(&mut app, action)?;
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner
                .settings
                .preferences
                .minimap
                .marks
                .iter()
                .map(|mark| mark.label.as_str())
                .collect::<Vec<_>>(),
            ["Imported camp"],
            "{action}"
        );
    }
    Ok(())
}

#[test]
fn minimap_clock_follows_world_clock_pushes() -> TestResult {
    let mut app = fixture()?;
    for (minute, expected) in [(1439, "23:59"), (0, "00:00")] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .apply_pushed(&crate::play::Pushed {
                world_clock: Some(oteryn_session::world_clock::WorldClock {
                    tibian_minute: minute,
                    light_level: 128,
                    light_color: 180,
                }),
                ..Default::default()
            })?;
        app.update();
        assert!(
            app.world_mut()
                .query::<(&Name, &Text)>()
                .iter(app.world())
                .any(|(name, text)| name.as_str() == "Minimap clock" && text.0 == expected)
        );
    }
    Ok(())
}

#[test]
fn nearest_quest_mark_caption_is_inside_minimap_clip() -> TestResult {
    use crate::bevy_shell::scene::{self, SceneCache, WorldQuad};
    use bevy::{camera::visibility::RenderLayers, window::PrimaryWindow};
    use oteryn_session::personal_map_marks::{PersonalMapMark, PersonalMapMarks};

    let mut app = fixture()?;
    app.init_resource::<SceneCache>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .init_resource::<super::super::viewport::WorldViewport>()
        .add_systems(Update, scene::project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));

    let (link, _, outbox) = play_channel();
    let marks = PersonalMapMarks(vec![
        PersonalMapMark {
            key: "far".into(),
            x: 110,
            y: 200,
            floor: 7,
            text: "Farther mark needs an extra line".into(),
        },
        PersonalMapMark {
            key: "near".into(),
            x: 101,
            y: 200,
            floor: 7,
            text: "Treasure".into(),
        },
    ]);
    outbox.personal_map_marks_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: marks.encode().ok_or("mark encoding")?,
    })?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        enable_live_minimap(&mut play.view)?;
        play.link = link;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
    }

    let expected = {
        let owner = app.world().non_send::<HostOwner>();
        let scene = owner.play.as_ref().ok_or("play")?.view.scene();
        let tiles = scene.tiles().instances().len();
        let sprites = scene.sprites().instances();
        let range = scene.minimap_quad_range();
        let caption = range
            .filter(|&i| sprites[i].position[1] >= 102.)
            .collect::<Vec<_>>();
        assert!(
            caption
                .iter()
                .any(|&i| (104. ..112.).contains(&sprites[i].position[1]))
        );
        assert!(
            caption
                .iter()
                .any(|&i| (114. ..122.).contains(&sprites[i].position[1]))
        );
        assert!(caption.iter().all(|&i| sprites[i].position[1] < 122.));
        caption
            .into_iter()
            .map(|i| (tiles + i) as f32 * 0.001)
            .collect::<Vec<_>>()
    };
    app.update();
    let projected = app
        .world_mut()
        .query_filtered::<(&RenderLayers, &Transform), With<WorldQuad>>()
        .iter(app.world())
        .filter_map(|(layers, transform)| {
            layers
                .intersects(&RenderLayers::layer(2))
                .then_some(transform.translation.z)
        })
        .collect::<Vec<_>>();
    assert!(
        expected.iter().all(|z| projected.contains(z)),
        "minimap clip dropped the caption or coordinates"
    );

    let caption_entity = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "Quest mark caption").then_some(entity))
        .ok_or("quest mark caption")?;
    let caption = app
        .world()
        .get::<ImageNode>(caption_entity)
        .ok_or("caption image")?;
    let layout = |app: &App| {
        app.world()
            .get::<Node>(caption_entity)
            .map(|node| (node.display, node.height))
    };
    assert_eq!(layout(&app), Some((Display::Flex, px(24.))));
    let region = caption.rect.ok_or("caption image region")?;
    assert_eq!(region, Rect::new(0., 102., 124., 126.));
    let target = app
        .world()
        .resource::<Assets<Image>>()
        .get(&caption.image)
        .ok_or("minimap render target")?;
    assert!(
        region
            .max
            .cmple(Vec2::new(target.width() as f32, target.height() as f32))
            .all()
    );
    let image = app
        .world_mut()
        .query_filtered::<(&ImageNode, &Node), With<MiniImage>>()
        .single(app.world())?;
    assert_eq!(image.0.rect, Some(Rect::new(0., 0., 124., 100.)));
    assert_eq!(image.1.height, px(100.));

    activate(&mut app, "Floor up")?;
    assert_eq!(layout(&app), Some((Display::None, px(0.))));
    activate(&mut app, "Floor down")?;
    assert_eq!(layout(&app), Some((Display::Flex, px(24.))));
    Ok(())
}

struct AreaPeer {
    pushes: Option<tokio::sync::mpsc::UnboundedReceiver<oteryn_session::SessionEvent>>,
    atlas_gate: Option<(
        std::sync::mpsc::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    ready: Option<std::sync::mpsc::Sender<()>>,
    replies: std::collections::VecDeque<(oteryn_session::CommandStatus, Vec<u8>)>,
}

impl crate::play::Stepper for AreaPeer {
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> std::result::Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let reply = self.feature(command).await?;
        crate::play::fixture_feature_exchange(command, progress, reply)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 57 | 93)
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        use oteryn_client_runtime::cyclopedia_map::geometry as atlas;
        use oteryn_session::{CommandStatus, SessionError};
        let (status, payload) = match (command.capability, command.kind) {
            (93, 109) => {
                assert!(command.payload.is_empty());
                self.replies
                    .pop_front()
                    .ok_or(SessionError::SessionUnusable)?
            }
            (57, 72) => {
                if let Some((started, release)) = self.atlas_gate.take() {
                    started
                        .send(())
                        .map_err(|_| SessionError::SessionUnusable)?;
                    release.await.map_err(|_| SessionError::SessionUnusable)?;
                }
                let request = atlas::decode_request(&command.payload)
                    .map_err(|_| SessionError::SessionUnusable)?;
                assert_eq!(
                    (request.area, request.floor, request.after),
                    (23, atlas::AREA_LIST, 0)
                );
                let reply = atlas::Reply::Areas(atlas::AreaPage {
                    parent: 23,
                    after: 0,
                    next: None,
                    areas: vec![atlas::Area {
                        id: 109,
                        parent: 23,
                        name: "Nibelor".into(),
                    }],
                });
                (
                    CommandStatus::Accepted,
                    atlas::encode_reply(&reply).map_err(|_| SessionError::SessionUnusable)?,
                )
            }
            other => {
                return Err(oteryn_session::SessionError::CapabilityNotSelected {
                    capability: other.0,
                });
            }
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status,
            payload,
        })
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        let mut events = Vec::new();
        if let Some(pushes) = &mut self.pushes {
            while let Ok(event) = pushes.try_recv() {
                events.push(event);
            }
        }
        events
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
}

#[test]
fn current_subarea_minimap_action_sends_query_and_shows_reply() -> TestResult {
    use oteryn_session::CommandStatus::{
        Accepted, DuplicateOutcomeExpired, DuplicateReplay, Rejected,
    };
    use std::time::{Duration, Instant};
    let (link, commands, outbox) = play_channel();
    let mut app = fixture_with_link(link)?;
    // Check invalid-result text at the reducer boundary, where the panel can
    // still render it without keeping a malformed transport alive.
    let (invalid_link, mut invalid_commands, invalid_outbox) = play_channel();
    invalid_outbox.subarea_initialize(true);
    let mut invalid_app = fixture_with_link(invalid_link)?;
    invalid_app.update();
    activate(&mut invalid_app, "Current area")?;
    let invalid_query = invalid_outbox
        .fixture_feature_command(invalid_commands.try_recv()?)
        .ok_or("subarea query")?;
    assert!(invalid_outbox.settle_fixture_feature(
        |command| command == &invalid_query,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: Accepted,
            payload: vec![1],
        },
    ));
    wait_for_area_projection(
        &mut invalid_app,
        "The server returned an invalid subarea reply.",
    )?;

    let scenarios = [
        (Accepted, vec![1, 23, 0, 0, 0, 109, 0, 0, 0], "Nibelor"),
        (Accepted, vec![0; 9], "You are outside the mapped subareas."),
        (
            Rejected,
            vec![],
            "The server refused the area lookup in this session.",
        ),
        (
            Rejected,
            b"busy".to_vec(),
            "The server is busy. Try the area lookup again.",
        ),
        (
            DuplicateReplay,
            vec![],
            "The server replayed an earlier area lookup. Try again for the current area.",
        ),
        (
            DuplicateOutcomeExpired,
            vec![],
            "The earlier area lookup expired. Try again for the current area.",
        ),
    ];
    let (ready, started) = std::sync::mpsc::channel();
    let peer = AreaPeer {
        pushes: None,
        atlas_gate: None,
        ready: Some(ready),
        replies: scenarios
            .iter()
            .map(|(status, payload, _)| (*status, payload.clone()))
            .chain([(Accepted, vec![1])])
            .collect(),
    };
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let task = runtime.spawn(crate::play::run_session(peer, commands, outbox))?;
    started.recv_timeout(Duration::from_secs(5))?;
    app.update();
    for (_, _, expected) in scenarios {
        activate(&mut app, "Current area")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == expected)
            {
                break;
            }
            assert!(Instant::now() < deadline, "missing area text: {expected}");
            std::thread::yield_now();
        }
    }
    activate(&mut app, "Current area")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !task.is_finished() {
        assert!(
            Instant::now() < deadline,
            "a malformed accepted area reply must end the session"
        );
        std::thread::yield_now();
    }
    Ok(())
}

#[test]
fn current_subarea_minimap_hides_the_query_when_the_world_does_not_offer_it() -> TestResult {
    let (link, mut commands, _) = play_channel();
    let mut app = fixture_with_link(link)?;
    assert_eq!(
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .find_map(
                |(name, node)| (name.as_str() == "Minimap current area").then_some(node.display)
            ),
        Some(Display::None),
    );
    activate(&mut app, "Current area")?;
    assert!(matches!(
        commands.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn current_subarea_minimap_discards_atlas_result_and_clears_completed_lookup_on_move() -> TestResult
{
    use oteryn_session::{
        ActorPosition, AppliedDelta, CommandStatus::Accepted, SessionEvent, WorldSpatialObservation,
    };
    use std::time::Duration;

    let (link, commands, outbox) = play_channel();
    let mut app = fixture_with_link(link)?;
    let (ready, started) = std::sync::mpsc::channel();
    let (atlas_started, atlas_entered) = std::sync::mpsc::channel();
    let (release, gate) = tokio::sync::oneshot::channel();
    let (push, pushes) = tokio::sync::mpsc::unbounded_channel();
    let spatial = |sequence, x| {
        SessionEvent::WorldSpatial(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence,
            new_revision: sequence + 1,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position: ActorPosition {
                    x,
                    y: 200,
                    floor: 0,
                },
            },
        })
    };
    push.send(spatial(1, 100))?;
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let task = runtime.spawn(crate::play::run_session(
        AreaPeer {
            ready: Some(ready),
            pushes: Some(pushes),
            atlas_gate: Some((atlas_started, gate)),
            replies: [
                (Accepted, vec![1, 23, 0, 0, 0, 109, 0, 0, 0]),
                (Accepted, vec![0; 9]),
            ]
            .into(),
        },
        commands,
        outbox,
    ))?;
    started.recv_timeout(Duration::from_secs(5))?;
    app.update();
    activate(&mut app, "Current area")?;
    atlas_entered.recv_timeout(Duration::from_secs(5))?;
    push.send(spatial(2, 101))?;
    release.send(()).map_err(|()| "atlas request ended")?;
    wait_for_area_projection(&mut app, "")?;
    activate(&mut app, "Current area")?;
    wait_for_area_projection(&mut app, "You are outside the mapped subareas.")?;
    push.send(spatial(3, 100))?;
    wait_for_area_projection(&mut app, "")?;
    task.abort();
    Ok(())
}

fn wait_for_area_projection(app: &mut App, expected: &str) -> TestResult {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        let world = app.world_mut();
        let mut query = world.query_filtered::<&Text, With<super::subarea::AreaText>>();
        let text = &query.single(world)?.0;
        assert_ne!(text, "Nibelor");
        if text == expected {
            return Ok(());
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected {expected:?}, got {text:?}"
        );
        std::thread::yield_now();
    }
}
