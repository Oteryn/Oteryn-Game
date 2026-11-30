use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_ui::daily_reward::{DailyRewardPanel, daily_reward};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    Ok((app, commands, outbox))
}
fn panel() -> DailyRewardPanel {
    let mut details = daily_reward::details::Details::empty(42);
    details.days[0].free.cosmetic_tokens = 3;
    details.days[0].premium = daily_reward::details::Tier {
        prey_wildcards: 2,
        xp_percent: 25,
        xp_minutes: 45,
        temple_scrolls: 1,
        ..Default::default()
    };
    details.history[0] = Some(daily_reward::details::Receipt {
        epoch: 42,
        reset_day: 0,
        lane_day: 1,
        streak: 9,
        jokers_spent: 1,
        own_character: false,
    });
    DailyRewardPanel {
        selected: true,
        open: true,
        details_attempted: true,
        details: Some(details),
        wall: Some(daily_reward::DailyRewardWall {
            lane_day: 8,
            streak: 9,
            jokers: 2,
            claimed: false,
            claim_enabled: true,
        }),
        ..Default::default()
    }
}
fn texts(app: &mut App) -> String {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("control missing")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}
#[test]
fn reward_wall_grid() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let text = texts(&mut app);
    for day in 1..=7 {
        assert!(text.contains(&format!("Day {day}")));
    }
    assert!(text.contains("Free"));
    assert!(text.contains("Premium"));
    assert!(text.contains("Streak: 9"));
    assert!(text.contains("today"));
    assert_eq!(
        app.world_mut()
            .query::<&DayCell>()
            .iter(app.world())
            .count(),
        7
    );
    Ok(())
}
#[test]
fn reward_wall_kinds() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let text = texts(&mut app);
    assert!(text.contains("3 Cosmetic Tokens"));
    assert!(text.contains("2 Prey Wildcards"));
    assert!(text.contains("45 minutes XP Boost 25%"));
    assert!(text.contains("1 Temple Teleport Scroll"));
    Ok(())
}
#[test]
fn reward_wall_collect_guard() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    for (selected, pending, claimed, enabled) in [
        (false, false, false, true),
        (true, true, false, true),
        (true, false, true, true),
        (true, false, false, false),
    ] {
        let mut panel = panel();
        panel.selected = selected;
        panel.pending = pending;
        if let Some(wall) = &mut panel.wall {
            wall.claimed = claimed;
            wall.claim_enabled = enabled;
        }
        outbox.bevy_reward_wall(panel);
        app.update();
        click(&mut app, Kind::Collect)?;
        assert!(commands.try_recv().is_err());
    }
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Collect)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Claim)
    ));
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn reward_wall_history() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    assert!(!texts(&mut app).contains("1970-01-01"));
    click(&mut app, Kind::History)?;
    let text = texts(&mut app);
    assert!(text.contains("1970-01-01"));
    assert!(text.contains("another account character"));
    click(&mut app, Kind::Wall)?;
    assert!(texts(&mut app).contains("Day 7"));
    Ok(())
}
#[test]
fn reward_wall_shortcut() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut app, mut commands, outbox) = fixture()?;
    let mut panel = panel();
    panel.open = false;
    outbox.bevy_reward_wall(panel);
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(7)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    app.update();
    assert!(texts(&mut app).contains("Daily Reward"));
    click(&mut app, Kind::Close)?;
    assert_eq!(
        app.world_mut()
            .query::<&DayCell>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn reward_wall_stale_and_modal_controls() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let mut changed = panel();
    if let Some(wall) = &mut changed.wall {
        wall.claim_enabled = false;
    }
    outbox.bevy_reward_wall(changed);
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn reward_wall_loads_catalogue_and_refreshes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let mut loading = panel();
    loading.details = None;
    loading.details_attempted = false;
    outbox.bevy_reward_wall(loading);
    app.update();
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.capability == 182 && command.kind == 738 && command.payload.is_empty())
    );
    app.update();
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Refresh)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    let snapshot = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .daily_reward_panel();
    assert!(snapshot.pending);
    assert!(!snapshot.details_attempted);
    assert!(
        snapshot.details.is_none(),
        "Refresh must discard the old catalogue"
    );
    Ok(())
}

#[test]
fn reward_wall_rules_controls_explain_server_owned_rewards() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click_caption(&mut app, "Reward rules")?;
    let text = texts(&mut app);
    assert!(text.contains("Rewards are fixed"));
    assert!(text.contains("Free: 3 Cosmetic Tokens"));
    assert!(text.contains("Premium: 2 Prey Wildcards"));
    click_caption(&mut app, "Jokers")?;
    let text = texts(&mut app);
    assert!(text.contains("Available jokers: 2"));
    assert!(text.contains("automatically"));
    assert!(text.contains("Day 1: 1 joker(s) spent"));
    assert!(text.contains("another account character"));
    click_caption(&mut app, "Access")?;
    let text = texts(&mut app);
    assert!(text.contains("within reach of a reward shrine"));
    assert!(text.contains("Shrine access is ready"));
    assert!(commands.try_recv().is_err());
    click(&mut app, Kind::Refresh)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    Ok(())
}

#[test]
fn reward_wall_help_tracks_snapshot_and_closes_with_wall() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click_caption(&mut app, "Jokers")?;
    assert!(texts(&mut app).contains("Available jokers: 2"));
    let mut changed = panel();
    if let Some(wall) = &mut changed.wall {
        wall.jokers = 0;
    }
    outbox.bevy_reward_wall(changed);
    app.update();
    assert!(texts(&mut app).contains("Available jokers: 0"));
    assert!(!texts(&mut app).contains("Available jokers: 2"));
    click_caption(&mut app, "Jokers")?;
    assert!(texts(&mut app).contains("Day 7"));
    click(&mut app, Kind::History)?;
    assert!(!texts(&mut app).contains("Available jokers:"));
    click_caption(&mut app, "Access")?;
    assert!(texts(&mut app).contains("within reach of a reward shrine"));
    click(&mut app, Kind::Close)?;
    assert!(!texts(&mut app).contains("within reach of a reward shrine"));
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    assert!(!texts(&mut app).contains("within reach of a reward shrine"));
    Ok(())
}

fn click_caption(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or("reward wall caption missing")?;
    assert!(app.world().get::<Control>(entity).is_some());
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn reward_wall_store_buttons_request_filtered_catalogues() -> TestResult {
    for (caption, search) in [
        ("Premium offers", "Premium"),
        ("Instant reward offers", "Instant Reward"),
    ] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.bevy_store_initialize();
        outbox.bevy_reward_wall(panel());
        app.update();
        let entity = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
            .ok_or_else(|| format!("missing {caption} button"))?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.store_panel().open && !link.daily_reward_panel().open);
        assert_eq!(link.store_panel().browser.search, search);
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(_)
        ));
    }
    Ok(())
}

#[test]
fn reward_reset_clock_uses_the_matching_server_save_notice() -> TestResult {
    reward_wall_server_countdown(false)
}

#[test]
fn review_3557_remote_reward_wall_refreshes_from_server_countdown() -> TestResult {
    reward_wall_server_countdown(true)
}

fn reward_wall_server_countdown(remote: bool) -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let mut wall = panel();
    wall.access_selected = remote;
    let mut details = wall.details.take().ok_or("reward details")?;
    // The absolute boundary is useless to a client with a skewed wall clock.
    details.next_reset_at = remote.then_some(1);
    assert!(oteryn_client_ui::daily_reward::request_details(&mut wall).is_some());
    assert!(oteryn_client_ui::daily_reward::apply_details(
        &mut wall,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: details.encode()?,
        },
    ));
    outbox.bevy_reward_wall(wall.clone());
    app.update();
    for (sequence, epoch) in [(1, 41), (2, 42)] {
        outbox.push(vec![oteryn_session::SessionEvent::ServerSaveCountdown(
            oteryn_session::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::ServerSaveCountdown {
                    ending_epoch: epoch,
                    minutes_remaining: 3,
                },
            },
        )]);
        app.update();
        assert_eq!(
            texts(&mut app).contains("Reward resets in about 3 min"),
            epoch == 42
        );
    }
    assert!(
        commands.try_recv().is_err(),
        "no refresh before the countdown expires"
    );
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualInstant(
        std::time::Instant::now() + std::time::Duration::from_secs(181),
    ));
    app.update();
    assert!(!texts(&mut app).contains("Reward resets in"));
    assert!(matches!(commands.try_recv()?, PlayCommand::DailyReward(_)));
    outbox.bevy_reward_wall(wall);
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "one refresh per expired notice"
    );
    Ok(())
}

#[test]
fn review_unavailable_store_gives_feedback_on_the_wall() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Offers("Premium"))?;
    assert!(texts(&mut app).contains("Store unavailable"));
    Ok(())
}

#[test]
fn reward_store_send_refusal_keeps_the_wall_open() -> TestResult {
    let (mut app, commands, outbox) = fixture()?;
    outbox.bevy_store_initialize();
    outbox.bevy_reward_wall(panel());
    app.update();
    drop(commands);
    click(&mut app, Kind::Offers("Premium"))?;
    assert!(texts(&mut app).contains("The session has ended"));
    let owner = app.world().non_send::<HostOwner>();
    assert!(!owner.play.as_ref().ok_or("play")?.link.store_panel().open);
    Ok(())
}

#[path = "tests/access.rs"]
mod access;

#[test]
fn cgap_0032_daily_reward() -> Result<(), Box<dyn std::error::Error>> {
    reward_wall_collect_guard().map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0032-daily-reward", "retired", &[32, 33])
}

fn p09_panel(app: &App) -> Option<DailyRewardPanel> {
    Some(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()?
            .link
            .daily_reward_panel(),
    )
}

fn await_p09_panel(
    app: &mut App,
    stage: &str,
    ready: impl Fn(&DailyRewardPanel) -> bool,
) -> TestResult {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        if p09_panel(app).as_ref().is_some_and(&ready) {
            app.update();
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("production play loop did not deliver {stage}").into());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[derive(serde::Deserialize)]
struct P09Capture {
    character: [u8; 16],
    capabilities: Vec<u32>,
    session: [u8; 16],
    route: Vec<u8>,
    departure: u8,
    #[serde(rename = "return")]
    return_step: u8,
    outside: [i32; 3],
    shrine_position: [i32; 3],
    transcript: Vec<(bool, Vec<u8>)>,
}

fn p09_direction(direction: u8) -> Option<(oteryn_session::StepDirection, crate::input::StepDir)> {
    use crate::input::StepDir;
    use oteryn_session::StepDirection;
    Some(match direction {
        1 => (StepDirection::North, StepDir::North),
        2 => (StepDirection::East, StepDir::East),
        3 => (StepDirection::South, StepDir::South),
        4 => (StepDirection::West, StepDir::West),
        5 => (StepDirection::NorthEast, StepDir::NorthEast),
        6 => (StepDirection::SouthEast, StepDir::SouthEast),
        7 => (StepDirection::SouthWest, StepDir::SouthWest),
        8 => (StepDirection::NorthWest, StepDir::NorthWest),
        _ => return None,
    })
}

fn p09_step(app: &mut App, direction: u8, expected: [i32; 3]) -> TestResult {
    use crate::play::PlayEvent;
    let (_, direction) = p09_direction(direction).ok_or("invalid captured direction")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.request(direction);
    loop {
        match link.poll() {
            Some(PlayEvent::Stepped(step)) => {
                let position = step
                    .world_spatial_delta
                    .ok_or("step lacks landing")?
                    .value
                    .actor_position;
                assert_eq!(step.disposition, oteryn_session::StepDisposition::Moved);
                assert_eq!(
                    [position.x, position.y, i32::from(position.floor)],
                    expected
                );
                return Ok(());
            }
            Some(PlayEvent::Ended(reason)) => {
                return Err(format!("P09 play ended: {reason:?}").into());
            }
            Some(_) => {}
            None if std::time::Instant::now() >= deadline => {
                return Err("P09 native step timed out".into());
            }
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

#[test]
#[ignore = "requires the live P09 TLS transcript"]
fn p09_live_reward_wall_replay() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    let path = std::env::var_os("P09_LIVE_CAPTURE").ok_or("missing P09 TLS transcript")?;
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > 128 * 1024 * 1024 {
        return Err("P09 transcript exceeds 128 MiB".into());
    }
    use sha2::{Digest, Sha256};
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(file, 128 * 1024 * 1024 + 1),
        &mut bytes,
    )?;
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if digest != std::env::var("P09_LIVE_CAPTURE_SHA256")? {
        return Err("P09 TLS transcript changed after capture".into());
    }
    let capture: P09Capture = serde_json::from_slice(&bytes)?;
    if capture
        .transcript
        .first()
        .is_none_or(|(outgoing, _)| *outgoing)
        || !capture.transcript.iter().any(|(outgoing, _)| *outgoing)
    {
        return Err("P09 requires captured admission and command exchanges".into());
    }
    let (mut app, commands, outbox) = fixture()?;
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    let (complete, completed) = std::sync::mpsc::channel();
    let (finish, finished) = tokio::sync::oneshot::channel();
    let peer_caps = capture.capabilities.clone();
    let replay = runtime.spawn(async move {
        let result = oteryn_session::test_support::replay_production_path(
            &mut peer,
            &peer_caps,
            capture.transcript,
        )
        .await;
        let succeeded = result.is_ok();
        let _ = complete.send(result);
        if succeeded {
            let _ = finished.await;
        }
    })?;
    let (started, admitted) = std::sync::mpsc::channel();
    let caps = capture.capabilities.clone();
    let task = runtime.spawn(async move {
        let admission = async {
            let mut session = oteryn_session::Session::admit(
                stream,
                oteryn_session::Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: oteryn_session::CharacterId::decode(&capture.character)?,
                    admission_material: b"p09-offline-replay",
                    client_build_id: "oteryn-dev-client/world-qualification",
                    supported_capabilities: &caps,
                    deadline: std::time::Duration::from_secs(5),
                },
            )
            .await?;
            if session.join_snapshot().game_session_id.as_bytes() != &capture.session {
                return Err("P09 admission does not belong to the recorded session".into());
            }
            for direction in capture.route {
                let (direction, _) =
                    p09_direction(direction).ok_or("invalid recorded route direction")?;
                let step = session.step(direction).await?;
                if step.disposition != oteryn_session::StepDisposition::Moved {
                    return Err(format!("recorded route refused: {step:?}").into());
                }
            }
            for kind in [
                daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY,
                daily_reward::details::COMMAND_TYPE,
                daily_reward::COMMAND_TYPE_DAILY_REWARD_CLAIM,
                daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY,
            ] {
                let reply = session
                    .gated_command(daily_reward::CAPABILITY_DAILY_REWARD_V2, kind, &[])
                    .await?;
                if reply.payload.is_empty() {
                    return Err(format!("empty recorded preflight reply for command {kind}").into());
                }
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(session)
        }
        .await;
        let session = match admission {
            Ok(session) => session,
            Err(error) => {
                let _ = started.send(Err(error.to_string()));
                return;
            }
        };
        if started.send(Ok(())).is_ok() {
            crate::play::run_session(session, commands, outbox).await;
        }
    })?;
    admitted.recv_timeout(std::time::Duration::from_secs(10))??;
    await_p09_panel(&mut app, "daily capability selection", |panel| {
        panel.selected
    })?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .daily_reward_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(7)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
                repeat: false,
            }])
    );
    let expected = daily_reward::DailyRewardWall {
        lane_day: 1,
        streak: 0,
        jokers: 1,
        claimed: false,
        claim_enabled: true,
    };
    await_p09_panel(&mut app, "shrine opening and catalogue", |panel| {
        !panel.pending && panel.wall == Some(expected) && panel.details.is_some()
    })?;
    require_p09_collect_enabled(&mut app, true)?;
    require_p09_reward_cards(&mut app)?;

    p09_step(&mut app, capture.departure, capture.outside)?;
    click(&mut app, Kind::Collect)?;
    let refusal_text = "Open the daily reward shrine within reach, then refresh";
    await_p09_panel(&mut app, "out-of-reach claim refusal", |panel| {
        !panel.pending && panel.feedback == Some(refusal_text)
    })?;
    assert!(texts(&mut app).lines().any(|line| line == refusal_text));

    click(&mut app, Kind::Refresh)?;
    let closed = daily_reward::DailyRewardWall {
        claim_enabled: false,
        ..expected
    };
    await_p09_panel(&mut app, "fresh wall outside shrine reach", |panel| {
        !panel.pending
            && panel.feedback.is_none()
            && panel.wall == Some(closed)
            && panel.details.is_some()
    })?;
    require_p09_collect_enabled(&mut app, false)?;
    click(&mut app, Kind::Collect)?;
    if p09_panel(&app).is_none_or(|panel| panel.pending) {
        return Err("disabled Collect queued a claim outside shrine reach".into());
    }

    p09_step(&mut app, capture.return_step, capture.shrine_position)?;
    click(&mut app, Kind::Refresh)?;
    await_p09_panel(&mut app, "fresh shrine query and catalogue", |panel| {
        !panel.pending
            && panel.feedback.is_none()
            && panel.wall == Some(expected)
            && panel.details_attempted
            && panel.details.is_some()
    })?;
    require_p09_collect_enabled(&mut app, true)?;
    require_p09_reward_cards(&mut app)?;
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.request_logout();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        use crate::play::PlayEvent;
        match link.poll() {
            Some(PlayEvent::LoggedOut) => break,
            Some(PlayEvent::LogoutRefused(reason)) => {
                return Err(format!("P09 replay logout refused: {reason:?}").into());
            }
            Some(PlayEvent::Ended(reason)) => {
                return Err(format!("P09 replay disconnected before logout: {reason:?}").into());
            }
            _ if std::time::Instant::now() >= deadline => {
                return Err("P09 replay did not consume the logout".into());
            }
            Some(_) => {}
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
    completed
        .recv_timeout(std::time::Duration::from_secs(5))?
        .map_err(|error| error.to_string())?;
    task.abort();
    let _ = finish.send(());
    replay.abort();
    Ok(())
}

fn require_p09_reward_cards(app: &mut App) -> TestResult {
    if !texts(app)
        .lines()
        .any(|text| text == "Streak: 0    Jokers: 1    Day 1 of 7")
    {
        return Err("rendered reward summary differs from the fresh character's wall".into());
    }
    let world = app.world_mut();
    let mut rows = world.query_filtered::<&ChildOf, With<DayCell>>();
    let lane = rows
        .iter(world)
        .next()
        .ok_or("missing reward lane")?
        .parent();
    let lane_node = world
        .get::<Node>(lane)
        .ok_or("missing reward lane layout")?;
    if lane_node.flex_direction != FlexDirection::Row
        || lane_node.flex_wrap != FlexWrap::NoWrap
        || lane_node.direction == bevy::ui::InlineDirection::Rtl
    {
        return Err("reward days must form one left-to-right lane".into());
    }
    let children = world
        .get::<Children>(lane)
        .ok_or("reward lane has no cards")?;
    if children.len() != 7
        || children
            .iter()
            .any(|entity| world.get::<DayCell>(entity).is_none())
    {
        return Err("reward lane must contain exactly seven ordered cards".into());
    }
    let rendered: Vec<Vec<String>> = children
        .iter()
        .map(|entity| {
            world
                .get::<Children>(entity)
                .ok_or("reward card has no details")
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|children| {
            children
                .iter()
                .filter_map(|child| world.get::<Text>(child).map(|text| text.0.clone()))
                .collect()
        })
        .collect();
    // Global table and left-to-right client screenshot:
    // https://www.tibiawiki.com.br/wiki/Daily_Reward_System
    // https://www.tibiawiki.com.br/wiki/Arquivo:Winter_Update_2026_-_Teaser_2_01.png
    let rewards = [
        ("2 Cosmetic Tokens", "4 Cosmetic Tokens"),
        ("1 Prey Wildcard", "2 Prey Wildcards"),
        ("1 Temple Teleport Scroll", "1 Temple Teleport Scroll"),
        ("30 minutes XP Boost 10%", "30 minutes XP Boost 25%"),
        ("3 Cosmetic Tokens", "6 Cosmetic Tokens"),
        ("1 Prey Wildcard", "2 Prey Wildcards"),
        ("30 minutes XP Boost 20%", "30 minutes XP Boost 50%"),
    ];
    let expected: Vec<Vec<String>> = rewards
        .into_iter()
        .enumerate()
        .map(|(index, (free, premium))| {
            let today = if index == 0 { " — today" } else { "" };
            vec![
                format!("Day {}{today}", index + 1),
                format!("Free: {free}"),
                format!("Premium: {premium}"),
            ]
        })
        .collect();
    if rendered != expected {
        return Err(
            format!("playable reward cards: expected {expected:?}, observed {rendered:?}").into(),
        );
    }
    Ok(())
}

#[test]
fn p09_reward_cards_reject_missing_catalogue() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    let mut wall = panel();
    wall.details = None;
    outbox.bevy_reward_wall(wall);
    app.update();
    assert!(require_p09_reward_cards(&mut app).is_err());
    Ok(())
}

fn require_p09_collect_enabled(app: &mut App, expected: bool) -> TestResult {
    use bevy::ui::InteractionDisabled;
    let mut controls = app
        .world_mut()
        .query::<(&Control, Option<&InteractionDisabled>)>();
    let mut collect = controls
        .iter(app.world())
        .filter(|(control, _)| control.kind == Kind::Collect);
    if !collect
        .next()
        .is_some_and(|(_, disabled)| disabled.is_none() == expected)
        || collect.next().is_some()
    {
        return Err(format!("expected one Collect control with enabled={expected}").into());
    }
    Ok(())
}
