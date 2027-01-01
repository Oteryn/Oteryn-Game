use super::super::open::open_unjustified_points as open;
use super::*;
use crate::play::{PlayView, play_channel};
use oteryn_client_runtime::{party_skull::PvpStatus, raw_feature::GatedCommandResult};
mod batch11_points;
mod window_shape;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
#[test]
fn toolbar_pvp_reply_projects_risk_timer_and_controls() -> Result {
    let mut owner = HostOwner::new(None)?;
    let (link, mut receiver, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_pvp_initialize();
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    open(&owner);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("expected PvP query".into());
    };
    assert_eq!(command.kind, 155);
    assert_eq!(command.payload, [8, 1]);
    let status = PvpStatus {
        points_milli: [1500, 5000, 25000],
        red_limits_milli: [3000, 5000, 10000],
        black_limits_milli: [6000, 10000, 20000],
        skull: 4,
        remaining_ms: 60001,
        situations: vec![oteryn_client_runtime::party_skull::PvpSituation {
            incoming: true,
            situation_id: None,
            attacker_placement: None,
            remaining_ms: 9000,
        }],
    };
    outbox.bevy_pvp_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: status.encode().map_err(|error| format!("{error:?}"))?,
        },
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    let root = app.world().resource::<State>().root;
    let window = root.ok_or("missing PvP panel")?;
    let node = app.world().get::<Node>(window).ok_or("PvP layout")?;
    assert_eq!(node.width, px(192.));
    assert_eq!(node.min_height, px(80.));
    assert_eq!(
        app.world()
            .get::<GlobalZIndex>(window)
            .ok_or("PvP z-index")?
            .0,
        150
    );
    // `unjustifiedpoints.otui` has the small view alone: no button and no technical lines.
    let world = app.world_mut();
    let details = world
        .query_filtered::<&Node, With<Details>>()
        .single(world)?;
    assert_eq!(details.display, Display::None);
    // With a red skull the next one is black, so the bars run to the limits of the black skull.
    assert_eq!(summary_bars(&mut app), [25., 50., 100.].map(percent));
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect();
    for technical in ["Details", "points left", "at observation", "remaining"] {
        assert!(
            !labels.iter().any(|text| text.contains(technical)),
            "{technical}: {labels:?}"
        );
    }
    let tick = |app: &mut App, seconds| {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs(seconds),
        ));
        app.update();
    };
    let drawn = |app: &mut App| {
        app.world_mut()
            .query_filtered::<Entity, With<Details>>()
            .single(app.world())
    };
    let before = drawn(&mut app)?;
    tick(&mut app, 3);
    tick(&mut app, 0);
    assert_eq!(
        drawn(&mut app)?,
        before,
        "the next question leaves what the window shows alone"
    );
    let crate::combat_input::PlayCommand::Feature(refresh_command) = receiver.try_recv()? else {
        return Err("refresh command".into());
    };
    outbox.bevy_pvp_result(
        &refresh_command,
        &GatedCommandResult {
            command_id: 2,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 2,
            payload: vec![0],
        },
    );
    tick(&mut app, 0);
    assert_eq!(app.world().resource::<State>().root, root);
    assert_eq!(summary_bars(&mut app), [percent(0.); 3]);
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Invalid PvP status reply"))
    );
    tick(&mut app, 3);
    let crate::combat_input::PlayCommand::Feature(live) = receiver.try_recv()? else {
        return Err("bounded live PvP query missing".into());
    };
    assert_eq!(live.kind, 155);
    assert!(receiver.try_recv().is_err());
    let mut refreshed = status;
    refreshed.points_milli = [0; 3];
    refreshed.skull = 0;
    refreshed.remaining_ms = 0;
    refreshed.situations.clear();
    outbox.bevy_pvp_result(
        &live,
        &GatedCommandResult {
            command_id: 3,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 3,
            payload: refreshed.encode().map_err(|e| format!("{e:?}"))?,
        },
    );
    tick(&mut app, 0);
    assert_eq!(summary_bars(&mut app), [percent(0.); 3]);
    let close = app
        .world_mut()
        .query_filtered::<Entity, With<Control>>()
        .single(app.world())?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(app.world().resource::<State>().root.is_none());
    assert!(summary_bars(&mut app).is_empty());
    Ok(())
}

#[test]
fn period_thresholds_follow_daily_weekly_monthly_rules() {
    for (period, low, high) in [(0, 1. / 3., 2. / 3.), (1, 0.4, 0.6), (2, 0.4, 0.8)] {
        assert_eq!(period_color(period, low), Color::srgb_u8(60, 178, 71));
        assert_eq!(period_color(period, high), Color::srgb_u8(226, 168, 48));
        assert_eq!(
            period_color(period, high + 0.001),
            Color::srgb_u8(230, 30, 30)
        );
    }
}
/// The filled part of the bars of the day, the week and the month.
fn summary_bars(app: &mut App) -> Vec<Val> {
    let world = app.world_mut();
    let mut bars: Vec<_> = world
        .query::<(&summary::Fill, &Node)>()
        .iter(world)
        .map(|(fill, node)| (fill.0, node.width))
        .collect();
    bars.sort_by_key(|(period, _)| *period);
    bars.into_iter().map(|(_, width)| width).collect()
}

#[test]
fn new_incoming_pvp_situation_requests_a_capture() -> Result {
    incoming_capture(false)
}

#[test]
fn equal_timer_renewal_requests_a_capture_once() -> Result {
    incoming_capture(true)
}

fn incoming_capture(identified: bool) -> Result {
    use crate::play::{SettingsState, screenshot::CaptureAction};
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_pvp_initialize();
    if identified {
        outbox.bevy_pvp_id_selected();
    }
    let mut settings = SettingsState::new(None);
    settings.preferences.screenshots.on_player_attacking = true;
    let start = std::time::Instant::now();
    for index in 0..=3 + usize::from(identified) {
        let incoming = index > 0;
        let last = index == 3 + usize::from(identified);
        let now = start + std::time::Duration::from_secs(3 * index as u64);
        if last {
            settings.preferences.screenshots.automatic_disabled = true;
            settings.prepare_screenshots(now, Some(&link));
            settings.preferences.screenshots.automatic_disabled = false;
        }
        settings.prepare_screenshots(now, Some(&link));
        let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("PvP query".into());
        };
        assert_eq!(command.payload, [8, 1]);
        let status = PvpStatus {
            points_milli: [0; 3],
            red_limits_milli: [3000; 3],
            black_limits_milli: [6000; 3],
            skull: 0,
            remaining_ms: 0,
            situations: vec![
                oteryn_client_runtime::party_skull::PvpSituation {
                    incoming,
                    situation_id: identified.then_some(10 + index.min(2) as u64),
                    attacker_placement: None,
                    remaining_ms: if (index == 2 && !identified) || (index == 3 && identified) {
                        15000
                    } else {
                        9000
                    },
                };
                1 + usize::from(last)
            ],
        };
        outbox.bevy_pvp_result(
            &command,
            &GatedCommandResult {
                command_id: index as u64 + 1,
                status: oteryn_session::CommandStatus::Accepted,
                server_sequence: index as u64 + 1,
                payload: status.encode().map_err(|e| format!("{e:?}"))?,
            },
        );
        assert_eq!(
            matches!(
                settings.prepare_screenshots(now, Some(&link)),
                CaptureAction::Save
            ),
            matches!(index, 1 | 2)
        );
        settings.cancel_screenshot();
    }
    Ok(())
}

#[test]
fn pvp_attacker_name_survives_unrelated_entity_leaving() -> Result {
    use oteryn_client_runtime::party_skull::PvpSituation;
    use oteryn_session::{
        ActorPosition, AppliedDelta, EntityDetail, EntityDisplayName, EntityKind, EntityRef,
        SessionEvent, StepDirection, WorldSpatialEntitiesDelta, WorldSpatialEntity,
    };

    let mut owner = HostOwner::new(None)?;
    let (link, mut receiver, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_pvp_initialize();
    let attacker = WorldSpatialEntity {
        motion: None,
        display_name: Some(EntityDisplayName::new("Aldo").map_err(|e| format!("{e:?}"))?),
        entity: EntityRef {
            identity: [17; 16],
            generation: 1,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let bystander = EntityRef {
        identity: [18; 16],
        generation: 1,
    };
    let actor_position = attacker.position;
    let placement = attacker.entity.identity;
    outbox.bevy_pvp_attacker_selected(vec![
        WorldSpatialEntity {
            entity: bystander,
            display_name: None,
            ..attacker
        },
        attacker,
    ]);
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    open(&owner);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("expected PvP query".into());
    };
    let status = PvpStatus {
        points_milli: [0; 3],
        red_limits_milli: [3000; 3],
        black_limits_milli: [6000; 3],
        skull: 0,
        remaining_ms: 0,
        situations: vec![PvpSituation {
            incoming: true,
            situation_id: Some(1),
            attacker_placement: Some(placement),
            remaining_ms: 9000,
        }],
    };
    outbox.bevy_pvp_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: status.encode().map_err(|e| format!("{e:?}"))?,
        },
    );

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(owner)
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::ZERO,
        ))
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    let names_attacker = |app: &mut App| {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .and_then(|play| play.link.party_skull_panel().unjustified)
            .is_some_and(|status| {
                status
                    .text()
                    .contains("Incoming attack from Aldo: 9s at observation")
            })
    };
    app.update();
    assert!(names_attacker(&mut app));
    outbox.push(vec![SessionEvent::WorldSpatialEntities(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: WorldSpatialEntitiesDelta {
            content_generation: [1; 32],
            actor_position,
            enter: vec![],
            update: vec![],
            leave: vec![bystander],
        },
    })]);
    app.update();
    assert!(
        names_attacker(&mut app),
        "the current PvP observation lost its attacker name"
    );
    assert!(receiver.try_recv().is_err());
    Ok(())
}
