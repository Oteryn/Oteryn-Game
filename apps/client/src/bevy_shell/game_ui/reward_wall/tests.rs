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
    assert!(texts(&mut app).contains("Reward Wall"));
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
    let _dialog = {
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        play.link.bevy_server_modal_fixture()
    };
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

#[test]
fn daily_reward_reconnect_after_reset_shows_one_claim_in_local_and_remote_wall() -> TestResult {
    // audit row L12-205
    let (mut app, mut commands, outbox) = fixture()?;
    let mut wall = panel();
    wall.access_selected = true;
    let mut details = wall.details.take().ok_or("reward details")?;
    // The absolute boundary is useless to a client with a skewed wall clock.
    details.next_reset_at = Some(1);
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
mod batch17_claim;
mod batch28_remote;
mod batch40_history;
mod explained;
mod pictures;

#[test]
fn cgap_0032_daily_reward() -> Result<(), Box<dyn std::error::Error>> {
    reward_wall_collect_guard().map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0032-daily-reward", "retired", &[32, 33])
}

#[test]
fn reward_wall_previews_both_tiers_without_collecting() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    with_language(Language::Pl, || -> TestResult {
        app.update();
        let previews = app
            .world_mut()
            .query::<&Control>()
            .iter(app.world())
            .filter(|control| matches!(control.kind, Kind::Preview(_)))
            .count();
        // One tile a day shows both tiers.
        assert_eq!(previews, 7);
        assert!(texts(&mut app).contains("bronią: 7%"));
        assert!(texts(&mut app).contains("Dzień 1 - dziś"));
        click(&mut app, Kind::Preview(2))?;
        assert!(texts(&mut app).contains("Dzień 2 - podgląd"));
        click(&mut app, Kind::Collect)?;
        assert!(texts(&mut app).contains("Darmowe: Brak nagrody"));
        Ok(())
    })?;
    with_language(Language::En, || app.update());
    assert!(texts(&mut app).contains("Day 2 - preview"));
    assert!(texts(&mut app).contains("proficiency XP chance: 7%"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_question_does_not_resize_the_reward_wall() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let lines = |app: &mut App| {
        let mut lines: Vec<String> = texts(app).lines().map(str::to_owned).collect();
        lines.sort();
        lines
    };
    let before = lines(&mut app);
    let mut asked = panel();
    asked.pending = true;
    asked.feedback = Some(oteryn_client_ui::tr!("Waiting for the server"));
    outbox.bevy_reward_wall(asked.clone());
    app.update();
    assert_eq!(lines(&mut app), before);
    asked.pending = false;
    asked.feedback = Some("Refused");
    outbox.bevy_reward_wall(asked);
    app.update();
    assert!(texts(&mut app).contains("Refused"));
    Ok(())
}

#[test]
fn an_answer_keeps_the_reward_wall_and_an_equal_one_its_buttons() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let named = |app: &mut App, wanted: &str| {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
            .ok_or("named entity missing")
    };
    let refresh = |app: &mut App| {
        app.world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| (control.kind == Kind::Refresh).then_some(entity))
            .ok_or("refresh missing")
    };
    let root = named(&mut app, "reward_wall")?;
    let window = named(&mut app, "reward_wall.window")?;
    let caption = named(&mut app, "dialog.caption")?;
    let button = refresh(&mut app)?;
    let mut asked = panel();
    asked.pending = true;
    asked.details_attempted = false;
    asked.feedback = Some(oteryn_client_ui::tr!("Waiting for the server"));
    for next in [asked, panel()] {
        outbox.bevy_reward_wall(next);
        app.update();
        assert_eq!(refresh(&mut app)?, button);
    }
    let mut changed = panel();
    if let Some(wall) = &mut changed.wall {
        wall.streak = 31;
    }
    outbox.bevy_reward_wall(changed);
    app.update();
    assert!(texts(&mut app).contains("Streak: 31"));
    assert!(!texts(&mut app).contains("Streak: 9"));
    assert_eq!(named(&mut app, "reward_wall")?, root);
    assert_eq!(named(&mut app, "reward_wall.window")?, window);
    assert_eq!(named(&mut app, "dialog.caption")?, caption);
    Ok(())
}
