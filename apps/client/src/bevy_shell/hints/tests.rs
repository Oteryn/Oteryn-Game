use super::*;
use crate::{
    bevy_shell::{
        game_ui::{GameRegions, viewport::WorldViewport},
        owner::{ActivePlay, Phase},
    },
    play::{PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, math::DVec2, window::PrimaryWindow};

#[path = "tests/batch19_pointer.rs"]
mod batch19_pointer;
#[path = "tests/batch20_cursor.rs"]
mod batch20_cursor;
#[path = "tests/batch31_lens.rs"]
mod batch31_lens;
#[path = "tests/local_cursors.rs"]
mod local_cursors;
#[path = "tests/outline.rs"]
mod outline_shader;
#[path = "tests/use_with.rs"]
mod use_with;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
fn fixture(delay: u16) -> Result<App, Box<dyn std::error::Error>> {
    let tile = oteryn_renderer::TileCoord::new(100, 100);
    let mut view =
        PlayView::new(tile, 0, &[])?.with_entities(vec![oteryn_session::WorldSpatialEntity {
            motion: None,
            entity: oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 1,
            },
            kind: oteryn_session::EntityKind::Creature,
            display_name: Some(oteryn_session::EntityDisplayName::new("Rat").map_err(|_| "name")?),
            position: oteryn_session::ActorPosition {
                x: 100,
                y: 100,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }])?;
    let [x, y] = view.scene().view().tile_to_screen(tile);
    let (width, height) = view.scene().view().viewport_px();
    let (link, _, _) = play_channel();
    let mut owner = HostOwner::new(None)?;
    let mut preferences = owner.settings.preferences.clone();
    preferences.tooltips_enabled = true;
    preferences.tooltip_delay_ms = delay;
    owner.settings.apply(preferences.clone());
    view.set_preferences(preferences)?;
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
    .init_resource::<UiScale>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    let world = app.world_mut().spawn(Node::default()).id();
    // Only the map anchor is observed by this isolated bridge.
    app.insert_resource(GameRegions {
        vitals: world,
        minimap: world,
        equipment: world,
        containers: world,
        battle: world,
        skills: world,
        vip: world,
        analyzers: world,
        chat: world,
        bars: world,
        world,
    })
    .insert_resource(WorldViewport {
        origin: UVec2::new(80, 40),
        size: UVec2::new(width + 40, height + 20),
    });
    let mut window = Window {
        resolution: (1024, 720).into(),
        focused: true,
        ..default()
    };
    window.set_physical_cursor_position(Some(DVec2::new(
        f64::from(80. + 20. + x + 1.),
        f64::from(40. + 10. + y + 1.),
    )));
    app.world_mut().spawn((window, PrimaryWindow));
    install(&mut app);
    app.update();
    Ok(app)
}

#[test]
fn physical_map_hover_projects_confirmed_name_from_existing_owner() -> TestResult {
    let mut app = fixture(0)?;
    let visible = app
        .world_mut()
        .query::<(&HintRoot, &Node)>()
        .iter(app.world())
        .any(|(_, node)| node.display == Display::Flex);
    assert!(visible, "confirmed map hover must display a tooltip");
    assert!(
        app.world_mut()
            .query::<(&HintText, &Text)>()
            .iter(app.world())
            .any(|(_, text)| text.0 == "Rat")
    );
    Ok(())
}

fn shown(app: &mut App) -> bool {
    app.world_mut()
        .query_filtered::<&Node, With<HintRoot>>()
        .iter(app.world())
        .any(|node| node.display == Display::Flex)
}
fn cursor(app: &mut App) -> Result<SystemCursorIcon, Box<dyn std::error::Error>> {
    use bevy::window::CursorIcon;
    app.world_mut()
        .query_filtered::<&CursorIcon, With<PrimaryWindow>>()
        .iter(app.world())
        .find_map(|icon| icon.as_system().copied())
        .ok_or_else(|| "cursor".into())
}

#[test]
fn accepted_delay_entity_generation_focus_and_disable_reset_hover_without_sleeping() -> TestResult {
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    let mut app = fixture(500)?;
    assert!(!shown(&mut app));
    let start = app
        .world()
        .resource::<Time<Real>>()
        .last_update()
        .ok_or("time")?;
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        start + Duration::from_millis(499),
    ));
    app.update();
    assert!(!shown(&mut app));
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        start + Duration::from_millis(500),
    ));
    app.update();
    assert!(shown(&mut app));
    app.world_mut().resource_mut::<HintState>().generation = Some(u64::MAX);
    app.update();
    assert!(
        !shown(&mut app),
        "the previous host generation cannot retain its elapsed hover"
    );
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        start + Duration::from_millis(1000),
    ));
    app.update();
    assert!(shown(&mut app));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        let entity = oteryn_session::WorldSpatialEntity {
            motion: None,
            entity: oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 2,
            },
            kind: oteryn_session::EntityKind::Creature,
            display_name: Some(oteryn_session::EntityDisplayName::new("Rat").map_err(|_| "name")?),
            position: oteryn_session::ActorPosition {
                x: 100,
                y: 100,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        play.view = play.view.clone().with_entities(vec![entity])?;
    }
    app.update();
    assert!(
        !shown(&mut app),
        "a replaced entity must start a fresh hover delay"
    );
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        start + Duration::from_millis(1500),
    ));
    app.update();
    assert!(shown(&mut app));
    for mut window in app
        .world_mut()
        .query::<&mut Window>()
        .iter_mut(app.world_mut())
    {
        window.focused = false;
    }
    app.update();
    assert!(!shown(&mut app));
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Default);
    for mut window in app
        .world_mut()
        .query::<&mut Window>()
        .iter_mut(app.world_mut())
    {
        window.focused = true;
    }
    app.update();
    assert!(!shown(&mut app));
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let mut preferences = owner.settings.preferences.clone();
        preferences.tooltips_enabled = false;
        owner.settings.apply(preferences);
    }
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        start + Duration::from_millis(2000),
    ));
    app.update();
    assert!(!shown(&mut app));
    Ok(())
}

/// The crosshair of the map marks the tile; the cursor keeps its arrow.
#[test]
fn a_sign_keeps_its_tooltip_while_tooltips_are_off() -> TestResult {
    use bevy::picking::hover::Hovered;
    let mut app = fixture(0)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltips_enabled = false;
    let part = app
        .world_mut()
        .spawn((Node::default(), Hovered(true), Hint("Explained".into())))
        .id();
    app.update();
    assert!(!shown(&mut app), "a plain part follows the preference");
    app.world_mut().entity_mut(part).insert(HintAlways);
    app.update();
    assert_eq!(shown_text(&mut app).as_deref(), Some("Explained"));
    Ok(())
}

fn tile_crosshair(app: &mut App) -> Result<bool, Box<dyn std::error::Error>> {
    let node = app
        .world_mut()
        .query_filtered::<&Node, With<marks::TileCrosshair>>()
        .single(app.world())?;
    Ok(node.display == Display::Flex)
}

#[test]
fn cursor_help_and_crosshair_stay_in_map_and_yield_to_text_and_modals() -> TestResult {
    use bevy::{picking::hover::Hovered, text::EditableText};
    let mut app = fixture(0)?;
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Default);
    assert!(tile_crosshair(&mut app)?, "on by default");
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .lens_toggle();
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Help);
    let original = app
        .world_mut()
        .query::<&Window>()
        .iter(app.world())
        .next()
        .and_then(Window::physical_cursor_position)
        .ok_or("point")?;
    for mut window in app
        .world_mut()
        .query::<&mut Window>()
        .iter_mut(app.world_mut())
    {
        window.set_physical_cursor_position(Some(DVec2::new(900., 600.)));
    }
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Default);
    assert!(!tile_crosshair(&mut app)?);
    assert!(!shown(&mut app));
    for mut window in app
        .world_mut()
        .query::<&mut Window>()
        .iter_mut(app.world_mut())
    {
        window.set_physical_cursor_position(Some(original.as_dvec2()));
    }
    let modal = app
        .world_mut()
        .spawn((
            crate::bevy_shell::game_ui::GameModal,
            Node::default(),
            GlobalZIndex(500),
        ))
        .id();
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Default);
    assert!(!tile_crosshair(&mut app)?);
    assert!(!shown(&mut app));
    let input = app
        .world_mut()
        .spawn((
            EditableText::new(""),
            Node::default(),
            Hovered(true),
            ChildOf(modal),
        ))
        .id();
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Text);
    assert!(!shown(&mut app));
    app.world_mut().entity_mut(input).despawn();
    app.world_mut()
        .get_mut::<Node>(modal)
        .ok_or("modal")?
        .display = Display::None;
    app.update();
    assert_eq!(cursor(&mut app)?, SystemCursorIcon::Help);
    assert!(!tile_crosshair(&mut app)?, "the lens lies over the map");
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .lens_toggle();
    app.update();
    assert!(tile_crosshair(&mut app)?, "the lens is gone");
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .cursor_crosshair = false;
    app.update();
    assert!(!tile_crosshair(&mut app)?, "the player turned it off");
    Ok(())
}

#[test]
fn measured_tooltip_is_clamped_in_physical_window_at_scaled_ui() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;
    let mut app = fixture(0)?;
    app.world_mut().resource_mut::<UiScale>().0 = 2.;
    {
        let mut state = app.world_mut().resource_mut::<HintState>();
        state.pointer = Some(Vec2::new(1023., 719.));
        state.fresh = false;
    }
    for mut computed in app
        .world_mut()
        .query_filtered::<&mut ComputedNode, With<HintRoot>>()
        .iter_mut(app.world_mut())
    {
        computed.size = Vec2::new(240., 84.);
    }
    app.world_mut()
        .run_system_once(projection::present)
        .map_err(|error| format!("present: {error:?}"))?;
    let node = app
        .world_mut()
        .query_filtered::<&Node, With<HintRoot>>()
        .iter(app.world())
        .next()
        .ok_or("hint")?;
    let (Val::Px(left), Val::Px(top)) = (node.left, node.top) else {
        return Err("tooltip position".into());
    };
    assert!(left >= 0. && top >= 0.);
    assert!(left * 2. + 240. <= 1024.);
    assert!(top * 2. + 84. <= 720.);
    // `moveToolTip` of OTClient: beside the pointer on the other side, not under it.
    assert!(left * 2. + 240. < 1023.);
    assert!(top * 2. + 84. < 719.);
    Ok(())
}

#[test]
fn help_lens_captures_selection_and_finishes_retained_owner() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let mut app = fixture(0)?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .lens_toggle()
    );
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Name, &Node)>()
        .iter(app.world())
        .find_map(|(entity, name, node)| {
            (name.as_str() == "Help lens" && node.display != Display::None).then_some(entity)
        })
        .ok_or("help lens capture surface")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 1024,
                    height: 720,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .lens_active()
    );
    Ok(())
}

#[test]
fn help_lens_picks_the_displayed_creature_during_camera_glide() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let mut app = fixture(0)?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .lens_toggle()
    );
    app.update();
    let point = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.use_shared_frontend();
        play.view.arrow(crate::input::StepDir::East);
        assert!(play.view.next_step().is_some());
        play.view.apply(&oteryn_session::StepOutcome {
            step_wait_ms: 0,
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            disposition: oteryn_session::StepDisposition::Moved,
            result_server_sequence: 1,
            world_spatial_delta: Some(oteryn_session::AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: oteryn_session::WorldSpatialObservation {
                    content_generation: [0; 32],
                    actor_position: oteryn_session::ActorPosition {
                        x: 101,
                        y: 100,
                        floor: 0,
                    },
                },
            }),
            world_object_overlay_delta: None,
            gate_message_id: None,
        })?;
        let [x, y] = play
            .view
            .scene()
            .view()
            .tile_to_screen(oteryn_renderer::TileCoord::new(100, 100));
        let [dx, dy] = play
            .view
            .camera_offset(std::time::Instant::now())
            .ok_or("glide")?;
        Vec2::new(x + dx + 16., y + dy + 16.)
    };
    let world = app.world().resource::<GameRegions>().world;
    app.world_mut().entity_mut(world).insert((
        ComputedNode {
            size: Vec2::new(1024., 720.),
            ..default()
        },
        UiGlobalTransform::from_translation(Vec2::new(512., 360.)),
    ));
    let entity = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "Help lens").then_some(entity))
        .ok_or("lens")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 1024,
                    height: 720,
                },
                position: point + Vec2::new(100., 50.),
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .feedback
            .as_deref(),
        oteryn_client_ui::lens_help::help_text("creature")
    );
    Ok(())
}

#[test]
fn game_cursor_uses_the_selected_size_and_animation_frame() -> TestResult {
    let mut app = fixture(0)?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.system_cursor = false;
        owner.settings.preferences.large_cursor = true;
        owner.settings.preferences.animated_cursor = true;
    }
    let icon = |app: &mut App| -> Result<_, Box<dyn std::error::Error>> {
        let (node, image) = app
            .world_mut()
            .query_filtered::<(&Node, &ImageNode), With<cursor::GameCursor>>()
            .single(app.world())?;
        assert_eq!(node.display, Display::Flex);
        assert_eq!(
            app.world()
                .resource::<Assets<Image>>()
                .get(&image.image)
                .ok_or("cursor image")?
                .width(),
            32
        );
        Ok(image.image.clone())
    };
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(250),
    ));
    app.update();
    let first = icon(&mut app)?;
    app.update();
    assert_ne!(icon(&mut app)?, first);
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .lens_toggle();
    app.update();
    assert_ne!(icon(&mut app)?, first);
    app.world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(app.world_mut())?
        .set_physical_cursor_position(Some(DVec2::new(2., 2.)));
    app.update();
    icon(&mut app)?;
    Ok(())
}

#[test]
fn highlight_marks_the_hovered_world_object_with_tooltips_off() -> TestResult {
    let mut app = fixture(0)?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert!(
            owner.settings.preferences.highlight_mouse_target,
            "on by default"
        );
        owner.settings.preferences.tooltips_enabled = false;
    }
    app.update();
    let display = |app: &mut App| -> TestResult {
        let node = app
            .world_mut()
            .query_filtered::<&Node, With<marks::TargetHighlight>>()
            .single(app.world())?;
        assert_eq!(node.display, Display::Flex);
        Ok(())
    };
    display(&mut app)?;
    assert!(!shown(&mut app));
    Ok(())
}

/// Run the real admitted session against one checked, encoded query reply.
pub(in crate::bevy_shell) fn with_hud_reply<F, Fut>(
    capability: u32,
    command_type: u32,
    payload: Vec<u8>,
    exercise: F,
) -> TestResult
where
    F: FnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> Fut + Send + 'static,
    Fut: Future<Output = TestResult>,
{
    use oteryn_session::{
        Admission, CommandStatus, Session, read_frame, test_support::wire, write_frame,
    };
    use std::time::Duration;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let (client, mut server) = tokio::io::duplex(64 * 1024);
                        let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
                        let caps = [capability];
                        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
                            game_session_id: wire::GameSessionId::decode(&id)?,
                            world_id: wire::WorldId::decode(&id)?,
                            channel_id: wire::ChannelId::decode(&id)?,
                            connection_generation: 1,
                            current_server_sequence: 0,
                            next_command_id: 1,
                            schema_revision: 1,
                            selected_capabilities: &caps,
                        })?;
                        let spatial = wire::world_spatial::encode_world_spatial(
                            &wire::world_spatial::WorldSpatialObservation {
                                content_generation: [17; 32],
                                actor_position: oteryn_session::ActorPosition {
                                    x: 100,
                                    y: 100,
                                    floor: 7,
                                },
                            },
                        );
                        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
                            .map_err(|error| format!("overlay: {error:?}"))?;
                        let vitals =
                            wire::actor_spell::encode_actor_vitals(&oteryn_session::ActorVitals {
                                health: 100,
                                max_health: 100,
                                harmony: 3,
                                ..default()
                            })
                            .map_err(|error| format!("vitals: {error:?}"))?;
                        let frames = wire::encode_single_chunk_snapshot(
                            1,
                            1,
                            0,
                            &[
                                wire::DomainSnapshot {
                                    domain_id:
                                        wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                                    revision: 1,
                                    snapshot_type: 1,
                                    payload: &spatial,
                                },
                                wire::DomainSnapshot {
                                    domain_id:
                                        wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                                    revision: 1,
                                    snapshot_type: 1,
                                    payload: &overlay,
                                },
                                wire::DomainSnapshot {
                                    domain_id: wire::actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                                    revision: 1,
                                    snapshot_type: wire::actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                                    payload: &vitals,
                                },
                            ],
                        )?;
                        let peer = tokio::spawn(async move {
                            read_frame(&mut server).await?;
                            write_frame(&mut server, &accepted).await?;
                            for frame in frames {
                                write_frame(&mut server, &frame).await?;
                            }
                            let frame = read_frame(&mut server).await?;
                            let envelope = wire::decode_wire_envelope(&frame)?;
                            let command = envelope.client_command(1)?;
                            assert_eq!(
                                (command.command_type, command.command_id),
                                (command_type, 1)
                            );
                            assert!(command.payload.is_empty());
                            write_frame(
                                &mut server,
                                &wire::encode_command_result(
                                    1,
                                    1,
                                    command.command_id,
                                    CommandStatus::Accepted,
                                    &payload,
                                )?,
                            )
                            .await?;
                            // Keep the session live while the native UI consumes the reply.
                            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(server)
                        });
                        let deadline = Duration::from_secs(10);
                        let session = Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id)?,
                                admission_material: b"grant",
                                client_build_id: "hud-reply-test",
                                supported_capabilities: &caps,
                                deadline,
                            },
                        )
                        .await?;
                        tokio::time::timeout(deadline, exercise(session)).await??;
                        peer.await?.map_err(|error| error.to_string())?;
                        Ok(())
                    })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "HUD session scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn lens_help_selects_monk_row_and_conditions_strip_entries() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    use oteryn_session::condition_status::{
        ActiveCondition, CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY,
        ConditionStatus,
    };

    let status = ConditionStatus {
        conditions: vec![ActiveCondition {
            icon: 1,
            sub_id: 0,
            remaining_ms: -1,
        }],
    };
    with_hud_reply(
        CAPABILITY_CONDITION_STATUS_V1,
        COMMAND_TYPE_CONDITION_STATUS_QUERY,
        status.encode().ok_or("condition reply")?,
        move |session| async move {
            let (link, commands, outbox) = play_channel();
            let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
            let mut owner = HostOwner::new(None)?;
            owner.play = Some(ActivePlay {
                view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
                link,
            });
            owner.phase = Phase::Playing;
            let plugins = DefaultPlugins
                .build()
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::log::LogPlugin>()
                .set(bevy::render::RenderPlugin {
                    render_creation: bevy::render::settings::WgpuSettings {
                        backends: None,
                        ..default()
                    }
                    .into(),
                    ..default()
                });
            let mut app = super::super::build_app(
                super::super::Options {
                    ui_assets: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("installer/ui-assets"),
                    preferences: None,
                    ui_audit: None,
                    login_settings: None,
                    smoke: false,
                    no_gui: false,
                },
                owner,
                plugins,
            );
            app.add_message::<bevy::winit::RawWinitWindowEvent>();
            app.finish();
            app.cleanup();
            loop {
                app.update();
                if active_link(&app)?
                    .condition_status_panel()
                    .snapshot
                    .as_ref()
                    == Some(&status)
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
            app.update();

            let monk = app
                .world_mut()
                .query::<(&super::super::game_ui::art::ArtSlot, &ChildOf)>()
                .iter(app.world())
                .find_map(|(art, parent)| (art.key == "status-harmony").then_some(parent.parent()))
                .ok_or("Monk row")?;
            let conditions = app
                .world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, name)| (name.as_str() == "Status icons").then_some(entity))
                .ok_or("conditions strip")?;
            let lens = app
                .world_mut()
                .query_filtered::<Entity, With<LensRoot>>()
                .single(app.world())?;
            let mut feedback = Vec::new();
            for target in [monk, conditions] {
                assert_eq!(
                    app.world()
                        .get::<Node>(target)
                        .ok_or("target node")?
                        .display,
                    Display::Flex
                );
                assert!(active_link(&app)?.lens_toggle());
                app.update();
                assert_eq!(
                    app.world().get::<Node>(lens).ok_or("lens node")?.display,
                    Display::Flex
                );
                let point = app
                    .world()
                    .get::<UiGlobalTransform>(target)
                    .ok_or("target transform")?
                    .translation;
                let computed = app
                    .world()
                    .get::<ComputedNode>(target)
                    .ok_or("target geometry")?;
                assert!(
                    computed.size.x > 0. && computed.size.y > 0.,
                    "target needs visible geometry"
                );
                let scale = app
                    .world_mut()
                    .query_filtered::<&Window, With<PrimaryWindow>>()
                    .single(app.world())?
                    .scale_factor();
                app.world_mut().trigger(PointerClick {
                    entity: lens,
                    pointer: Pointer::new(
                        PointerId::Mouse,
                        Location {
                            target: bevy::camera::NormalizedRenderTarget::None {
                                width: 1024,
                                height: 720,
                            },
                            position: point / scale,
                        },
                    ),
                    button: PointerButton::Primary,
                    hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
                    duration: std::time::Duration::ZERO,
                    count: 1,
                });
                let link = active_link(&app)?;
                assert!(!link.lens_active());
                feedback.push(link.chat_panel().feedback);
            }
            assert_eq!(
                feedback.iter().map(Option::as_deref).collect::<Vec<_>>(),
                ["monk", "conditions"].map(oteryn_client_ui::lens_help::help_text)
            );
            task.abort();
            Ok(())
        },
    )
}

fn active_link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

#[test]
fn help_lens_hover_shows_the_help_text_of_the_element_and_a_miss_hides_it() -> TestResult {
    let mut app = fixture(0)?;
    let point = app
        .world_mut()
        .query::<&Window>()
        .iter(app.world())
        .next()
        .and_then(Window::physical_cursor_position)
        .ok_or("point")?;
    let world = app.world().resource::<GameRegions>().world;
    app.world_mut().entity_mut(world).insert((
        ComputedNode {
            size: Vec2::new(40., 40.),
            ..default()
        },
        UiGlobalTransform::from_translation(point),
    ));
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .lens_toggle();
    app.update();
    assert!(shown(&mut app));
    let help = oteryn_client_ui::lens_help::help_text("creature").ok_or("help")?;
    assert!(
        app.world_mut()
            .query::<(&HintText, &Text)>()
            .iter(app.world())
            .any(|(_, text)| text.0 == help)
    );
    for mut window in app
        .world_mut()
        .query::<&mut Window>()
        .iter_mut(app.world_mut())
    {
        window.set_physical_cursor_position(Some(DVec2::new(900., 600.)));
    }
    app.update();
    assert!(!shown(&mut app));
    Ok(())
}
