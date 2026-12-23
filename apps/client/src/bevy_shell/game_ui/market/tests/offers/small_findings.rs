use super::*;
use oteryn_client_ui::market::Intent;

fn panel(app: &App) -> Result<MarketPanel, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .market_panel())
}
fn press(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
        .ok_or("action button")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn open_book(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    root: Entity,
    rows: Vec<market::MarketRow>,
) -> TestResult {
    let item = button(app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows,
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
        })?,
    );
    app.update();
    Ok(())
}
fn book_page_zero(commands: &mut CommandsReceiver) -> TestResult {
    assert_eq!(
        wire::decode_query(&feature(commands)?.payload).map_err(|_| "query")?,
        wire::Query::Book {
            definition: 42,
            page: 0
        }
    );
    Ok(())
}
fn funds(app: &mut App, commands: &mut CommandsReceiver, outbox: &Outbox) -> TestResult {
    use oteryn_client_runtime::npc_shop::resources;
    outbox.bevy_market_resources_selected();
    click(app, "market.funds")?;
    feature(commands)?;
    outbox.market_funds_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: resources::encode_reply(&resources::ResourceBalances {
            carried_gold: 19,
            bank_gold: 83,
            ..default()
        }),
    });
    app.update();
    Ok(())
}

#[test]
fn current_offers_from_a_later_history_page_opens_book_page_zero() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    click(&mut app, "market.tab.history")?;
    command(&mut commands)?;
    reply(&outbox, 4, vec![row()]);
    app.update();
    press(&mut app, |kind| {
        matches!(kind, Kind::Intent(Intent::NextPage))
    })?;
    assert_eq!(command(&mut commands)?.page, 1);
    reply(&outbox, 4, vec![row()]);
    app.update();
    assert_eq!(panel(&app)?.page, 1);
    press(&mut app, |kind| matches!(kind, Kind::Book(0)))?;
    book_page_zero(&mut commands)
}

#[test]
fn details_from_history_asks_for_the_open_item_book() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    click(&mut app, "market.tab.history")?;
    command(&mut commands)?;
    reply(&outbox, 4, vec![row()]);
    app.update();
    press(&mut app, |kind| matches!(kind, Kind::Statistics))?;
    book_page_zero(&mut commands)
}

#[test]
fn a_funds_reply_keeps_the_selected_offer_and_typed_quantity() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    click(&mut app, "market.offer.select.0")?;
    edit(&mut app, "market.offer.quantity", "3")?;
    funds(&mut app, &mut commands, &outbox)?;
    app.update();
    assert_eq!(app.world().resource::<State>().offer, Some(0));
    click(&mut app, "market.offer.accept")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (request.action, request.offer, request.amount),
        (8, row().offer, 3)
    );
    Ok(())
}

#[test]
fn selection_follows_the_same_offer_and_never_a_changed_or_other_one() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    click(&mut app, "market.tab.own")?;
    command(&mut commands)?;
    reply(&outbox, 3, vec![row()]);
    app.update();
    click(&mut app, "market.offer.select.0")?;
    let mut other = row();
    other.offer[0] = 9;
    let mut repriced = row();
    repriced.price = 101;
    for (rows, expected) in [
        (vec![other.clone(), row()], Some(1)),
        (vec![row()], Some(0)),
        (vec![repriced], None),
        (vec![row()], None),
    ] {
        press(&mut app, |kind| {
            matches!(kind, Kind::Intent(Intent::Refresh))
        })?;
        command(&mut commands)?;
        reply(&outbox, 3, rows);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<State>().offer, expected);
    }
    click(&mut app, "market.offer.select.0")?;
    press(&mut app, |kind| {
        matches!(kind, Kind::Intent(Intent::Refresh))
    })?;
    command(&mut commands)?;
    reply(&outbox, 3, vec![other]);
    app.update();
    assert_eq!(app.world().resource::<State>().offer, None);
    Ok(())
}

#[test]
fn apply_filters_reports_values_it_cannot_send() -> TestResult {
    for (field, value) in [
        ("market.filter.vocation", "bad"),
        ("market.filter.minimum", "x"),
        ("market.filter.vocation", "7"),
    ] {
        let (mut app, mut commands, _, _) = setup()?;
        edit(&mut app, field, value)?;
        click(&mut app, "market.filter.apply")?;
        assert!(commands.try_recv().is_err());
        assert!(panel(&app)?.details.feedback.is_some(), "{field}={value}");
    }
    Ok(())
}

#[test]
fn a_confirmed_trade_drops_the_old_gold_balance() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    funds(&mut app, &mut commands, &outbox)?;
    assert_eq!(panel(&app)?.funds, Some((19, 83)));
    app.update();
    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    command(&mut commands)?;
    reply(&outbox, 8, vec![]);
    app.update();
    assert_eq!(panel(&app)?.funds, None);
    Ok(())
}

#[test]
fn my_vocation_survives_a_market_read_pending_when_character_data_arrives() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_cyclopedia_initialize(true, true, false);
    click(&mut app, "market.filter.my_vocation")?;
    assert_eq!(feature(&mut commands)?.capability, 199);
    let filter = panel(&app)?.details.filter;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_query(MarketQuery::Catalogue { filter, page: 0 })
    );
    let read = feature(&mut commands)?;
    app.update();
    let payload = TabView::GeneralStats(GeneralStats {
        level: 42,
        experience: 987654,
        magic_level: 9,
        skills: [11; 7],
        stamina_minutes: 125,
        offline_training_minutes: 60,
        last_vitals: None,
    })
    .encode_extended(&TabExtension {
        vocation_id: Some(7),
        deaths: None,
    })
    .map_err(|_| "encode")?;
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
    app.update();
    app.update();
    assert!(commands.try_recv().is_err());
    outbox.bevy_market_reply(&read, &result(&catalogue())?);
    app.update();
    app.update();
    let query = wire::decode_query(&feature(&mut commands)?.payload).map_err(|_| "query")?;
    assert_eq!(
        query,
        wire::Query::Catalogue {
            filter: Filter {
                vocation: Some(2),
                ..default()
            },
            page: 0
        }
    );
    Ok(())
}

#[test]
fn a_failed_hand_lookup_is_not_a_verdict_and_retries_on_the_next_filter_use() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_selected(true);
    click(&mut app, "market.filter.two_handed")?;
    let lookup = feature(&mut commands)?;
    outbox.trade_inspection_result(
        &lookup,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: vec![],
        },
    );
    app.update();
    app.update();
    assert!(commands.try_recv().is_err(), "no resend every frame");
    assert!(panel(&app)?.hand_positions.is_empty());
    click(&mut app, "market.filter.two_handed")?;
    click(&mut app, "market.filter.two_handed")?;
    app.update();
    assert_eq!(feature(&mut commands)?.payload, lookup.payload);
    Ok(())
}
