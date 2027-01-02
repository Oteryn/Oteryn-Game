//! What the board shows and says as the Tibia client does: the week, the help signs, the levels
//! of the difficulties, and a fight whose permit has run out.
use super::*;
use crate::bevy_shell::game_ui::{parts::HoverText, task_board::layout::week_share};
use crate::combat_input::PlayCommand;
use model::task_board::soulpit as wire;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut query = world.query::<&Text>();
    query.iter(world).map(|text| text.0.clone()).collect()
}

fn says(app: &mut App, wanted: &str) -> bool {
    texts(app).iter().any(|text| text == wanted)
}

fn hovers(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut query = world.query::<&HoverText>();
    query.iter(world).map(|text| text.0.clone()).collect()
}

/// The difficulties of the week that can be pressed.
fn starts(app: &mut App) -> Vec<u8> {
    let world = app.world_mut();
    let mut query = world.query::<&Action>();
    let mut levels: Vec<u8> = query
        .iter(world)
        .filter_map(|action| match action.kind {
            Kind::Extra(extras::Action::Start(level)) => Some(level),
            _ => None,
        })
        .collect();
    levels.sort_unstable();
    levels
}

fn sent(commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>) -> Vec<(u8, u16)> {
    let mut sent = Vec::new();
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::Feature(command) = command
            && let Ok(request) = decode_request(&command.payload)
        {
            sent.push((request.action, request.selection));
        }
    }
    sent
}

#[test]
fn a_week_begins_only_at_a_level_that_allows_it_and_after_a_question() -> TestResult {
    let mut value = panel();
    value.weekly.as_mut().ok_or("board")?.weekly.started = false;
    let (mut app, mut commands, outbox) = extra_fixture(value)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
    // Nobody knows the level yet, so the server decides.
    assert_eq!(starts(&mut app), [0, 1, 2, 3]);
    assert!(says(&mut app, "Select the difficulty for your next tasks."));

    // Level 30.
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    assert_eq!(starts(&mut app), [0, 1]);
    assert!(says(&mut app, "Start weekly: Master"));
    for level in [150, 400] {
        let wanted = format!("The minimum level to start this difficulty is {level}");
        assert!(hovers(&mut app).contains(&wanted), "{wanted}");
    }

    sent(&mut commands);
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::Extra(extras::Action::Start(1)))
    })?;
    assert!(sent(&mut commands).is_empty(), "one click began the week");
    assert!(says(
        &mut app,
        "Start the weekly tasks with the difficulty Adept? You cannot change it until the next \
         week."
    ));
    extra_click(&mut app, |kind| matches!(kind, Kind::ConfirmExtra(_)))?;
    let asked = sent(&mut commands);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked.first().map(|request| request.1), Some(1));
    Ok(())
}

#[test]
fn the_week_shows_its_steps_its_points_and_the_locked_slots() -> TestResult {
    assert_eq!(week_share(0), 0);
    assert_eq!(week_share(2), 50);
    assert_eq!(week_share(4), 100);
    assert_eq!(week_share(17), 450);
    assert_eq!(week_share(18), 500);
    assert_eq!(week_share(40), 500);

    let mut value = panel();
    let week = &mut value.weekly.as_mut().ok_or("board")?.weekly;
    week.multiplier = 2;
    week.kill_experience = 1_234_567;
    week.kills = (0..6)
        .map(|index| KillTask {
            race: "oteryn:creature.rat".into(),
            required: 10,
            current: if index < 3 { 10 } else { 0 },
        })
        .collect();
    week.deliveries = (0..6)
        .map(|index| DeliveryTask {
            item: 42,
            required: 2,
            current: 0,
            delivered: index < 1,
        })
        .collect();
    let (mut app, _commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
    for text in ["x1", "x2", "x3", "x5", "x8", "Completed Tasks: 4"] {
        assert!(says(&mut app, text), "{text}");
    }
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("Kill XP: 1,234,567"))
    );
    assert!(says(&mut app, "Week 42 | Difficulty Adept | Multiplier 2"));
    let hovers = hovers(&mut app);
    assert!(
        hovers
            .iter()
            .any(|text| text == "Kill Tasks: 3\nDelivery Tasks: 1\nTotal: 4")
    );
    // 3 kills of 50 points and one delivery of 75, twice.
    assert!(
        hovers.iter().any(|text| text
            .ends_with("= 225  base points\nx 2  reward multiplier\n= 450  Hunting Task Points")),
        "{hovers:?}"
    );

    let unlocks = |app: &mut App| {
        texts(app)
            .iter()
            .filter(|text| *text == "Unlock permanently")
            .count()
    };
    assert_eq!(unlocks(&mut app), 2);
    value.weekly.as_mut().ok_or("board")?.weekly.expanded = true;
    value.open = true;
    outbox.bevy_task_board_fixture(value);
    app.update();
    assert_eq!(unlocks(&mut app), 0);
    Ok(())
}

#[test]
fn the_help_signs_explain_the_bounties_the_tokens_and_the_talisman() -> TestResult {
    let mut value = panel();
    value.weekly.as_mut().ok_or("board")?.bounty.rerolls = model::REROLL_TOKEN_CAP;
    let (mut app, _commands, _outbox) = extra_fixture(value)?;
    let shown = hovers(&mut app);
    for start in [
        "Select one of three Bounty tasks",
        "You have reached the maximum of 10 Reroll Tokens.",
        "Adept tasks include easy and medium creatures.",
        "Upgrades to your Bounty Talisman are permanent",
    ] {
        assert!(shown.iter().any(|text| text.starts_with(start)), "{start}");
    }
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::Open(Choices::Difficulty))
    })?;
    let shown = hovers(&mut app);
    assert!(
        shown
            .iter()
            .any(|text| text == "Master tasks include hard and challenging creatures.")
    );
    Ok(())
}

fn page(races: &[(u16, &str)], next: Option<u16>, permit: u8) -> wire::Reply {
    wire::Reply {
        status: wire::Status::Catalogue,
        balance: Some(100),
        authorization: Some([permit; 16]),
        next,
        total: 3,
        rules: wire::EntryRules {
            required_level: 8,
            time_limit_seconds: 600,
            authorization_ms: 10_000,
        },
        entries: races
            .iter()
            .map(|(race, name)| wire::Fight {
                race: *race,
                name: (*name).into(),
                stars: 2,
                cost: 30,
            })
            .collect(),
        reason: String::new(),
    }
}

fn fights_asked(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Vec<wire::Request> {
    let mut asked = Vec::new();
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::Feature(command) = command
            && command.kind == wire::COMMAND_TYPE
            && let Ok(request) = wire::Request::decode(&command.payload)
        {
            asked.push(request);
        }
    }
    asked
}

#[test]
fn the_fights_of_all_pages_stand_in_one_list_and_an_old_permit_is_renewed() -> TestResult {
    let mut value = panel();
    value.fights.reply = Some(page(&[(5, "Rat"), (9, "Bear")], Some(9), 1));
    value.fights.received_at = Some(std::time::Instant::now());
    let (mut app, mut commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Soulseals)))?;
    value.open = true;
    outbox.bevy_task_board_fixture(value.clone());
    app.update();
    fights_asked(&mut commands);

    // The next page is read without a question and joins the list.
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::Extra(extras::Action::Page(9)))
    })?;
    assert_eq!(
        fights_asked(&mut commands),
        [wire::Request::Catalogue { after: 9 }]
    );
    value.fights.reply = Some(page(&[(12, "Cyclops")], None, 2));
    value.fights.received_at =
        std::time::Instant::now().checked_sub(std::time::Duration::from_secs(20));
    outbox.bevy_task_board_fixture(value.clone());
    app.update();
    let listed: Vec<String> = texts(&mut app)
        .into_iter()
        .filter(|text| matches!(text.as_str(), "Rat" | "Bear" | "Cyclops"))
        .collect();
    assert_eq!(listed.len(), 3);
    assert!(!says(&mut app, "Next fights"));

    // The player has read for 20 seconds: the page of the bear is asked for again.
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::Extra(extras::Action::Fight(9)))
    })?;
    assert!(says(
        &mut app,
        "Enter a solo fight against Bear for 30 Soulseals?"
    ));
    extra_click(&mut app, |kind| matches!(kind, Kind::ConfirmExtra(_)))?;
    assert_eq!(
        fights_asked(&mut commands),
        [wire::Request::Catalogue { after: 8 }]
    );
    value.fights.reply = Some(page(&[(9, "Bear"), (12, "Cyclops")], None, 3));
    value.fights.received_at = Some(std::time::Instant::now());
    outbox.bevy_task_board_fixture(value);
    app.update();
    assert_eq!(
        fights_asked(&mut commands),
        [wire::Request::Enter {
            authorization: [3; 16],
            race: 9
        }]
    );
    Ok(())
}
