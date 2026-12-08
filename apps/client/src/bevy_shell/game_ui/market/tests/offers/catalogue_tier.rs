use super::*;

#[test]
fn market_catalogue_applies_exact_tier_independently_of_class() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.market_catalogue_presentation_initialize(true);
    app.update();
    edit(&mut app, "market.filter.tier", "1")?;
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    assert_eq!(command.capability, 63);
    assert_eq!(command.kind, 6126);
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: Filter {
                forge_tier: Some(1),
                ..Filter::default()
            },
            page: 0,
        }
    );
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Catalogue {
            items: vec![],
            categories: vec!["Swords".into()],
            page: 0,
            has_next: false,
        })?,
    );
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "No items match these catalogue filters")
    );
    Ok(())
}

#[test]
fn market_catalogue_tier_displays_specific_refusals() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.market_catalogue_presentation_initialize(true);
    app.update();
    edit(&mut app, "market.filter.tier", "256")?;
    click(&mut app, "market.filter.apply")?;
    assert!(commands.try_recv().is_err());
    app.update();
    assert_market_text(
        &mut app,
        "Enter a forge tier from 0 to 255 or leave it blank.",
    );
    edit(&mut app, "market.filter.tier", "0")?;
    edit(&mut app, "market.filter.forge", "3")?;
    for (code, text) in [
        (2, "Market refused: insufficient funds"),
        (3, "Market refused: insufficient items"),
        (4, "Market refused: inbox full"),
        (5, "Market refused: offer limit reached"),
        (6, "Market refused: offer is no longer available"),
        (7, "Market refused: this is your offer"),
        (8, "Market refused: touched-item limit reached"),
        (
            9,
            "Tier-filtered catalogue unavailable. Close any active trade and try again.",
        ),
        (10, "Market refused: balance limit reached"),
        (11, "Market refused: no depot locker"),
        (12, "Market refused: Premium required"),
        (13, "Market refused: junior account"),
        (14, "Market refused: item is not marketable"),
        (15, "Market refused: order book busy"),
    ] {
        click(&mut app, "market.filter.apply")?;
        let command = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
            wire::Query::Catalogue {
                filter: Filter {
                    forge_tier: Some(0),
                    forge_class: Some(3),
                    ..Filter::default()
                },
                page: 0,
            }
        );
        outbox.bevy_market_reply(&command, &result(&wire::Reply::Refused { code })?);
        app.update();
        assert_market_text(&mut app, text);
    }
    edit(&mut app, "market.filter.tier", "")?;
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: Filter {
                forge_class: Some(3),
                ..Filter::default()
            },
            page: 0,
        }
    );
    Ok(())
}

fn assert_market_text(app: &mut App, expected: &str) {
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == expected),
        "missing Market text: {expected}"
    );
}

#[test]
fn market_catalogue_tier_busy_hides_unfiltered_page() -> TestResult {
    assert_tier_refusal(15, "Market refused: order book busy")
}

#[test]
fn market_catalogue_tier_trade_refusal_hides_unfiltered_page() -> TestResult {
    assert_tier_refusal(
        9,
        "Tier-filtered catalogue unavailable. Close any active trade and try again.",
    )
}

fn assert_tier_refusal(code: u8, feedback: &str) -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    let next = |app: &mut App| -> TestResult {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| {
                matches!(action.kind, Kind::Catalogue(1)).then_some(entity)
            })
            .ok_or("next catalogue button")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    outbox.market_catalogue_presentation_initialize(true);
    app.update();
    next(&mut app)?;
    let command = feature(&mut commands)?;
    let wire::Reply::Catalogue {
        mut items,
        categories,
        ..
    } = catalogue()
    else {
        return Err("expected fixture catalogue".into());
    };
    items[0].name = "Tier one blade".into();
    items[0].forge_class = Some(3);
    let mut other = items[0].clone();
    other.definition = 43;
    other.name = "Tier two blade".into();
    items.push(other);
    outbox.bevy_market_reply(
        &command,
        &result(&wire::Reply::Catalogue {
            items,
            categories,
            page: 1,
            has_next: true,
        })?,
    );
    app.update();
    assert_market_text(&mut app, "Tier one blade");
    assert_market_text(&mut app, "Tier two blade");
    assert_market_text(&mut app, "Catalogue page 2");
    edit(&mut app, "market.filter.tier", "1")?;
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: Filter {
                forge_tier: Some(1),
                ..Filter::default()
            },
            page: 0,
        }
    );
    // Apply queues the query in PostUpdate. Render it before delivering the reply.
    app.update();
    let pending = unconfirmed_tier_page(&mut app)?;
    outbox.bevy_market_reply(&command, &result(&wire::Reply::Refused { code })?);
    app.update();
    let refused = unconfirmed_tier_page(&mut app)?;
    assert_market_text(&mut app, feedback);
    next(&mut app)?;
    assert!(
        pending && refused && commands.try_recv().is_err(),
        "old catalogue kept under tier 1 (pending consistent: {pending}, refusal consistent: {refused})"
    );
    Ok(())
}

fn unconfirmed_tier_page(app: &mut App) -> Result<bool, Box<dyn std::error::Error>> {
    let tier = find(app, "market.filter.tier")?;
    let tier_one = app
        .world()
        .get::<EditableText>(tier)
        .ok_or("tier selector")?
        .value()
        == "1";
    let details = &app
        .world()
        .resource::<State>()
        .seen
        .as_ref()
        .ok_or("market panel")?
        .details;
    let empty_first_page = details.items.is_empty()
        && details.categories.is_empty()
        && details.page == 0
        && !details.has_next;
    let stale_button = app
        .world_mut()
        .query::<&Action>()
        .iter(app.world())
        .any(|action| matches!(action.kind, Kind::Item(_) | Kind::Category(1..)));
    Ok(tier_one && empty_first_page && !stale_button)
}

#[test]
fn market_buy_order_sale_without_catalogue_entry() -> TestResult {
    sell_without_catalogue_entry(false)
}

#[test]
fn market_task_board_buy_order_sale_without_catalogue_entry() -> TestResult {
    sell_without_catalogue_entry(true)
}

fn sell_without_catalogue_entry(shortcut: bool) -> TestResult {
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].definition = 43;
    let (mut app, mut commands, outbox, _) = setup_with_catalogue(&catalogue)?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let query = MarketQuery::Book {
        definition: 42,
        page: 0,
    };
    if shortcut {
        outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
            open: true,
            ..default()
        });
        assert!(link.market_open_book(42));
    } else {
        assert!(link.market_query(query.clone()));
    }
    let book = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&book.payload).map_err(|err| format!("{err:?}"))?,
        query
    );
    let order = market::MarketRow { side: 1, ..row() };
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![order.clone()],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    if shortcut {
        assert!(link.market_finish_open_book(true));
    }
    assert_eq!(link.market_panel().details.items[0].definition, 43);
    app.update();

    click(&mut app, "market.offer.select.0")?;
    edit(&mut app, "market.offer.quantity", "3")?;
    let accept = find(&mut app, "market.offer.accept")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(accept)
            .is_none(),
        "a buy order must remain actionable without a catalogue stock count"
    );
    click(&mut app, "market.offer.accept")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (request.action, request.offer, request.amount),
        (8, order.offer, 3)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn market_refused_filter_disables_unconfirmed_buy_order() -> TestResult {
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = 0;
    let (mut app, mut commands, outbox, root) = setup_with_catalogue(&catalogue)?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![market::MarketRow { side: 1, ..row() }],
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
    let accept = find(&mut app, "market.offer.accept")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(accept)
            .is_some()
    );

    edit(&mut app, "market.filter.minimum", "10")?;
    click(&mut app, "market.filter.apply")?;
    let filter = feature(&mut commands)?;
    assert!(matches!(
        wire::decode_query(&filter.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter.minimum_level == Some(10)
    ));
    outbox.bevy_market_reply(&filter, &result(&wire::Reply::Refused { code: 15 })?);
    app.update();
    let state = app.world().resource::<State>();
    let panel = state.seen.as_ref().ok_or("rendered market")?;
    assert!(panel.details.items.is_empty());
    assert!(panel.details.feedback.is_some());

    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    assert!(
        commands.try_recv().is_err(),
        "zero-stock sale reached the session"
    );
    let select = find(&mut app, "market.offer.select.0")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(select)
            .is_some()
    );
    Ok(())
}

fn buy_order_book(units: u64) -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = units;
    let (mut app, mut commands, outbox, root) = setup_with_catalogue(&catalogue)?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    buy_order_reply(&outbox, &book)?;
    app.update();
    Ok((app, commands, outbox, root))
}

fn buy_order_reply(outbox: &Outbox, book: &FeatureCommand) -> TestResult {
    outbox.bevy_market_reply(
        book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![market::MarketRow { side: 1, ..row() }],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    Ok(())
}

fn assert_zero_stock_blocks_sale(app: &mut App, commands: &mut CommandsReceiver) -> TestResult {
    click(app, "market.offer.select.0")?;
    click(app, "market.offer.accept")?;
    match commands.try_recv() {
        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {}
        Ok(PlayCommand::Market(sale)) => {
            return Err(format!("zero-stock order sent market action {}", sale.0.action).into());
        }
        _ => return Err("expected an empty command queue".into()),
    }
    for name in ["market.offer.select.0", "market.offer.accept"] {
        let entity = find(app, name)?;
        assert!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(entity)
                .is_some(),
            "{name}"
        );
    }
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.ends_with("In depot: 0"))
    );
    Ok(())
}

#[test]
fn market_search_without_open_item_keeps_known_zero() -> TestResult {
    let (mut app, mut commands, outbox, _) = buy_order_book(0)?;
    let search = app
        .world_mut()
        .query_filtered::<Entity, With<Search>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(search)
        .insert(EditableText::new("Other blade"));
    click(&mut app, "market.filter.apply")?;
    let query = feature(&mut commands)?;
    assert!(matches!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter.search == "Other blade"
    ));
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].definition = 43;
    items[0].name = "Other blade".into();
    outbox.bevy_market_reply(&query, &result(&catalogue)?);
    app.update();
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

#[test]
fn market_complete_empty_depot_catalogue_sets_known_zero() -> TestResult {
    let (mut app, mut commands, outbox, _) = buy_order_book(1)?;
    let depot = find(&mut app, "market.filter.depot")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: depot,
        value: true,
        is_final: true,
    });
    click(&mut app, "market.filter.apply")?;
    let query = feature(&mut commands)?;
    assert!(matches!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter.depot_only
    ));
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
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

#[test]
fn market_confirmed_sale_keeps_zero_through_book_refresh() -> TestResult {
    let (mut app, mut commands, outbox, _) = buy_order_book(1)?;
    edit(&mut app, "market.filter.minimum", "10")?;
    click(&mut app, "market.filter.apply")?;
    let filter = feature(&mut commands)?;
    outbox.bevy_market_reply(&filter, &result(&wire::Reply::Refused { code: 15 })?);
    app.update();

    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    let sale = command(&mut commands)?;
    assert_eq!((sale.action, sale.offer, sale.amount), (8, row().offer, 1));
    outbox
        .bevy_execute_market_trade(&oteryn_client_ui::market::MarketCommand(sale))
        .map_err(|error| error.to_string())?;
    app.update();
    let state = app.world().resource::<State>();
    let rows = &state.seen.as_ref().ok_or("rendered market")?.rows;
    assert_eq!(
        (rows[0].side, rows[0].offer[0]),
        (1, 1),
        "expected the refreshed buy order"
    );
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

fn live_market(
    app: &App,
) -> Result<(&crate::play::PlayLink, MarketPanel), Box<dyn std::error::Error>> {
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    Ok((link, link.market_panel()))
}

fn assert_depot_count(
    app: &App,
    expected: oteryn_client_ui::market::details::DepotCount,
) -> TestResult {
    assert_eq!(live_market(app)?.1.details.depot_count(42), expected);
    Ok(())
}

fn apply_depot_filter(app: &mut App) -> TestResult {
    let depot = find(app, "market.filter.depot")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: depot,
        value: true,
        is_final: true,
    });
    click(app, "market.filter.apply")
}

fn edit_search(app: &mut App, value: &str) -> TestResult {
    let search = app
        .world_mut()
        .query_filtered::<Entity, With<Search>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(search)
        .insert(EditableText::new(value));
    Ok(())
}

fn other_blade_catalogue() -> wire::Reply {
    wire::Reply::Catalogue {
        items: vec![Ware {
            definition: 43,
            name: "Other blade".into(),
            categories: vec!["Swords".into()],
            vocations: None,
            level: Some(30),
            forge_class: None,
            depot_units: 5,
            appearance: None,
        }],
        categories: vec!["Swords".into()],
        page: 0,
        has_next: false,
    }
}

fn assert_buy_order_sale(
    app: &mut App,
    commands: &mut CommandsReceiver,
    quantity: u32,
) -> TestResult {
    let panel = live_market(app)?.1;
    let order = panel.rows.first().ok_or("buy order")?;
    assert_eq!(order.side, 1);
    let select = find(app, "market.offer.select.0")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(select)
            .is_none()
    );
    click(app, "market.offer.select.0")?;
    edit(app, "market.offer.quantity", &quantity.to_string())?;
    let accept = find(app, "market.offer.accept")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(accept)
            .is_none()
    );
    click(app, "market.offer.accept")?;
    let sale = command(commands)?;
    assert_eq!(
        (sale.action, sale.offer, sale.amount),
        (8, order.offer, quantity.min(order.amount))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

fn close_market(app: &mut App, root: Entity) -> TestResult {
    let close = button(app, root, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(!live_market(app)?.1.open);
    Ok(())
}

fn depot_move(
    app: &App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    withdraw: bool,
) -> TestResult {
    use oteryn_session::{DepotAction, DepotOutcome, DepotReply};
    let handle = std::num::NonZeroU64::MIN;
    let definition = std::num::NonZeroU32::new(42).ok_or("definition")?;
    let mut items = oteryn_client_runtime::depot::Items::default();
    items.inventory.main_backpack = Some(oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: definition,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    });
    outbox.bevy_depot_initialize(true);
    outbox.bevy_depot_items(items);
    let entry = oteryn_protocol_oteryn::depot::DepotEntry {
        ordinal: 1,
        definition: definition.get(),
        count: 1,
    };
    let mut reply = DepotReply {
        outcome: DepotOutcome::Opened,
        town: Some(1),
        box_number: 1,
        page: 0,
        total: u32::from(withdraw),
        entries: withdraw.then_some(entry.clone()).into_iter().collect(),
    };
    outbox.bevy_depot_result(Some(reply.clone()));
    let (intent, expected) = if withdraw {
        (
            oteryn_client_ui::depot::Intent::Withdraw(0),
            DepotAction::Withdraw(entry.ordinal),
        )
    } else {
        (
            oteryn_client_ui::depot::Intent::Deposit(handle),
            DepotAction::Deposit(handle),
        )
    };
    live_market(app)?.0.depot_request(intent);
    let PlayCommand::Depot(request, None) = commands.try_recv()? else {
        return Err("expected a depot move".into());
    };
    assert_eq!(request.action, expected);
    reply.outcome = DepotOutcome::Moved;
    reply.total = u32::from(!withdraw);
    reply.entries = (!withdraw).then_some(entry).into_iter().collect();
    outbox.bevy_depot_result(Some(reply));
    Ok(())
}

#[test]
fn market_depot_count_r58f_same_row_reselect_keeps_sale_debit() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(1)?;
    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    let sale = command(&mut commands)?;
    assert_eq!((sale.action, sale.amount), (8, 1));
    outbox
        .bevy_execute_market_trade(&oteryn_client_ui::market::MarketCommand(sale))
        .map_err(|error| error.to_string())?;
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;

    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&book.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Book {
            definition: 42,
            page: 0,
        }
    );
    buy_order_reply(&outbox, &book)?;
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

#[test]
fn market_depot_count_r58f_toolbar_reopen_reads_stock_before_sale() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(0)?;
    assert_depot_count(&app, DepotCount::Known(0))?;
    close_market(&mut app, root)?;
    assert!(open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        Control::Market
    ));
    app.update();
    let query =
        feature(&mut commands).map_err(|err| format!("missing reopen stock read: {err}"))?;
    assert_eq!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue {
            filter: Filter::default(),
            page: 0,
        }
    );
    assert_depot_count(&app, DepotCount::Unknown)?;
    for name in ["market.offer.select.0", "market.offer.accept"] {
        let entity = find(&mut app, name)?;
        assert!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(entity)
                .is_some(),
            "{name}"
        );
        click(&mut app, name)?;
    }
    assert!(commands.try_recv().is_err());

    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = 0;
    outbox.bevy_market_reply(&query, &result(&catalogue)?);
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

#[test]
fn market_depot_count_r58f_complete_nonempty_depot_page_sets_zero() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, _) = buy_order_book(2)?;
    apply_depot_filter(&mut app)?;
    let query = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue {
            filter: Filter {
                depot_only: true,
                ..default()
            },
            page: 0
        }
    );
    outbox.bevy_market_reply(&query, &result(&other_blade_catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;
    assert_zero_stock_blocks_sale(&mut app, &mut commands)
}

#[test]
fn market_depot_count_r58e_depot_and_name_search_allows_sale() -> TestResult {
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

    edit_search(&mut app, "Other blade")?;
    apply_depot_filter(&mut app)?;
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
    assert_market_text(&mut app, "In depot: Unknown");
    assert_buy_order_sale(&mut app, &mut commands, 10)?;
    reply(&outbox, 8, vec![]);
    assert_depot_count(&app, DepotCount::Unknown)
}

#[test]
fn market_depot_count_r58e_confirmed_depot_moves_invalidate_open_book() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    for withdraw in [false, true] {
        let (mut app, mut commands, outbox, _) = buy_order_book(2)?;
        assert_depot_count(&app, DepotCount::Known(2))?;
        depot_move(&app, &mut commands, &outbox, withdraw)?;
        app.update();
        assert_depot_count(&app, DepotCount::Unknown)?;
        assert_market_text(&mut app, "In depot: Unknown");
    }
    Ok(())
}

#[test]
fn market_depot_count_r58e_search_close_deposit_task_board_reopen_allows_sale() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(0)?;
    edit_search(&mut app, "Other blade")?;
    click(&mut app, "market.filter.apply")?;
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
    assert_eq!(panel.details.items[0].definition, 43);
    assert_depot_count(&app, DepotCount::Unknown)?;
    let query = feature(&mut commands)?;
    assert!(matches!(
        wire::decode_query(&query.payload).map_err(|err| format!("{err:?}"))?,
        MarketQuery::Catalogue { filter, page: 0 } if filter.search == "Other blade"
    ));
    outbox.bevy_market_reply(&query, &result(&other_blade_catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Unknown)?;
    assert_market_text(&mut app, "In depot: Unknown");
    assert_buy_order_sale(&mut app, &mut commands, 1)
}

#[test]
fn market_depot_count_r58e_sale_close_deposit_toolbar_reloads_stock() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(1)?;
    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.accept")?;
    let sale = command(&mut commands)?;
    assert_eq!((sale.action, sale.amount), (8, 1));
    outbox
        .bevy_execute_market_trade(&oteryn_client_ui::market::MarketCommand(sale))
        .map_err(|error| error.to_string())?;
    app.update();
    assert_depot_count(&app, DepotCount::Known(0))?;
    close_market(&mut app, root)?;
    depot_move(&app, &mut commands, &outbox, false)?;

    assert!(open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        Control::Market
    ));
    app.update();
    assert!(live_market(&app)?.1.open);
    assert_depot_count(&app, DepotCount::Unknown)?;
    let query = feature(&mut commands)?;
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = 1;
    outbox.bevy_market_reply(&query, &result(&catalogue)?);
    app.update();
    assert_depot_count(&app, DepotCount::Known(1))?;
    assert_buy_order_sale(&mut app, &mut commands, 1)
}

#[test]
fn market_depot_count_r58e_catalogue_only_refreshes_from_current_reply() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let (mut app, mut commands, outbox, root) = buy_order_book(1)?;
    let link = live_market(&app)?.0;
    assert!(link.market_query(MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0
    }));
    let old_query = feature(&mut commands)?;
    app.update();
    assert_depot_count(&app, DepotCount::Known(1))?;
    close_market(&mut app, root)?;
    assert_depot_count(&app, DepotCount::Unknown)?;
    live_market(&app)?.0.market_set_open(true);
    outbox.bevy_market_reply(&old_query, &result(&catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Unknown)?;

    let fresh_query = feature(&mut commands)?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    assert!(commands.try_recv().is_err());
    outbox.bevy_market_reply(&fresh_query, &result(&catalogue())?);
    app.update();
    assert_depot_count(&app, DepotCount::Known(4))?;
    assert_market_text(&mut app, "In depot: 4");

    live_market(&app)?.0.market_request(Intent::Wares);
    assert_eq!(command(&mut commands)?.action, 1);
    reply(&outbox, 1, vec![]);
    assert_depot_count(&app, DepotCount::Unknown)
}

#[test]
fn market_depot_count_r58e_empty_page_with_other_predicates_preserves_count() -> TestResult {
    use oteryn_client_ui::market::details::DepotCount;
    let filters = [
        Filter {
            category: Some("Axes".into()),
            ..default()
        },
        Filter {
            vocation: Some(1),
            ..default()
        },
        Filter {
            minimum_level: Some(31),
            ..default()
        },
        Filter {
            maximum_level: Some(29),
            ..default()
        },
        Filter {
            forge_class: Some(1),
            ..default()
        },
        Filter {
            forge_tier: Some(1),
            ..default()
        },
    ];
    let (mut app, mut commands, outbox, _) = buy_order_book(1)?;
    outbox.market_catalogue_presentation_initialize(true);
    for (filter, page, has_next) in filters
        .into_iter()
        .map(|f| (f, 0, false))
        .chain([(Filter::default(), 1, false), (Filter::default(), 0, true)])
    {
        let query = MarketQuery::Catalogue {
            filter: Filter {
                depot_only: true,
                ..filter
            },
            page,
        };
        assert!(live_market(&app)?.0.market_query(query.clone()));
        let command = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&command.payload).map_err(|err| format!("{err:?}"))?,
            query
        );
        outbox.bevy_market_reply(
            &command,
            &result(&wire::Reply::Catalogue {
                items: vec![],
                categories: vec![],
                page,
                has_next,
            })?,
        );
        app.update();
        assert_depot_count(&app, DepotCount::Known(1))?;
    }
    Ok(())
}
