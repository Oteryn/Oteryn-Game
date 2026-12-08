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
    Ok((app, commands, outbox, root))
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
