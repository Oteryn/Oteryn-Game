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
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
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
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualInstant(
        std::time::Instant::now() + std::time::Duration::from_secs(181),
    ));
    app.update();
    assert!(!texts(&mut app).contains("Reward resets in"));
    assert!(matches!(commands.try_recv()?, PlayCommand::DailyReward(_)));
    outbox.bevy_reward_wall(panel());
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

struct P09Peer {
    replies: std::collections::VecDeque<oteryn_client_runtime::daily_reward::DailyRewardReply>,
    details: std::collections::VecDeque<oteryn_session::GatedCommandResult>,
    refusal: Option<oteryn_client_runtime::daily_reward::DailyRewardResponse>,
    collected: Option<std::sync::mpsc::Sender<()>>,
}

impl crate::play::Stepper for P09Peer {
    fn daily_reward_selected(&self) -> bool {
        true
    }
    async fn daily_reward(
        &mut self,
        command: &oteryn_client_runtime::daily_reward::DailyRewardCommand,
    ) -> Result<
        oteryn_client_runtime::daily_reward::DailyRewardResponse,
        oteryn_session::SessionError,
    > {
        use oteryn_client_runtime::daily_reward::{DailyRewardCommand, DailyRewardResponse};
        if *command == DailyRewardCommand::Claim
            && let Some(reply) = self.refusal.take()
        {
            return Ok(reply);
        }
        if *command == DailyRewardCommand::Claim
            && self.replies.is_empty()
            && self.details.is_empty()
            && let Some(done) = self.collected.take()
        {
            let _ = done.send(());
        }
        if *command != DailyRewardCommand::Query {
            // End the replay at the Collect transport boundary. The live probe makes no grant.
            return Err(oteryn_session::SessionError::SessionUnusable);
        }
        Ok(DailyRewardResponse {
            status: oteryn_session::CommandStatus::Accepted,
            reply: Some(
                self.replies
                    .pop_front()
                    .ok_or(oteryn_session::SessionError::SessionUnusable)?,
            ),
        })
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        if (command.capability, command.kind) != (182, daily_reward::details::COMMAND_TYPE)
            || !command.payload.is_empty()
        {
            return Err(oteryn_session::SessionError::SessionUnusable);
        }
        self.details
            .pop_front()
            .ok_or(oteryn_session::SessionError::SessionUnusable)
    }
    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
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
        Err(oteryn_session::SessionError::SessionUnusable)
    }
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

#[test]
#[ignore = "requires the live P09 capture directory"]
fn p09_live_reward_wall_replay() -> TestResult {
    use bevy::ui::InteractionDisabled;
    use oteryn_client_ui::daily_reward::{
        CommandStatus, DailyRewardCommand, DailyRewardReply, DailyRewardResponse, decode_reply,
    };
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    let directory = std::path::PathBuf::from(
        std::env::var_os("P09_LIVE_CAPTURE_DIR").ok_or("missing live P09 capture directory")?,
    );
    let wall = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let DailyRewardReply::Wall(value) = decode_reply(
            DailyRewardCommand::Query,
            &std::fs::read(directory.join(name))?,
        )?
        else {
            return Err("expected captured Reward Wall".into());
        };
        Ok(value)
    };
    let initial = wall("p09-ready.bin")?;
    let refreshed = wall("p09-refresh.bin")?;
    let unopened = wall("p09-wall.bin")?;
    let catalogue = |prefix: &str, name: &str| -> Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::GatedCommandResult {
            command_id: std::env::var(format!("{prefix}_COMMAND_ID"))?.parse()?,
            server_sequence: std::env::var(format!("{prefix}_SERVER_SEQUENCE"))?.parse()?,
            status: CommandStatus::Accepted,
            payload: std::fs::read(directory.join(name))?,
        })
    };
    let browse = catalogue("P09_BROWSE_DETAILS", "p09-browse-details.bin")?;
    let first = catalogue("P09_DETAILS", "p09-details.bin")?;
    let second = catalogue("P09_REFRESH_DETAILS", "p09-refresh-details.bin")?;
    require_p09_fresh_catalogue(&browse, &first)?;
    require_p09_fresh_catalogue(&first, &second)?;
    let browse_details = daily_reward::details::Details::decode(&browse.payload)?;
    let first_details = daily_reward::details::Details::decode(&first.payload)?;
    let second_details = daily_reward::details::Details::decode(&second.payload)?;
    let (mut app, commands, outbox) = fixture()?;
    let (collected, received) = std::sync::mpsc::channel();
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let (probe, peer_commands) = tokio::sync::mpsc::unbounded_channel();
    let widget_commands = probe.clone();
    let forward = runtime.spawn(async move {
        let mut commands = commands;
        while let Some(command) = commands.recv().await {
            if widget_commands.send(command).is_err() {
                break;
            }
        }
    })?;
    let task = runtime.spawn(crate::play::run_session(
        P09Peer {
            replies: [
                DailyRewardReply::Wall(unopened),
                DailyRewardReply::Wall(initial),
                DailyRewardReply::Wall(refreshed),
            ]
            .into(),
            details: [browse, first, second].into(),
            refusal: Some(DailyRewardResponse {
                status: CommandStatus::Rejected,
                reply: Some(decode_reply(
                    DailyRewardCommand::Claim,
                    &std::fs::read(directory.join("p09-claim.bin"))?,
                )?),
            }),
            collected: Some(collected),
        },
        peer_commands,
        outbox,
    ))?;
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
    await_p09_panel(&mut app, "browse wall and catalogue", |panel| {
        !panel.pending
            && panel.wall == Some(unopened)
            && panel.details.as_ref() == Some(&browse_details)
    })?;
    let cards_on_open = require_p09_reward_cards(&mut app);

    let mut controls = app
        .world_mut()
        .query::<(&Control, Option<&InteractionDisabled>)>();
    assert_eq!(
        controls
            .iter(app.world())
            .filter(|(control, disabled)| control.kind == Kind::Collect && disabled.is_some())
            .count(),
        1
    );
    click(&mut app, Kind::Collect)?;
    if p09_panel(&app).is_none_or(|panel| panel.pending) {
        return Err("disabled Collect queued a claim".into());
    }
    // Send the deliberate wire-level probe because Collect is disabled on the unopened wall.
    probe.send(PlayCommand::DailyReward(DailyRewardCommand::Claim))?;
    let refusal_text = "Open the daily reward shrine within reach, then refresh";
    await_p09_panel(&mut app, "unopened claim refusal", |panel| {
        panel.feedback == Some(refusal_text)
    })?;
    assert!(texts(&mut app).lines().any(|line| line == refusal_text));
    assert!(p09_panel(&app).is_some_and(
        |panel| panel.wall == Some(unopened) && panel.details.as_ref() == Some(&browse_details)
    ));

    click(&mut app, Kind::Refresh)?;
    await_p09_panel(&mut app, "refusal recovery and open shrine", |panel| {
        !panel.pending
            && panel.feedback.is_none()
            && panel.wall == Some(initial)
            && panel.details.as_ref() == Some(&first_details)
    })?;
    require_p09_collect_enabled(&mut app)?;

    click(&mut app, Kind::Refresh)?;
    await_p09_panel(&mut app, "second refresh and fresh catalogue", |panel| {
        !panel.pending
            && panel.details_attempted
            && panel.wall == Some(refreshed)
            && panel.details.as_ref() == Some(&second_details)
    })?;
    require_p09_collect_enabled(&mut app)?;
    let cards_on_refresh = require_p09_reward_cards(&mut app);
    click(&mut app, Kind::Collect)?;
    received.recv_timeout(std::time::Duration::from_secs(5))?;
    task.abort();
    forward.abort();
    cards_on_open?;
    cards_on_refresh
}

fn require_p09_reward_cards(app: &mut App) -> TestResult {
    let world = app.world_mut();
    let mut rows = world.query_filtered::<&ChildOf, With<DayCell>>();
    let cells: Vec<Vec<String>> = rows
        .iter(world)
        .next()
        .and_then(|parent| world.get::<Children>(parent.parent()))
        .into_iter()
        .flat_map(|children| children.iter())
        .filter(|entity| world.get::<DayCell>(*entity).is_some())
        .filter_map(|entity| world.get::<Children>(entity))
        .map(|children| {
            children
                .iter()
                .filter_map(|child| world.get::<Text>(child).map(|text| text.0.clone()))
                .collect()
        })
        .collect();
    let rewards = [
        ("2 Cosmetic Tokens", "4 Cosmetic Tokens"),
        ("1 Prey Wildcards", "2 Prey Wildcards"),
        ("1 Temple Teleport Scroll", "1 Temple Teleport Scroll"),
        ("30 minutes XP Boost 10%", "30 minutes XP Boost 25%"),
        ("3 Cosmetic Tokens", "6 Cosmetic Tokens"),
        ("1 Prey Wildcards", "2 Prey Wildcards"),
        ("30 minutes XP Boost 20%", "30 minutes XP Boost 50%"),
    ];
    let expected: Vec<Vec<String>> = rewards
        .into_iter()
        .enumerate()
        .map(|(index, (free, premium))| {
            let today = if index == 0 { " — today" } else { "" };
            vec![
                format!("Day {}{today}", index + 1),
                free.to_owned(),
                premium.to_owned(),
            ]
        })
        .collect();
    if cells != expected {
        return Err(
            format!("playable reward cards: expected {expected:?}, observed {cells:?}").into(),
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

fn require_p09_collect_enabled(app: &mut App) -> TestResult {
    use bevy::ui::InteractionDisabled;
    let mut controls = app
        .world_mut()
        .query::<(&Control, Option<&InteractionDisabled>)>();
    let mut collect = controls
        .iter(app.world())
        .filter(|(control, _)| control.kind == Kind::Collect);
    if !matches!(collect.next(), Some((_, None))) || collect.next().is_some() {
        return Err("playable shrine query must enable exactly one Collect control".into());
    }
    Ok(())
}

fn require_p09_fresh_catalogue(
    initial: &oteryn_session::GatedCommandResult,
    refresh: &oteryn_session::GatedCommandResult,
) -> TestResult {
    if refresh.command_id <= initial.command_id
        || refresh.server_sequence <= initial.server_sequence
    {
        return Err("Refresh reused a catalogue reply".into());
    }
    Ok(())
}

#[test]
fn p09_refresh_rejects_reused_catalogue_identity() {
    let initial = oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 3,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![],
    };
    assert!(require_p09_fresh_catalogue(&initial, &initial).is_err());
}
