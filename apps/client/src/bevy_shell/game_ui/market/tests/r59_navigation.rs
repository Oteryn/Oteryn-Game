use super::*;

pub(super) fn projected(app: &mut App) {
    app.world_mut().non_send_mut::<HostOwner>().phase = crate::bevy_shell::owner::Phase::Playing;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    super::super::offers::install(app);
    super::super::purchase::install(app);
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
}

pub(super) fn link(app: &App) -> Result<&crate::play::PlayLink, &'static str> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or("play")
}

pub(super) fn click(app: &mut App, matches: impl Fn(Kind) -> bool) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches(action.kind).then_some(entity))
        .ok_or("market action")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

pub(super) fn query(command: &FeatureCommand) -> Result<MarketQuery, Box<dyn std::error::Error>> {
    wire::decode_query(&command.payload).map_err(|error| format!("{error:?}").into())
}

pub(super) fn book(rows: Vec<oteryn_client_runtime::market::market::MarketRow>) -> wire::Reply {
    wire::Reply::Book {
        definition: 42,
        page: 0,
        rows,
        has_next: false,
        statistics: wire::Statistics {
            definition: 42,
            as_of_us: 2592000000000,
            ..default()
        },
    }
}

#[test]
fn market_off_page_ware_keeps_details_and_book_navigation() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    click(&mut app, |kind| matches!(kind, Kind::Item(0)))?;
    outbox.bevy_market_reply(&feature(&mut commands)?, &result(&book(vec![]))?);
    app.update();
    let search = app
        .world_mut()
        .query_filtered::<Entity, With<Search>>()
        .iter(app.world())
        .next()
        .ok_or("search field")?;
    app.world_mut()
        .entity_mut(search)
        .insert(EditableText::new("43"));
    click(&mut app, |kind| matches!(kind, Kind::Search))?;
    let wire::Reply::Catalogue {
        mut items,
        categories,
        ..
    } = catalogue()
    else {
        return Err("catalogue fixture".into());
    };
    items[0].definition = 43;
    items[0].name = "Other blade".into();
    outbox.bevy_market_reply(
        &feature(&mut commands)?,
        &result(&wire::Reply::Catalogue {
            items,
            categories,
            page: 0,
            has_next: false,
        })?,
    );
    app.update();

    click(&mut app, |kind| matches!(kind, Kind::Statistics))?;
    let stats = feature(&mut commands);
    assert!(
        stats.is_ok(),
        "Details must query the retained off-page ware"
    );
    let stats = stats?;
    assert_eq!(query(&stats)?, MarketQuery::Statistics { definition: 42 });
    outbox.bevy_market_reply(
        &stats,
        &result(&wire::Reply::Statistics(wire::Statistics {
            definition: 42,
            as_of_us: 2592000000000,
            ..default()
        }))?,
    );
    app.update();

    personal_navigation(&mut app, &mut commands, &outbox)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Test blade")
    );
    Ok(())
}

#[test]
fn market_stash_book_without_a_ware_keeps_navigation() -> TestResult {
    shortcut_navigation(false)
}

#[test]
fn market_task_board_book_without_a_ware_keeps_navigation() -> TestResult {
    shortcut_navigation(true)
}

fn shortcut_navigation(task_board: bool) -> TestResult {
    let empty = wire::Reply::Catalogue {
        items: vec![],
        categories: vec![],
        page: 0,
        has_next: false,
    };
    let (mut app, mut commands, outbox, _) = app_with_catalogue(&empty)?;
    projected(&mut app);
    if task_board {
        outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
            open: true,
            open_weekly: true,
            ..default()
        });
        assert!(link(&app)?.market_open_book(42));
    } else {
        assert!(link(&app)?.market_open_stash_book(42));
    }
    outbox.bevy_market_reply(&feature(&mut commands)?, &result(&book(vec![]))?);
    if task_board {
        assert!(link(&app)?.market_finish_open_book(true));
    }
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Statistics))?;
    let statistics = feature(&mut commands);
    assert!(
        statistics.is_ok(),
        "Details must work for an unnamed shortcut book"
    );
    let statistics = statistics?;
    assert_eq!(
        query(&statistics)?,
        MarketQuery::Statistics { definition: 42 }
    );
    outbox.bevy_market_reply(
        &statistics,
        &result(&wire::Reply::Statistics(wire::Statistics {
            definition: 42,
            as_of_us: 2592000000000,
            ..default()
        }))?,
    );
    app.update();

    personal_navigation(&mut app, &mut commands, &outbox)
}

fn personal_navigation(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
) -> TestResult {
    use oteryn_client_runtime::market::{MarketResponse, market::MarketReply};

    for (intent, action, current) in [(Intent::OwnOffers, 3, true), (Intent::History, 4, false)] {
        click(
            app,
            |kind| matches!(kind, Kind::Intent(value) if value == intent),
        )?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == action)
        );
        outbox.bevy_market_response(&MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(MarketReply {
                action,
                code: 1,
                offer: [0; 16],
                rows: vec![],
            }),
        });
        app.update();
        click(app, |kind| {
            if current {
                matches!(kind, Kind::Book(0))
            } else {
                matches!(kind, Kind::Browse)
            }
        })?;
        let command = feature(commands)?;
        assert_eq!(
            query(&command)?,
            MarketQuery::Book {
                definition: 42,
                page: 0
            }
        );
        outbox.bevy_market_reply(&command, &result(&book(vec![]))?);
        app.update();
    }
    Ok(())
}
