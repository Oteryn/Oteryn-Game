use super::*;

#[test]
fn market_r58g_pending_one_unit_sale_reopen_replaces_filled_order() -> TestResult {
    pending_sale_reopen(2, 1)
}

#[test]
fn market_r58g_pending_five_unit_sale_reopen_replaces_filled_order() -> TestResult {
    pending_sale_reopen(6, 5)
}

fn pending_sale_reopen(units: u64, amount: u32) -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    let catalogue = catalogue_with_stock(units)?;
    let (mut app, mut commands, outbox, root) = setup_with_catalogue(&catalogue)?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![market::MarketRow {
                side: 1,
                amount,
                ..row()
            }],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    app.update();
    click(&mut app, "market.offer.select.0")?;
    edit(&mut app, "market.offer.quantity", &amount.to_string())?;
    click(&mut app, "market.offer.accept")?;
    let sale = command(&mut commands)?;
    assert_eq!(
        (sale.action, sale.offer, sale.amount),
        (8, row().offer, amount)
    );
    // The Accept handler queues in PostUpdate. Present the pending snapshot so
    // Close is delivered through the current native control.
    app.update();
    close_market(&mut app, root)?;
    assert!(open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        Control::Market
    ));
    app.update();
    assert_sale_controls_disabled(&mut app)?;
    outbox
        .bevy_execute_market_trade(&oteryn_client_ui::market::MarketCommand(sale))
        .map_err(|error| error.to_string())?;
    app.update();
    for _ in 0..2 {
        if commands.is_empty() {
            break;
        }
        let query = feature(&mut commands)?;
        assert!(matches!(
            wire::decode_query(&query.payload),
            Ok(MarketQuery::Catalogue { .. })
        ));
        outbox.bevy_market_reply(&query, &result(&catalogue_with_stock(1)?)?);
        app.update();
    }
    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    let next = command(&mut commands)?;
    assert_ne!(
        next.offer, sale.offer,
        "reopen kept the filled order actionable"
    );
    assert_eq!((next.action, next.amount), (8, 1));
    Ok(())
}

#[test]
fn market_r58g_fresh_zero_on_my_offers_blocks_sale_and_create() -> TestResult {
    let (mut app, mut commands, outbox, root) = buy_order_book(1)?;
    click(&mut app, "market.tab.own")?;
    assert_eq!(command(&mut commands)?.action, 3);
    reply(&outbox, 3, vec![]);
    app.update();
    assert!(live_market(&app)?.0.market_query(MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0
    }));
    let query = feature(&mut commands)?;
    outbox.bevy_market_reply(&query, &result(&catalogue_with_stock(0)?)?);
    app.update();
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    buy_order_reply(&outbox, &book)?;
    app.update();
    assert_zero_stock_blocks_sale(&mut app, &mut commands)?;
    assert_zero_stock_blocks_create(&mut app, &mut commands)
}

#[test]
fn market_r58g_fresh_zero_row_cannot_create_sell_listing() -> TestResult {
    let (mut app, mut commands, _, _) = buy_order_book(0)?;
    assert_zero_stock_blocks_create(&mut app, &mut commands)
}

fn assert_zero_stock_blocks_create(app: &mut App, commands: &mut CommandsReceiver) -> TestResult {
    click(app, "market.create.sell")?;
    edit(app, "market.create.amount", "1")?;
    edit(app, "market.create.price", "100")?;
    click(app, "market.create.confirm")?;
    assert!(
        commands.try_recv().is_err(),
        "zero-stock listing reached the session"
    );
    let confirm = find(app, "market.create.confirm")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(confirm)
            .is_some()
    );
    Ok(())
}

fn assert_sale_controls_disabled(app: &mut App) -> TestResult {
    let accept = accept_button(app)?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(accept)
            .is_some()
    );
    click(app, "market.offer.accept")?;
    Ok(())
}

fn catalogue_with_stock(units: u64) -> Result<wire::Reply, Box<dyn std::error::Error>> {
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = units;
    Ok(catalogue)
}

#[test]
fn market_r58g_toolbar_restock_with_off_page_reply_requires_stock() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    let (mut app, mut commands, outbox, root) = buy_order_book(0)?;
    close_market(&mut app, root)?;
    depot_move(&app, &mut commands, &outbox, false)?;
    assert!(open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        Control::Market
    ));
    app.update();
    let query = feature(&mut commands)?;
    assert_sale_controls_disabled(&mut app)?;
    outbox.bevy_market_reply(&query, &result(&other_blade_catalogue())?);
    app.update();
    resolve_omitted_stock(&mut app, &mut commands, &outbox, 1)?;
    assert_buy_order_sale(&mut app, &mut commands, 1)
}

pub(super) fn resolve_omitted_stock(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    units: u64,
) -> TestResult {
    assert_sale_controls_disabled(app)?;
    let stock = feature(commands)?;
    assert!(matches!(
        wire::decode_query(&stock.payload),
        Ok(MarketQuery::Catalogue { .. })
    ));
    outbox.bevy_market_reply(&stock, &result(&catalogue_with_stock(units)?)?);
    app.update();
    assert_depot_count(
        app,
        oteryn_client_ui::market::details::DepotCount::Known(u32::try_from(units)?),
    )?;
    Ok(())
}

#[test]
fn market_depot_count_r58e_r58g_depot_and_name_search_requires_stock() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, _) = setup_with_catalogue(&other_blade_catalogue())?;
    let query = MarketQuery::Book {
        definition: 42,
        page: 0,
    };
    assert!(live_market(&app)?.0.market_query(query));
    let book = feature(&mut commands)?;
    buy_order_reply(&outbox, &book)?;
    app.update();
    assert_depot_count(&app, DepotCount::Unknown)?;

    // A lookup can already be pending when the off-page book first opens.
    if !commands.is_empty() {
        let stock = feature(&mut commands)?;
        outbox.bevy_market_reply(&stock, &result(&wire::Reply::Refused { code: 15 })?);
        app.update();
    }
    assert!(live_market(&app)?.0.market_query(MarketQuery::Catalogue {
        filter: Filter {
            search: "Other blade".into(),
            depot_only: true,
            ..default()
        },
        page: 0
    }));
    app.update();
    let query = feature(&mut commands)?;
    assert!(
        matches!(wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter.depot_only && filter.search == "Other blade")
    );
    outbox.bevy_market_reply(
        &query,
        &result(&wire::Reply::Catalogue {
            items: vec![],
            categories: vec![],
            page: 0,
            has_next: false,
        })?,
    );
    app.update();
    assert_depot_count(&app, DepotCount::Unknown)?;
    resolve_omitted_stock(&mut app, &mut commands, &outbox, 6)?;
    assert_buy_order_sale(&mut app, &mut commands, 10)?;
    reply(&outbox, 8, vec![]);
    assert_depot_count(&app, DepotCount::Known(1))
}

#[test]
fn market_depot_count_r58e_r58g_search_close_deposit_task_board_requires_stock() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(0)?;
    search_for(&mut app, "Other blade")?;
    let search = feature(&mut commands)?;
    outbox.bevy_market_reply(&search, &result(&other_blade_catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;
    close_market(&mut app, root)?;
    depot_move(&app, &mut commands, &outbox, false)?;

    crate::bevy_shell::game_ui::task_board::click_delivery_market_fixture(&mut app, &outbox)?;
    let book = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&book.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Book {
            definition: 42,
            page: 0
        }
    );
    buy_order_reply(&outbox, &book)?;
    app.update();
    let panel = live_market(&app)?.1;
    assert!(panel.open);
    // The opened window starts with the whole catalogue: the searched page went.
    assert!(panel.details.items.is_empty());
    assert_depot_count(&app, DepotCount::Unknown)?;
    let query = feature(&mut commands)?;
    assert!(matches!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter == Filter::default()
    ));
    outbox.bevy_market_reply(&query, &result(&other_blade_catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Unknown)?;
    resolve_omitted_stock(&mut app, &mut commands, &outbox, 1)?;
    assert_buy_order_sale(&mut app, &mut commands, 1)
}
