use super::*;
use oteryn_client_ui::market::{MarketResponse, MarketView, market};
fn find(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(id, n)| (n.as_str() == name).then_some(id))
        .ok_or_else(|| name.to_owned().into())
}
fn click(app: &mut App, name: &str) -> TestResult {
    let entity = find(app, name)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn edit(app: &mut App, name: &str, value: &str) -> TestResult {
    let entity = find(app, name)?;
    app.world_mut()
        .entity_mut(entity)
        .insert(EditableText::new(value));
    app.update();
    Ok(())
}
fn command(
    commands: &mut CommandsReceiver,
) -> Result<market::MarketRequest, Box<dyn std::error::Error>> {
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("market command".into());
    };
    Ok(command.0)
}
fn row() -> market::MarketRow {
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    market::MarketRow {
        offer,
        definition: 42,
        side: 2,
        amount: 5,
        price: 100,
        state: 1,
        anonymous: false,
    }
}
fn setup() -> Result<Fixture, Box<dyn std::error::Error>> {
    setup_with_catalogue(&catalogue())
}
fn setup_with_catalogue(
    initial_catalogue: &wire::Reply,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (mut app, commands, outbox, root) = app_with_catalogue(initial_catalogue)?;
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
    super::super::offers::install(&mut app);
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
    Ok((app, commands, outbox, root))
}
fn reply(outbox: &Outbox, action: u8, rows: Vec<market::MarketRow>) {
    outbox.bevy_market_response(&MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(market::MarketReply {
            action,
            code: 1,
            offer: [0; 16],
            rows,
        }),
    });
}
#[test]
fn market_my_offers_tab_lists_own_offers() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    click(&mut app, "market.tab.own")?;
    assert_eq!(command(&mut commands)?.action, 3);
    reply(&outbox, 3, vec![row()]);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("amount 5"))
    );
    assert_eq!(
        app.world()
            .resource::<State>()
            .seen
            .as_ref()
            .ok_or("panel")?
            .view,
        MarketView::Own
    );
    Ok(())
}
#[test]
fn market_history_tab() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    click(&mut app, "market.tab.history")?;
    assert_eq!(command(&mut commands)?.action, 4);
    let mut history = row();
    history.state = 2;
    reply(&outbox, 4, vec![history]);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("amount 5"))
    );
    assert!(find(&mut app, "market.offer.cancel").is_err());
    assert!(find(&mut app, "market.offer.accept").is_err());
    Ok(())
}

#[test]
fn market_cancel_own_offer_sends_intent() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    click(&mut app, "market.tab.own")?;
    command(&mut commands)?;
    reply(&outbox, 3, vec![row()]);
    app.update();
    click(&mut app, "market.offer.select.0")?;
    click(&mut app, "market.offer.cancel")?;
    let request = command(&mut commands)?;
    assert_eq!(request.action, 7);
    assert_eq!(request.offer, row().offer);
    Ok(())
}
#[test]
fn market_accept_clamps_amount() -> TestResult {
    for (side, available, input, expected) in [
        (2, 5, "999", 5),
        (2, 5, "0", 1),
        (1, 5, "999", 4),
        (2, 15, "12", 12),
    ] {
        let (mut app, mut commands, outbox, root) = setup()?;
        let item = button(&mut app, root, Kind::Item(0))?;
        app.world_mut().trigger(Activate { entity: item });
        let book = feature(&mut commands)?;
        let mut offer = row();
        offer.side = side;
        offer.amount = available;
        outbox.bevy_market_reply(
            &book,
            &result(&wire::Reply::Book {
                definition: 42,
                page: 0,
                rows: vec![offer],
                statistics: wire::Statistics {
                    definition: 42,
                    as_of_us: 2592000000000,
                    ..default()
                },
                has_next: false,
            })?,
        );
        app.update();
        edit(&mut app, "market.create.amount", "23")?;
        edit(&mut app, "market.create.price", "456")?;
        click(&mut app, "market.offer.select.0")?;
        for (name, draft) in [
            ("market.create.amount", "23"),
            ("market.create.price", "456"),
        ] {
            let id = find(&mut app, name)?;
            assert_eq!(
                app.world()
                    .get::<EditableText>(id)
                    .ok_or("editor")?
                    .value()
                    .to_string(),
                draft
            );
        }
        edit(&mut app, "market.offer.quantity", input)?;
        click(&mut app, "market.offer.select.0")?;
        click(&mut app, "market.offer.accept")?;
        let request = command(&mut commands)?;
        assert_eq!(request.action, 8);
        assert_eq!(request.amount, expected);
        assert_eq!(request.offer, row().offer);
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
#[test]
fn market_drafts_switch_with_the_selected_catalogue_item() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.market_query(MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0
    }));
    let query = feature(&mut commands)?;
    let mut reply = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut reply else {
        return Err("catalogue".into());
    };
    let mut other = items[0].clone();
    other.definition = 43;
    other.name = "Second blade".into();
    items.push(other);
    outbox.bevy_market_reply(&query, &result(&reply)?);
    app.update();
    for (index, definition) in [(0, 42), (1, 43)] {
        let item = button(&mut app, root, Kind::Item(index))?;
        app.world_mut().trigger(Activate { entity: item });
        let book = feature(&mut commands)?;
        app.update();
        if index == 1 {
            for (name, previous) in [
                ("market.create.amount", "23"),
                ("market.create.price", "456"),
            ] {
                let id = find(&mut app, name)?;
                assert_ne!(
                    app.world()
                        .get::<EditableText>(id)
                        .ok_or("editor")?
                        .value()
                        .to_string(),
                    previous
                );
            }
            edit(&mut app, "market.create.price", "654")?;
        }
        outbox.bevy_market_reply(
            &book,
            &result(&wire::Reply::Book {
                definition,
                page: 0,
                rows: vec![],
                has_next: false,
                statistics: wire::Statistics {
                    definition,
                    as_of_us: 2592000000000,
                    ..default()
                },
            })?,
        );
        app.update();
        if index == 0 {
            edit(&mut app, "market.create.amount", "23")?;
            edit(&mut app, "market.create.price", "456")?;
            click(&mut app, "market.create.buy")?;
            click(&mut app, "market.create.confirm")?;
            let submitted = command(&mut commands)?;
            assert_eq!((submitted.amount, submitted.price), (23, 456));
            self::reply(&outbox, 5, vec![]);
            app.update();
        }
    }
    edit(&mut app, "market.create.amount", "3")?;
    click(&mut app, "market.create.confirm")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (request.definition, request.amount, request.price),
        (43, 3, 654)
    );
    Ok(())
}

#[test]
fn market_create_offer_validation() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let confirm = find(&mut app, "market.create.confirm")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(confirm)
            .is_some()
    );
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    app.update();
    for (amount, price) in [
        ("0", "1"),
        ("1", "0"),
        ("64001", "1"),
        ("64000", "999999999999"),
        ("bad", "1"),
    ] {
        edit(&mut app, "market.create.amount", amount)?;
        edit(&mut app, "market.create.price", price)?;
        let confirm = find(&mut app, "market.create.confirm")?;
        assert!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(confirm)
                .is_some()
        );
        click(&mut app, "market.create.confirm")?;
        assert!(commands.try_recv().is_err());
    }
    edit(&mut app, "market.create.amount", "2")?;
    edit(&mut app, "market.create.price", "100")?;
    click(&mut app, "market.create.buy")?;
    click(&mut app, "market.create.confirm")?;
    let request = command(&mut commands)?;
    assert_eq!(
        (
            request.action,
            request.definition,
            request.amount,
            request.price
        ),
        (5, 42, 2, 100)
    );
    reply(&outbox, 5, vec![]);
    app.update();
    click(&mut app, "market.create.sell")?;
    click(&mut app, "market.create.confirm")?;
    assert_eq!(command(&mut commands)?.action, 6);
    Ok(())
}

fn ware(definition: u32, name: &str, depot_units: u64) -> Ware {
    Ware {
        definition,
        name: name.into(),
        categories: vec!["Swords".into()],
        vocations: None,
        level: Some(30),
        forge_class: None,
        depot_units,
        appearance: None,
    }
}
fn wares(items: Vec<Ware>, page: u32) -> wire::Reply {
    wire::Reply::Catalogue {
        items,
        categories: vec!["Swords".into()],
        page,
        has_next: false,
    }
}
fn empty_book(definition: u32) -> wire::Reply {
    wire::Reply::Book {
        definition,
        page: 0,
        rows: vec![],
        has_next: false,
        statistics: wire::Statistics {
            definition,
            as_of_us: 2592000000000,
            ..default()
        },
    }
}
fn create_offer(
    app: &mut App,
    commands: &mut CommandsReceiver,
    side: &str,
    amount: &str,
) -> Result<(u8, u32, u32, u64), Box<dyn std::error::Error>> {
    edit(app, "market.create.amount", amount)?;
    edit(app, "market.create.price", "100")?;
    click(app, side)?;
    click(app, "market.create.confirm")?;
    let sent = command(commands)?;
    Ok((sent.action, sent.definition, sent.amount, sent.price))
}

/// The open item owns the offer: paging or filtering the list neither blocks nor retargets it.
#[test]
fn market_offer_keeps_the_open_item_when_the_catalogue_moves_on() -> TestResult {
    for filtered in [false, true] {
        for (side, action) in [("market.create.sell", 6), ("market.create.buy", 5)] {
            let (mut app, mut commands, outbox, root) = setup()?;
            let item = button(&mut app, root, Kind::Item(0))?;
            app.world_mut().trigger(Activate { entity: item });
            let book = feature(&mut commands)?;
            outbox.bevy_market_reply(&book, &result(&empty_book(42))?);
            app.update();
            let page = if filtered {
                let link = &app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link;
                assert!(link.market_query(MarketQuery::Catalogue {
                    filter: Filter {
                        search: "second".into(),
                        ..default()
                    },
                    page: 0,
                }));
                0
            } else {
                let next = button(&mut app, root, Kind::Catalogue(1))?;
                app.world_mut().trigger(Activate { entity: next });
                1
            };
            let query = feature(&mut commands)?;
            outbox.bevy_market_reply(
                &query,
                &result(&wares(vec![ware(43, "Second blade", 9)], page))?,
            );
            app.update();
            let context = format!("{side}, filtered {filtered}");
            assert_eq!(
                create_offer(&mut app, &mut commands, side, "2")
                    .map_err(|error| format!("{context}: {error}"))?,
                (action, 42, 2, 100),
                "{context}"
            );
        }
    }
    Ok(())
}

/// An item opened from a shortcut has no catalogue row; Sell loads its depot stock first.
#[test]
fn market_offer_for_an_item_outside_the_catalogue_loads_its_stock_to_sell() -> TestResult {
    for (stock, expected) in [(3, Some((6, 42, 3, 100))), (0, None)] {
        let (mut app, mut commands, outbox, _) =
            setup_with_catalogue(&wares(vec![ware(43, "Second blade", 9)], 0))?;
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.market_query(MarketQuery::Book {
            definition: 42,
            page: 0
        }));
        let book = feature(&mut commands)?;
        outbox.bevy_market_reply(&book, &result(&empty_book(42))?);
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == "Create offer: Item 42"),
            "the form must name the open item"
        );
        assert!(commands.try_recv().is_err());

        click(&mut app, "market.create.sell")?;
        app.update();
        let lookup = feature(&mut commands)?;
        assert_eq!(
            wire::decode_query(&lookup.payload).map_err(|e| format!("{e:?}"))?,
            MarketQuery::Catalogue {
                filter: Filter {
                    depot_only: true,
                    ..default()
                },
                page: 0
            }
        );
        let owned = if stock == 0 {
            vec![]
        } else {
            vec![ware(42, "Test blade", stock)]
        };
        outbox.bevy_market_reply(&lookup, &result(&wares(owned, 0))?);
        app.update();
        app.update();
        let sent = create_offer(&mut app, &mut commands, "market.create.sell", "3").ok();
        assert_eq!(sent, expected, "{stock} in the depot");
        if stock == 0 {
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0.contains("You do not have that many of this item"))
            );
            assert_eq!(
                create_offer(&mut app, &mut commands, "market.create.buy", "3")?,
                (5, 42, 3, 100)
            );
        }
    }
    Ok(())
}

#[test]
fn market_create_rechecks_modal_and_pending_text_edits() -> TestResult {
    use std::sync::{Arc, Mutex};
    let (mut app, mut commands, outbox, root) = setup()?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
        })?,
    );
    app.update();
    let price = find(&mut app, "market.create.price")?;
    let mut text = EditableText::new("100");
    text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
        Mutex::new(None),
    )));
    app.world_mut().entity_mut(price).insert(text);
    click(&mut app, "market.create.confirm")?;
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .entity_mut(price)
        .insert(EditableText::new("0"));
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "a pending paste must not submit stale price"
    );
    edit(&mut app, "market.create.price", "100")?;
    let modal = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(999), Node::default()))
        .id();
    click(&mut app, "market.create.confirm")?;
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(modal);
    let confirm = find(&mut app, "market.create.confirm")?;
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .market_set_open(false);
    app.world_mut().trigger(Activate { entity: confirm });
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn market_tabs_return_to_catalogue_from_history() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    click(&mut app, "market.tab.history")?;
    command(&mut commands)?;
    reply(&outbox, 4, vec![]);
    app.update();
    click(&mut app, "market.tab.browse")?;
    assert_eq!(command(&mut commands)?.action, 1);
    reply(&outbox, 1, vec![]);
    app.update();
    assert_eq!(
        app.world()
            .resource::<State>()
            .seen
            .as_ref()
            .ok_or("panel")?
            .view,
        MarketView::Browse
    );
    Ok(())
}

#[test]
fn market_accept_buy_offer_without_items_is_disabled() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.market_query(MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0
    }));
    let query = feature(&mut commands)?;
    let mut catalogue = catalogue();
    let wire::Reply::Catalogue { items, .. } = &mut catalogue else {
        return Err("catalogue".into());
    };
    items[0].depot_units = 0;
    outbox.bevy_market_reply(&query, &result(&catalogue)?);
    app.update();
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    let mut offer = row();
    offer.side = 1;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![offer],
            has_next: false,
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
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
    click(&mut app, "market.offer.accept")?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn market_numeric_correction_preserves_editor_configuration() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![row()],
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
    let field = find(&mut app, "market.offer.quantity")?;
    {
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("quantity")?;
        assert_eq!(text.max_characters, Some(20));
        text.cursor_width = 0.7;
        text.visible_lines = Some(3.);
        text.editor_mut().set_text("999");
    }
    app.update();
    let text = app.world().get::<EditableText>(field).ok_or("quantity")?;
    assert_eq!(text.value().to_string(), "5");
    assert_eq!(text.max_characters, Some(20));
    assert_eq!(text.cursor_width, 0.7);
    assert_eq!(text.visible_lines, Some(3.));
    Ok(())
}

#[test]
fn market_anonymous_checkbox_is_retained_in_buy_and_sell_requests() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    app.update();
    edit(&mut app, "market.create.amount", "2")?;
    edit(&mut app, "market.create.price", "100")?;
    let checkbox = find(&mut app, "market.create.anonymous")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: checkbox,
        value: true,
        is_final: true,
    });
    app.update();
    for (side, action) in [("market.create.buy", 5), ("market.create.sell", 6)] {
        click(&mut app, side)?;
        click(&mut app, "market.create.confirm")?;
        let request = command(&mut commands)?;
        assert_eq!(request.action, action);
        assert!(request.anonymous);
        reply(&outbox, action, vec![]);
        app.update();
    }
    Ok(())
}

#[test]
fn market_catalogue_controls_submit_all_supported_filters() -> TestResult {
    let (mut app, mut commands, _, _) = setup()?;
    assert!(find(&mut app, "market.filter.tier").is_err());
    for (name, value) in [
        ("vocation", "2"),
        ("minimum", "10"),
        ("maximum", "100"),
        ("forge", "3"),
    ] {
        edit(&mut app, &format!("market.filter.{name}"), value)?;
    }
    let depot = find(&mut app, "market.filter.depot")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: depot,
        value: true,
        is_final: true,
    });
    app.update();
    click(&mut app, "market.filter.apply")?;
    let command = feature(&mut commands)?;
    let wire::Query::Catalogue { filter, page } =
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?
    else {
        return Err("catalogue query".into());
    };
    assert_eq!(page, 0);
    assert_eq!(filter.vocation, Some(2));
    assert_eq!(filter.minimum_level, Some(10));
    assert_eq!(filter.maximum_level, Some(100));
    assert_eq!(filter.forge_class, Some(3));
    assert_eq!(filter.forge_tier, None);
    assert!(filter.depot_only);
    Ok(())
}

#[test]
fn market_catalogue_rejects_invalid_filter_fields() -> TestResult {
    let (mut app, mut commands, _, _) = setup()?;
    for value in ["0", "7", "bad"] {
        edit(&mut app, "market.filter.vocation", value)?;
        click(&mut app, "market.filter.apply")?;
        assert!(commands.try_recv().is_err());
    }
    edit(&mut app, "market.filter.vocation", "")?;
    edit(&mut app, "market.filter.minimum", "100")?;
    edit(&mut app, "market.filter.maximum", "10")?;
    click(&mut app, "market.filter.apply")?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn parity_a_market_preview_includes_placement_fee_and_debit() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    let book = feature(&mut commands)?;
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    app.update();
    edit(&mut app, "market.create.amount", "10")?;
    edit(&mut app, "market.create.price", "1000")?;
    click(&mut app, "market.create.buy")?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(
                |text| text.0.contains("Fee: 250 gold") && text.0.contains("Debit now: 10250 gold")
            )
    );
    Ok(())
}
/// An expired own offer gets no push from the server, so the shown My Offers list is
/// re-queried a minute after its last reply and again whenever the market reopens.
#[test]
fn market_own_offers_requery_after_the_interval_and_on_reopen() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    app.init_resource::<Time>()
        .init_resource::<super::super::refresh::Refresh>()
        .add_systems(Update, super::super::refresh::own.before(project));
    app.update();
    assert!(commands.try_recv().is_err());
    click(&mut app, "market.tab.own")?;
    assert_eq!(command(&mut commands)?.action, 3);
    reply(&outbox, 3, vec![row()]);
    app.update();
    let shown = |app: &mut App| {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("amount 5"))
    };
    assert!(shown(&mut app));
    edit(&mut app, "market.filter.minimum", "017")?;
    let search = app
        .world_mut()
        .query_filtered::<Entity, With<Search>>()
        .single(app.world())?;
    app.world_mut()
        .get_mut::<EditableText>(search)
        .ok_or("search")?
        .editor_mut()
        .set_text("draft");
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(search, bevy::input_focus::FocusCause::Navigated);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(super::super::refresh::INTERVAL - std::time::Duration::from_secs(1));
    app.update();
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs(1));
    app.update();
    let refresh = command(&mut commands)?;
    assert_eq!((refresh.action, refresh.page), (3, 0));
    reply(&outbox, 3, vec![]);
    app.update();
    let minimum = find(&mut app, "market.filter.minimum")?;
    assert_eq!(
        app.world()
            .get::<EditableText>(minimum)
            .ok_or("minimum")?
            .value()
            .to_string(),
        "017"
    );
    assert_eq!(
        app.world()
            .get::<EditableText>(search)
            .ok_or("search editor replaced")?
            .value()
            .to_string(),
        "draft"
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(search));
    assert!(!shown(&mut app), "the expired offer leaves My Offers");
    for open in [false, true] {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_set_open(open);
        app.update();
    }
    assert_eq!(command(&mut commands)?.action, 3);
    Ok(())
}

#[test]
fn own_refresh_waits_for_catalogue_navigation() -> TestResult {
    let (mut app, mut commands, outbox, root) = setup()?;
    app.init_resource::<Time>()
        .init_resource::<super::super::refresh::Refresh>()
        .add_systems(Update, super::super::refresh::own.before(project));
    app.update();
    click(&mut app, "market.tab.own")?;
    command(&mut commands)?;
    reply(&outbox, 3, vec![]);
    app.update();
    let item = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: item });
    feature(&mut commands)?;
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(super::super::refresh::INTERVAL);
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn character_level_button_requests_usable_market_wares() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_hud_skills_fixture()?;
    click(&mut app, "market.filter.my_level")?;
    let query = wire::decode_query(&feature(&mut commands)?.payload).map_err(|_| "query")?;
    assert_eq!(
        query,
        wire::Query::Catalogue {
            filter: Filter {
                maximum_level: Some(30),
                ..default()
            },
            page: 0
        }
    );
    Ok(())
}

#[test]
fn potion_button_opens_a_filtered_store_catalogue() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_store_initialize();
    click(&mut app, "market.potions")?;
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.market_panel().open);
    let store = link.store_panel();
    assert!(store.open);
    assert_eq!(store.browser.search, "potion");
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    Ok(())
}

#[test]
fn character_vocation_button_maps_promoted_knight_to_market_family() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_cyclopedia_initialize(true, true, false);
    click(&mut app, "market.filter.my_vocation")?;
    assert_eq!(feature(&mut commands)?.capability, 199);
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
fn funds_button_requests_and_displays_bank_and_carried_gold() -> TestResult {
    use oteryn_client_runtime::npc_shop::resources;
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_market_resources_selected();
    click(&mut app, "market.funds")?;
    let request = feature(&mut commands)?;
    assert_eq!(
        request.capability,
        resources::CAPABILITY_ATELIER_RESOURCES_V1
    );
    assert_eq!(
        request.kind,
        resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
    );
    let balances = resources::ResourceBalances {
        carried_gold: 19,
        bank_gold: 83,
        ..default()
    };
    outbox.market_funds_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: resources::encode_reply(&balances),
    });
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "102 gold (19 carried, 83 bank)")
    );
    Ok(())
}

#[test]
fn funds_button_displays_refused_expired_and_invalid_replies() -> TestResult {
    use oteryn_client_runtime::npc_shop::resources;
    let (mut app, mut commands, outbox, _) = setup()?;
    outbox.bevy_market_resources_selected();
    for (index, (status, message)) in [
        (
            CommandStatus::Rejected,
            "The server refused the balance request.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The balance result expired. Check funds again.",
        ),
        (
            CommandStatus::Accepted,
            "The server returned an invalid balance result.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        click(&mut app, "market.funds")?;
        let request = feature(&mut commands)?;
        assert_eq!(
            request.kind,
            resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
        );
        let command_id = index as u64 + 1;
        outbox.market_funds_result(&GatedCommandResult {
            command_id,
            server_sequence: command_id,
            status,
            payload: Vec::new(),
        });
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == message),
            "{status:?}: {message}"
        );
    }
    Ok(())
}

#[test]
fn hand_buttons_filter_catalogue_rows_by_inspected_body_position() -> TestResult {
    use oteryn_client_ui::inspection::{self, InspectedItem, Reply};
    let (mut app, mut commands, outbox, _) = setup()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_selected(true);
    click(&mut app, "market.filter.two_handed")?;
    let command = feature(&mut commands)?;
    assert_eq!(
        inspection::decode_request(&command.payload).map_err(|_| "request")?,
        inspection::Request::Catalogue(42)
    );
    let payload = inspection::encode_reply(&Reply {
        status: 1,
        catalogue: None,
        requests: vec![],
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 42,
            count: 1,
            tier: 0,
            name: "Test blade".into(),
            attributes: vec![("Body Position".into(), "both hands".into())],
        }],
    })
    .map_err(|_| "reply")?;
    outbox.trade_inspection_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        },
    );
    app.update();
    let visible = |app: &mut App| {
        app.world_mut()
            .query::<&Action>()
            .iter(app.world())
            .any(|a| matches!(a.kind, Kind::Item(0)))
    };
    assert!(visible(&mut app));
    click(&mut app, "market.filter.one_handed")?;
    assert!(!visible(&mut app));
    click(&mut app, "market.filter.one_handed")?;
    assert!(visible(&mut app));
    Ok(())
}
mod catalogue_tier;
mod character_filter;
mod price_warning;
mod settlement;
