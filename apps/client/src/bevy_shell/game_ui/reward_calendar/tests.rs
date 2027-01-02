use super::{
    super::{parts, reward_wall},
    *,
};
use crate::{
    bevy_shell::{
        owner::{ActivePlay, HostOwner, Phase},
        ui::sheet,
    },
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{
    asset::AssetPlugin, input_focus::InputFocus, time::TimeUpdateStrategy, ui::InteractionDisabled,
};
use oteryn_client_ui::{
    daily_reward::{DailyRewardPanel, DayState},
    localization::{Language, with_language},
};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Found<T> = Result<T, Box<dyn std::error::Error>>;
type Commands = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;

/// The open window with the sample, on a clock that stands still, and the time on it.
fn fixture() -> Found<(App, Commands, Outbox, Instant)> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    super::super::dialog::install_scroll_memory(&mut app);
    reward_wall::install(&mut app);
    install(&mut app);
    app.update();
    let now = app
        .world()
        .resource::<Time<Real>>()
        .last_update()
        .ok_or("time")?;
    app.insert_resource(TimeUpdateStrategy::ManualInstant(now));
    outbox.bevy_reward_wall(sample::panel(now));
    app.update();
    Ok((app, commands, outbox, now))
}
fn panel(app: &App) -> Found<DailyRewardPanel> {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.link.daily_reward_panel())
}
fn all_named(app: &mut App, name: &str) -> Vec<Entity> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .filter_map(|(entity, found)| (found.as_str() == name).then_some(entity))
        .collect()
}
fn named(app: &mut App, name: &str) -> Found<Entity> {
    let found = all_named(app, name).first().copied();
    Ok(found.ok_or_else(|| format!("{name} missing"))?)
}
/// `root` and everything in it, from top to bottom.
fn tree(app: &App, root: Entity) -> Vec<Entity> {
    let mut found = vec![root];
    if let Some(children) = app.world().get::<Children>(root) {
        for child in children.iter() {
            found.extend(tree(app, child));
        }
    }
    found
}
fn texts(app: &App, root: Entity) -> Vec<String> {
    tree(app, root)
        .into_iter()
        .filter_map(|entity| app.world().get::<Text>(entity))
        .map(|text| text.0.clone())
        .collect()
}
fn hovers(app: &App, root: Entity) -> Vec<String> {
    tree(app, root)
        .into_iter()
        .filter_map(|entity| app.world().get::<parts::HoverText>(entity))
        .map(|hover| hover.0.clone())
        .collect()
}
fn control(app: &mut App, kind: Kind) -> Found<Entity> {
    let found = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity));
    Ok(found.ok_or("control missing")?)
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = control(app, kind)?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}
fn escape(app: &mut App) {
    app.world_mut()
        .write_message(bevy::input::keyboard::KeyboardInput {
            key_code: KeyCode::Escape,
            logical_key: bevy::input::keyboard::Key::Escape,
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    app.update();
}
/// The place of the text with the time of a day, and its colour.
fn clock(app: &mut App, day: &str) -> Found<(String, TextColor)> {
    let card = named(app, day)?;
    let found = tree(app, card)
        .into_iter()
        .find(|entity| app.world().get::<Countdown>(*entity).is_some())
        .ok_or("no time")?;
    let text = app.world().get::<Text>(found).ok_or("text")?;
    let color = app.world().get::<TextColor>(found).ok_or("colour")?;
    Ok((text.0.clone(), *color))
}

#[test]
fn reward_calendar_shows_every_state_of_a_day() -> TestResult {
    let (mut app, ..) = fixture()?;
    // The day, its place, its border, the words of its last line and whether it can be claimed.
    let days: [(&str, usize, BorderColor, &[&str], bool); 6] = [
        (
            "12.1",
            0,
            sheet::border_color("reward_calendar.border.claimed"),
            &["Claimed"],
            false,
        ),
        (
            "12.7",
            6,
            sheet::border_color("reward_calendar.border.missed"),
            &["Missed"],
            false,
        ),
        (
            "12.9",
            8,
            sheet::border_color("reward_calendar.border.normal"),
            &["Available for:", "20:00:00", "Claim"],
            true,
        ),
        (
            "12.10",
            9,
            sheet::border_color("reward_calendar.border.today"),
            &["Available for:", "44:00:00", "Claim"],
            true,
        ),
        (
            "12.11",
            10,
            sheet::border_color("reward_calendar.border.normal"),
            &["Unlocks in:", "20:00:00", "Claim"],
            false,
        ),
        (
            "1.7",
            37,
            sheet::border_color("reward_calendar.border.normal"),
            &["Claim"],
            false,
        ),
    ];
    for (day, place, border, words, enabled) in days {
        let card = named(&mut app, &format!("reward_calendar.day.{day}"))?;
        assert_eq!(app.world().get::<BorderColor>(card), Some(&border), "{day}");
        let shown = texts(&app, card);
        assert!(
            shown.ends_with(
                &words
                    .iter()
                    .map(|word| (*word).to_owned())
                    .collect::<Vec<_>>()
            ),
            "{day}: {shown:?}"
        );
        let times = shown.iter().filter(|text| text.contains(":00:00")).count();
        assert_eq!(times, usize::from(words.len() == 3), "{day}");
        let button = control(&mut app, Kind::Claim(place))?;
        assert!(tree(&app, card).contains(&button), "{day}");
        assert_eq!(
            app.world().get::<InteractionDisabled>(button).is_none(),
            enabled,
            "{day}"
        );
    }
    let later = control(&mut app, Kind::Claim(37))?;
    assert_eq!(
        hovers(&app, later),
        ["This reward is not available yet.".to_owned()]
    );
    Ok(())
}

#[test]
fn reward_calendar_hatches_only_missed_days() -> TestResult {
    let (mut app, ..) = fixture()?;
    assert_eq!(all_named(&mut app, "reward_calendar.hatch").len(), 2);
    for day in ["12.7", "12.8"] {
        let card = named(&mut app, &format!("reward_calendar.day.{day}"))?;
        let dotted = all_named(&mut app, "reward_calendar.hatch.dots")
            .into_iter()
            .filter(|dots| tree(&app, card).contains(dots))
            .any(|dots| app.world().get::<ImageNode>(dots).is_some());
        assert!(dotted, "{day}");
    }
    Ok(())
}

#[test]
fn reward_calendar_shows_the_progress_and_the_bonus() -> TestResult {
    let (mut app, ..) = fixture()?;
    let bars: Vec<(u64, u64)> = app
        .world_mut()
        .query::<&parts::Progress>()
        .iter(app.world())
        .map(|bar| (bar.value, bar.max))
        .collect();
    assert_eq!(bars, [(6, 30)]);
    let place = named(&mut app, "reward_calendar.bar.place")?;
    let numbers: Vec<String> = texts(&app, place)
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect();
    assert_eq!(numbers, ["0", "5", "10", "15", "20", "25", "30"]);
    let badge = named(&mut app, "reward_calendar.badge")?;
    assert_eq!(texts(&app, badge), ["6"]);
    let bonus = named(&mut app, "reward_calendar.bonus")?;
    assert_eq!(texts(&app, bonus), ["+2%"]);
    let icon = named(&mut app, "reward_calendar.bonus.icon")?;
    assert!(hovers(&app, icon).concat().contains("experience bonus"));
    Ok(())
}

#[test]
fn reward_calendar_has_three_columns_for_38_days() -> TestResult {
    let (mut app, ..) = fixture()?;
    let rows = all_named(&mut app, "reward_calendar.row");
    let mut cards: Vec<usize> = rows
        .iter()
        .filter_map(|row| app.world().get::<Children>(*row))
        .map(|cards| cards.iter().count())
        .collect();
    cards.sort_unstable();
    assert_eq!(cards, [vec![2], vec![3; 12]].concat());
    for (day, date, reward) in [
        ("12.1", "December 01", ["+5 x", "Cosmetic Tokens"]),
        ("12.31", "December 31", ["+3 x", "Prey Wildcards"]),
        ("1.6", "January 06", ["+5 x", "Cosmetic Tokens"]),
    ] {
        let card = named(&mut app, &format!("reward_calendar.day.{day}"))?;
        let shown = texts(&app, card);
        assert!(shown.iter().any(|text| text == date), "{day}: {shown:?}");
        for word in reward {
            assert!(shown.iter().any(|text| text == word), "{day}: {shown:?}");
        }
    }
    Ok(())
}

#[test]
fn reward_calendar_shortens_a_long_list_and_tells_it_all_in_the_hint() -> TestResult {
    let (mut app, ..) = fixture()?;
    assert_eq!(all_named(&mut app, "reward_calendar.more").len(), 1);
    let card = named(&mut app, "reward_calendar.day.1.7")?;
    let shown = texts(&app, card);
    assert!(shown.iter().any(|text| text == "..."));
    assert!(!shown.iter().any(|text| text.contains("Amplification")));
    let more = named(&mut app, "reward_calendar.more")?;
    assert!(tree(&app, card).contains(&more));
    let hint = hovers(&app, more).concat();
    assert_eq!(hint.lines().next(), Some("January 07"));
    assert_eq!(hint.lines().count(), 10);
    assert!(hint.contains("+50% Loot for 2h"));
    assert!(hint.contains("+0.4% Transcendence for 2h"));
    assert!(hint.contains("+9% Amplification for 2h"));
    // Five short rewards fit without one.
    let bundle = named(&mut app, "reward_calendar.day.12.14")?;
    let shown = texts(&app, bundle);
    assert!(shown.iter().any(|text| text == "Amplification for 2h"));
    assert!(!shown.iter().any(|text| text == "..."));
    Ok(())
}

#[test]
fn reward_calendar_closes_with_escape_and_its_button() -> TestResult {
    let (mut app, _, outbox, now) = fixture()?;
    escape(&mut app);
    assert!(!panel(&app)?.calendar_open);
    assert!(all_named(&mut app, "reward_calendar").is_empty());
    outbox.bevy_reward_wall(sample::panel(now));
    app.update();
    app.update();
    assert_eq!(all_named(&mut app, "reward_calendar").len(), 1);
    click(&mut app, Kind::Close)?;
    assert!(!panel(&app)?.calendar_open);
    assert!(all_named(&mut app, "reward_calendar").is_empty());
    Ok(())
}

#[test]
fn reward_calendar_opens_from_the_wall_only_when_there_is_one() -> TestResult {
    let (mut app, _, outbox, now) = fixture()?;
    let button = |app: &mut App| {
        app.world_mut()
            .query::<(Entity, &reward_wall::Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                (control.kind == reward_wall::Kind::Calendar).then_some(entity)
            })
    };
    // What the server sends today: a wall without a calendar.
    outbox.bevy_reward_wall(DailyRewardPanel {
        selected: true,
        open: true,
        ..Default::default()
    });
    app.update();
    assert!(button(&mut app).is_none());
    assert!(all_named(&mut app, "reward_calendar").is_empty());
    outbox.bevy_reward_wall(DailyRewardPanel {
        open: true,
        calendar_open: false,
        ..sample::panel(now)
    });
    app.update();
    assert!(all_named(&mut app, "reward_calendar").is_empty());
    let entity = button(&mut app).ok_or("no calendar button")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    assert!(panel(&app)?.calendar_open);
    assert_eq!(all_named(&mut app, "reward_calendar").len(), 1);
    // Escape closes the window on top and leaves the wall.
    app.update();
    escape(&mut app);
    assert!(!panel(&app)?.calendar_open);
    assert!(panel(&app)?.open);
    Ok(())
}

#[test]
fn reward_calendar_claim_says_why_and_claims_nothing() -> TestResult {
    let (mut app, mut commands, ..) = fixture()?;
    while commands.try_recv().is_ok() {}
    let before = panel(&app)?;
    let card = named(&mut app, "reward_calendar.day.12.10")?;
    let refusal = "The server does not support calendar rewards yet. Nothing was claimed.";
    let notice = named(&mut app, "reward_calendar.notice")?;
    // A day that is not open gives no answer at all.
    click(&mut app, Kind::Claim(20))?;
    assert_eq!(texts(&app, notice), [""]);
    click(&mut app, Kind::Claim(sample::TODAY))?;
    assert_eq!(texts(&app, notice), [refusal]);
    assert!(commands.try_recv().is_err());
    let after = panel(&app)?;
    assert_eq!(after, before);
    let calendar = after.calendar.ok_or("calendar")?;
    assert_eq!(calendar.claimed(), 6);
    assert!(matches!(
        calendar.days[sample::TODAY].state,
        DayState::Open { .. }
    ));
    assert_eq!(named(&mut app, "reward_calendar.day.12.10")?, card);
    assert!(!texts(&app, card).iter().any(|text| text == "Claimed"));
    Ok(())
}

#[test]
fn reward_calendar_time_runs_without_new_cards() -> TestResult {
    let (mut app, _, _, now) = fixture()?;
    let (today, yesterday, next) = (
        "reward_calendar.day.12.10",
        "reward_calendar.day.12.9",
        "reward_calendar.day.12.11",
    );
    let button = control(&mut app, Kind::Claim(sample::TODAY))?;
    let long = sheet::text_color("reward_calendar.time.long");
    let short = sheet::text_color("reward_calendar.time.short");
    let white = sheet::text_color("reward_calendar.time.next");
    assert_eq!(clock(&mut app, today)?, ("44:00:00".into(), long));
    assert_eq!(clock(&mut app, yesterday)?, ("20:00:00".into(), short));
    assert_eq!(clock(&mut app, next)?, ("20:00:00".into(), white));
    for (seconds, left, color) in [
        (1, "43:59:59", long),
        (20 * 3600, "24:00:00", long),
        (20 * 3600 + 1, "23:59:59", short),
        (50 * 3600, "00:00:00", short),
    ] {
        app.insert_resource(TimeUpdateStrategy::ManualInstant(
            now + Duration::from_secs(seconds),
        ));
        app.update();
        assert_eq!(clock(&mut app, today)?, (left.into(), color));
        assert_eq!(control(&mut app, Kind::Claim(sample::TODAY))?, button);
    }
    // Only the server opens a day: its time stops at zero and the button stays off.
    assert_eq!(clock(&mut app, next)?, ("00:00:00".into(), white));
    let waiting = control(&mut app, Kind::Claim(10))?;
    assert!(app.world().get::<InteractionDisabled>(waiting).is_some());
    Ok(())
}

#[test]
fn reward_calendar_keeps_its_place_when_it_is_drawn_again() -> TestResult {
    let (mut app, _, outbox, now) = fixture()?;
    let window = named(&mut app, "reward_calendar.window")?;
    let area = named(&mut app, "reward_calendar.scroll")?;
    app.world_mut()
        .entity_mut(area)
        .insert(ScrollPosition(Vec2::new(0., 120.)));
    let mut changed = sample::panel(now);
    if let Some(calendar) = &mut changed.calendar {
        calendar.days[sample::TODAY].state = DayState::Claimed;
    }
    outbox.bevy_reward_wall(changed);
    app.update();
    assert_eq!(named(&mut app, "reward_calendar.window")?, window);
    let badge = named(&mut app, "reward_calendar.badge")?;
    assert_eq!(texts(&app, badge), ["7"]);
    let drawn = named(&mut app, "reward_calendar.scroll")?;
    assert_ne!(drawn, area);
    assert_eq!(
        app.world().get::<ScrollPosition>(drawn).map(|at| at.0.y),
        Some(120.)
    );
    Ok(())
}

#[test]
fn reward_calendar_speaks_polish() -> TestResult {
    with_language(Language::Pl, || -> TestResult {
        let (mut app, ..) = fixture()?;
        let window = named(&mut app, "reward_calendar.window")?;
        let shown = texts(&app, window);
        for word in ["Kalendarz nagród", "10 grudnia", "Odbierz", "Minęło"] {
            assert!(shown.iter().any(|text| text == word), "{word}: {shown:?}");
        }
        Ok(())
    })
}
