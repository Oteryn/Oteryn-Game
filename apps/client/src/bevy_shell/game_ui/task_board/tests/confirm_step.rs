//! Delivery asks first; the fight list cannot be paged while a page is loading.
use super::*;
use crate::combat_input::PlayCommand;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}

fn click_caption(app: &mut App, label: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or("caption")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn weekly_delivery_is_sent_only_after_confirmation() -> TestResult {
    let mut value = panel();
    value
        .weekly
        .as_mut()
        .ok_or("board")?
        .weekly
        .deliveries
        .push(DeliveryTask {
            item: 123,
            required: 2,
            current: 2,
            delivered: false,
        });
    let (mut app, mut commands, _outbox) = extra_fixture(value)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
    while commands.try_recv().is_ok() {}
    extra_click(&mut app, |kind| matches!(kind, Kind::Deliver(0)))?;
    assert!(
        commands.try_recv().is_err(),
        "one click delivered the items"
    );
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Do you really want to deliver 2x item 123?")
    );
    click_caption(&mut app, "Confirm")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("delivery command".into());
    };
    assert!(!command.payload.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn next_fights_waits_for_the_page_in_flight() -> TestResult {
    use model::task_board::soulpit as wire;
    let mut value = panel();
    value.fights.reply = Some(wire::Reply {
        status: wire::Status::Catalogue,
        balance: Some(37),
        authorization: None,
        next: Some(5),
        total: 9,
        rules: wire::EntryRules {
            required_level: 8,
            time_limit_seconds: 600,
            authorization_ms: 10000,
        },
        entries: vec![],
        reason: String::new(),
    });
    value.fights.received_at = Some(std::time::Instant::now());
    value.fights.pending = Some(wire::Request::Catalogue { after: 5 });
    let (mut app, _commands, _outbox) = extra_fixture(value)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Soulseals)))?;
    assert!(
        !app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .any(|action| matches!(action.kind, Kind::Extra(extras::Action::Page(_)))),
        "Next fights can be pressed while a page is loading"
    );
    Ok(())
}

fn fights(after: Option<u16>) -> model::task_board::soulpit::Reply {
    use model::task_board::soulpit as wire;
    wire::Reply {
        status: wire::Status::Catalogue,
        balance: Some(37),
        authorization: None,
        next: after,
        total: 9,
        rules: wire::EntryRules {
            required_level: 8,
            time_limit_seconds: 600,
            authorization_ms: 10000,
        },
        entries: vec![],
        reason: String::new(),
    }
}

/// The pages of fights that were asked for.
fn pages(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Vec<model::task_board::soulpit::Request> {
    use model::task_board::soulpit as wire;
    let mut pages = Vec::new();
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::Feature(command) = command
            && command.kind == wire::COMMAND_TYPE
            && let Ok(request) = wire::Request::decode(&command.payload)
        {
            pages.push(request);
        }
    }
    pages
}

#[test]
fn refresh_during_a_page_of_fights_reads_the_first_page_after_it() -> TestResult {
    use model::task_board::soulpit::Request;
    let mut value = panel();
    value.fights.reply = Some(fights(Some(5)));
    let (mut app, mut commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Soulseals)))?;
    assert_eq!(pages(&mut commands), [Request::Catalogue { after: 0 }]);
    value.open = true;
    let refresh: fn(&Kind) -> bool = |kind| matches!(kind, Kind::Refresh);
    let tab: fn(&Kind) -> bool = |kind| matches!(kind, Kind::Tab(Tab::Soulseals));
    for again in [refresh, tab] {
        value.fights.pending = Some(Request::Catalogue { after: 5 });
        outbox.bevy_task_board_fixture(value.clone());
        app.update();
        extra_click(&mut app, again)?;
        assert!(pages(&mut commands).is_empty());
        // The page arrives; the list goes back to the start, where a search begins.
        value.fights.pending = None;
        value.fights.reply = Some(fights(None));
        outbox.bevy_task_board_fixture(value.clone());
        app.update();
        app.update();
        assert_eq!(pages(&mut commands), [Request::Catalogue { after: 0 }]);
    }
    Ok(())
}

#[test]
fn a_creature_that_is_not_on_the_board_is_chosen_by_its_name() -> TestResult {
    let mut value = panel();
    value.weekly.as_mut().ok_or("reply")?.bounty.lists = vec![ListSlot {
        unlocked: true,
        preferred: String::new(),
        unwanted: String::new(),
    }];
    let (mut app, mut commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Preferences)))?;
    while commands.try_recv().is_ok() {}
    let field = app
        .world_mut()
        .query_filtered::<Entity, With<SearchField>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(field)
        .insert(bevy::text::EditableText::new("Mooh'Tah Warrior"));
    app.update();
    app.update();
    // The server refuses the list of creatures that the tab asked for, first the whole one and
    // then the typed word, so the name decides.
    value.open = true;
    for _ in 0..2 {
        while commands.try_recv().is_ok() {}
        outbox.bevy_task_board_fixture(value.clone());
        app.update();
        app.update();
    }
    click_caption(&mut app, "Unwanted by exact name: Mooh'Tah Warrior")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("preference command".into());
    };
    let request = decode_request(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(request.race, "oteryn:creature.mooh_tah_warrior");
    assert_eq!((request.action, request.selection), (14, 0));
    Ok(())
}

#[test]
fn another_page_does_not_open_where_the_last_one_was_scrolled_to() -> TestResult {
    fn page(app: &mut App) -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == "task_board.page").then_some(entity))
            .ok_or_else(|| "page".into())
    }
    let (mut app, _commands, _outbox) = extra_fixture(panel())?;
    crate::bevy_shell::game_ui::dialog::install_scroll_memory(&mut app);
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Shop)))?;
    let shop = page(&mut app)?;
    app.world_mut()
        .entity_mut(shop)
        .insert(bevy::ui::ScrollPosition(Vec2::new(0., 120.)));
    for (tab, expected) in [(Tab::Weekly, 0.), (Tab::Shop, 120.)] {
        extra_click(
            &mut app,
            |kind| matches!(kind, Kind::Tab(shown) if *shown == tab),
        )?;
        let page = page(&mut app)?;
        let at = app
            .world()
            .get::<bevy::ui::ScrollPosition>(page)
            .map_or(0., |at| at.0.y);
        assert_eq!(at, expected);
    }
    Ok(())
}

#[test]
fn a_question_does_not_resize_the_page_of_the_board() -> TestResult {
    use crate::bevy_shell::game_ui::task_board::Answer;
    let row = |app: &mut App| {
        let world = app.world_mut();
        (world.query_filtered::<&Node, With<Answer>>())
            .iter(world)
            .map(|node| node.min_height)
            .collect::<Vec<_>>()
    };
    let mut value = panel();
    value.fights.reply = Some(fights(None));
    value.fights.received_at = Some(std::time::Instant::now());
    let (mut app, _commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Soulseals)))?;
    assert_eq!(row(&mut app), [px(14.)]);
    value.open = true;
    value.pending = true;
    value.fights.feedback = oteryn_client_ui::tr!("Waiting for the server").into();
    outbox.bevy_task_board_fixture(value);
    app.update();
    assert_eq!(row(&mut app), [px(14.)]);
    let waiting = oteryn_client_ui::tr!("Waiting for the server");
    let told = texts(&mut app)
        .iter()
        .filter(|text| *text == waiting)
        .count();
    assert_eq!(told, 1, "only the row of the answer says it");
    Ok(())
}

#[test]
fn an_answer_keeps_the_board_and_an_equal_one_its_buttons() -> TestResult {
    fn named(app: &mut App, wanted: &str) -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == wanted).then_some(entity))
            .ok_or_else(|| wanted.into())
    }
    fn refresh(app: &mut App) -> Result<(Entity, bool), Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Action, Has<bevy::ui::InteractionDisabled>)>()
            .iter(app.world())
            .find_map(|(entity, action, stopped)| {
                matches!(action.kind, Kind::Refresh).then_some((entity, stopped))
            })
            .ok_or_else(|| "refresh".into())
    }
    let mut value = panel();
    value.open = true;
    value.pending = false;
    let (mut app, _commands, outbox) = extra_fixture(value.clone())?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Shop)))?;
    let overlay = named(&mut app, "task_board.overlay")?;
    let window = named(&mut app, "task_board.window")?;
    let (button, stopped) = refresh(&mut app)?;
    assert!(!stopped);

    let waiting = oteryn_client_ui::tr!("Waiting for the server");
    for pending in [true, false] {
        value.pending = pending;
        outbox.bevy_task_board_fixture(value.clone());
        app.update();
        assert_eq!(refresh(&mut app)?, (button, pending));
        assert_eq!(texts(&mut app).iter().any(|text| text == waiting), pending);
    }

    value.weekly.as_mut().ok_or("reply")?.points = 4321;
    outbox.bevy_task_board_fixture(value);
    app.update();
    assert!(texts(&mut app).iter().any(|text| text.contains("4,321")));
    assert_ne!(refresh(&mut app)?.0, button);
    assert_eq!(named(&mut app, "task_board.overlay")?, overlay);
    assert_eq!(named(&mut app, "task_board.window")?, window);
    Ok(())
}
