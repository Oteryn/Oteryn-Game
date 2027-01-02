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
            bank_gold: 102,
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
    act(&mut app, Kind::Intent(Intent::NextPage))?;
    assert_eq!(command(&mut commands)?.page, 1);
    reply(&outbox, 4, vec![row()]);
    app.update();
    assert_eq!(panel(&app)?.page, 1);
    click(&mut app, "market.tab.browse")?;
    book_page_zero(&mut commands)
}

#[test]
fn market_from_history_asks_for_the_open_item_book() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    click(&mut app, "market.tab.history")?;
    command(&mut commands)?;
    reply(&outbox, 4, vec![row()]);
    app.update();
    assert!(
        find(&mut app, "market.tab.details").is_err(),
        "the pages of the own offers have no Details button"
    );
    click(&mut app, "market.tab.browse")?;
    book_page_zero(&mut commands)
}

#[test]
fn a_funds_reply_keeps_the_selected_offer_and_limits_the_quantity() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    click(&mut app, "market.offer.select.0")?;
    edit(&mut app, "market.offer.quantity", "3")?;
    funds(&mut app, &mut commands, &outbox)?;
    app.update();
    // The bank holds 102 gold: one piece of the three at 100 gold each is affordable.
    assert_eq!(app.world().resource::<State>().offers[0], Some(row().offer));
    click(&mut app, "market.offer.accept")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (request.action, request.offer, request.amount),
        (8, row().offer, 1)
    );
    Ok(())
}

#[test]
fn selection_follows_the_same_offer_and_falls_back_to_the_first_row() -> TestResult {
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
    for (rows, expected, price) in [
        (vec![other.clone(), row()], 1, 100),
        (vec![row()], 0, 100),
        (vec![repriced], 0, 101),
        (vec![row()], 0, 100),
    ] {
        act(&mut app, Kind::Intent(Intent::Refresh))?;
        command(&mut commands)?;
        reply(&outbox, 3, rows);
        app.update();
        app.update();
        let state = app.world().resource::<State>();
        let panel = state.seen.as_ref().ok_or("panel")?;
        let (index, chosen) = state.chosen(panel, 0).ok_or("chosen offer")?;
        assert_eq!(
            (index, chosen.offer, chosen.price),
            (expected, row().offer, price)
        );
    }
    click(&mut app, "market.offer.select.0")?;
    act(&mut app, Kind::Intent(Intent::Refresh))?;
    command(&mut commands)?;
    reply(&outbox, 3, vec![other.clone()]);
    app.update();
    // Without the chosen offer the first row of the table is chosen, as when the page opens.
    assert_eq!(app.world().resource::<State>().offers[0], Some(other.offer));
    Ok(())
}

#[test]
fn a_filter_the_server_cannot_read_is_not_sent() -> TestResult {
    let (mut app, mut commands, _, _) = setup()?;
    let before = panel(&app)?;
    act(&mut app, Kind::Class(99))?;
    assert!(commands.try_recv().is_err());
    assert_eq!(panel(&app)?, before);
    Ok(())
}

#[test]
fn a_confirmed_trade_drops_the_old_gold_balance() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![row()])?;
    funds(&mut app, &mut commands, &outbox)?;
    assert_eq!(panel(&app)?.funds, Some((19, 102)));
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

#[test]
fn an_offer_never_costs_more_than_the_bank_holds_with_its_fee() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    open_book(&mut app, &mut commands, &outbox, root, vec![])?;
    funds(&mut app, &mut commands, &outbox)?;
    app.update();
    click(&mut app, "market.create.buy")?;
    edit(&mut app, "market.create.amount", "1")?;
    // 100 gold and the fee of 20 are more than the 102 in the bank; the carried 19 do not count.
    edit(&mut app, "market.create.price", "100")?;
    click(&mut app, "market.create.confirm")?;
    assert!(commands.try_recv().is_err());
    let hint = find(&mut app, "market.create.hint")?;
    assert_eq!(
        app.world().get::<Text>(hint).ok_or("hint")?.0,
        "The gold in your bank does not cover this offer and its fee."
    );
    edit(&mut app, "market.create.price", "41")?;
    edit(&mut app, "market.create.amount", "3")?;
    click(&mut app, "market.create.confirm")?;
    assert!(commands.try_recv().is_err());
    edit(&mut app, "market.create.amount", "2")?;
    click(&mut app, "market.create.confirm")?;
    let request = command(&mut commands)?;
    assert_eq!((request.action, request.amount, request.price), (5, 2, 41));
    Ok(())
}

#[test]
fn a_later_click_on_my_offers_is_not_undone_by_an_item_chosen_before() -> TestResult {
    let (mut app, _commands, _outbox, _) = setup()?;
    app.world_mut().resource_mut::<State>().next = Some(42);
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .market_query(MarketQuery::Catalogue {
            filter: Default::default(),
            page: 0,
        });
    app.update();
    click(&mut app, "market.tab.own")?;
    let state = app.world().resource::<State>();
    assert_eq!(state.next, None);
    assert!(state.queued.is_some());
    Ok(())
}

#[test]
fn a_press_on_an_offer_counts_only_in_the_order_on_the_screen() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let mut cheap = row();
    cheap.offer[0] = 9;
    cheap.price = 90;
    open_book(
        &mut app,
        &mut commands,
        &outbox,
        root,
        vec![row(), cheap.clone()],
    )?;
    click(&mut app, "market.offer.select.0")?;
    assert_eq!(app.world().resource::<State>().offers[0], Some(row().offer));
    // Sorted by price (column 2) the cheap offer comes first, but no frame has drawn it so yet.
    app.world_mut().resource_mut::<State>().sort_by(0, 2);
    choose_row(&mut app, "market.offers.sell", 0)?;
    assert_eq!(app.world().resource::<State>().offers[0], Some(row().offer));
    app.update();
    choose_row(&mut app, "market.offers.sell", 0)?;
    assert_eq!(app.world().resource::<State>().offers[0], Some(cheap.offer));
    Ok(())
}

#[test]
fn an_open_market_reads_the_catalogue_again_after_a_change_of_scope() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    app.update();
    while commands.try_recv().is_ok() {}
    {
        let host = app.world().non_send::<HostOwner>();
        let link = &host.play.as_ref().ok_or("play")?.link;
        crate::play::feature_0007_chat::protocol::chat_handoff_fixture(link);
    }
    app.update();
    assert!(panel(&app)?.open, "the window stays open");
    assert!(panel(&app)?.details.items.is_empty());
    assert!(
        commands.try_recv().is_err(),
        "the new scope has no market yet"
    );
    outbox.bevy_market_initialize(true);
    app.update();
    assert_eq!(
        wire::decode_query(&feature(&mut commands)?.payload).map_err(|_| "query")?,
        wire::Query::Catalogue {
            filter: Filter::default(),
            page: 0
        }
    );
    Ok(())
}
