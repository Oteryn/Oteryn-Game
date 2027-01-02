use super::*;
use oteryn_client_ui::market::{MarketResponse, MarketView, market};
fn find(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    find_named(app, name)
}
fn click(app: &mut App, name: &str) -> TestResult {
    click_control(app, name)
}
fn edit(app: &mut App, name: &str, value: &str) -> TestResult {
    edit_control(app, name, value)
}
fn price(app: &mut App) -> Result<String, Box<dyn std::error::Error>> {
    let field = find(app, "market.create.price")?;
    let text = app.world().get::<EditableText>(field).ok_or("price")?;
    Ok(text.value().to_string())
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
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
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
    show_rows(&mut app, "market.offers.sell", 1)?;
    for text in ["Test blade", "5", "100", "500", "Sell Offers (1):"] {
        assert!(shows_text(&mut app, text), "{text}");
    }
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
    show_rows(&mut app, "market.offers.sell", 1)?;
    for text in ["Test blade", "5", "100", "500", "Accepted"] {
        assert!(shows_text(&mut app, text), "{text}");
    }
    assert!(find(&mut app, "market.offer.cancel.sell").is_err());
    assert!(find(&mut app, "market.offer.accept.sell").is_err());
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
        click(&mut app, "market.create.buy")?;
        edit(&mut app, "market.create.amount", "23")?;
        edit(&mut app, "market.create.price", "456")?;
        click(&mut app, "market.offer.select.0")?;
        assert_eq!(app.world().resource::<State>().create_amount, 23);
        assert_eq!(price(&mut app)?, "456");
        edit(&mut app, "market.offer.quantity", input)?;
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
            assert_eq!(app.world().resource::<State>().create_amount, 1);
            assert_eq!(price(&mut app)?, "", "a blank form for the next item");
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
            click(&mut app, "market.create.buy")?;
            edit(&mut app, "market.create.amount", "23")?;
            edit(&mut app, "market.create.price", "456")?;
            click(&mut app, "market.create.confirm")?;
            app.update();
            assert_eq!(price(&mut app)?, "", "the sent offer clears the form");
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
    click(&mut app, "market.create.buy")?;
    for (amount, price) in [
        ("1", ""),
        ("1", "0"),
        ("2", "999999999999"),
        ("64000", "999999999999"),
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
    edit(&mut app, "market.create.amount", "2")?;
    edit(&mut app, "market.create.price", "100")?;
    click(&mut app, "market.create.confirm")?;
    assert_eq!(command(&mut commands)?.action, 6);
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
    let accept = find(&mut app, "market.offer.accept.buy")?;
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
    let checkbox = find(&mut app, "market.create.anonymous")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: checkbox,
        value: true,
        is_final: true,
    });
    app.update();
    for (side, action) in [("market.create.buy", 5), ("market.create.sell", 6)] {
        click(&mut app, side)?;
        edit(&mut app, "market.create.amount", "2")?;
        edit(&mut app, "market.create.price", "100")?;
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
fn market_catalogue_controls_act_at_once_and_add_up() -> TestResult {
    let (mut app, mut commands, outbox, _) = setup()?;
    assert!(find(&mut app, "market.filter.tier").is_err());
    let mut expected = Filter::default();
    let class = find(&mut app, "market.filter.class")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: class,
        value: 4_usize,
        is_final: true,
    });
    expected.forge_class = Some(3);
    let first = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&first.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: expected.clone(),
            page: 0
        }
    );
    // The next choice, made while the first answer is on its way, follows it with both filters.
    app.add_systems(Update, super::super::driver::drive.after(project));
    app.update();
    let depot = find(&mut app, "market.filter.depot")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: depot,
        value: true,
        is_final: true,
    });
    app.update();
    assert!(commands.try_recv().is_err());
    outbox.bevy_market_reply(&first, &result(&catalogue())?);
    app.update();
    app.update();
    expected.depot_only = true;
    assert_eq!(
        wire::decode_query(&feature(&mut commands)?.payload).map_err(|e| format!("{e:?}"))?,
        wire::Query::Catalogue {
            filter: expected,
            page: 0
        }
    );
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
    click(&mut app, "market.create.buy")?;
    edit(&mut app, "market.create.amount", "10")?;
    edit(&mut app, "market.create.price", "1000")?;
    for (name, value) in [
        ("market.create.gross", "+10,000"),
        ("market.create.fee", "250"),
        ("market.create.total", "+10,250"),
    ] {
        let label = find(&mut app, name)?;
        let text = app.world().get::<Text>(label).ok_or("sum")?;
        assert_eq!(text.0, value, "{name}");
    }
    // `onPiecePriceEdit` of OTClient: no sum stands for more gold than an offer can move.
    edit(&mut app, "market.create.price", "999999999999")?;
    for name in ["market.create.gross", "market.create.total"] {
        let label = find(&mut app, name)?;
        let text = app.world().get::<Text>(label).ok_or("sum")?;
        assert_eq!(text.0, "TOO LARGE", "{name}");
    }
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
    let shown = |app: &App| !app.world().resource::<State>().personal.is_empty();
    assert!(shown(&app));
    let table = find(&mut app, "market.offers.sell")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(table, bevy::input_focus::FocusCause::Navigated);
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
    assert_eq!(find(&mut app, "market.offers.sell")?, table);
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(table));
    assert!(!shown(&app), "the expired offer leaves My Offers");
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

/// The Market key reads the shown list itself, so the window does not read it a second time.
#[test]
fn market_own_offers_are_read_once_by_the_market_key() -> TestResult {
    use super::r59_navigation::link;
    let (mut app, mut commands, outbox, _) = setup()?;
    app.init_resource::<Time>()
        .init_resource::<super::super::refresh::Refresh>()
        .add_systems(Update, super::super::refresh::own.before(project));
    app.update();
    click(&mut app, "market.tab.own")?;
    assert_eq!(command(&mut commands)?.action, 3);
    reply(&outbox, 3, vec![row()]);
    app.update();
    link(&app)?.market_set_open(false);
    app.update();
    while commands.try_recv().is_ok() {}
    link(&app)?.open_market();
    let mut reads = 0;
    for _ in 0..4 {
        app.update();
        while let Ok(sent) = commands.try_recv() {
            if let PlayCommand::Market(sent) = sent {
                assert_eq!(sent.0.action, 3);
                reads += 1;
                reply(&outbox, 3, vec![row()]);
            }
        }
    }
    assert_eq!(reads, 1);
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
    // OTClient offers the way to the store only among the potions.
    assert!(find(&mut app, "market.potions").is_err());
    let potions = wire::Reply::Catalogue {
        items: vec![],
        categories: vec!["Potions".into()],
        page: 0,
        has_next: false,
    };
    let reads =
        |app: &mut App, commands: &mut CommandsReceiver, query: MarketQuery| -> TestResult {
            let owner = app.world().non_send::<HostOwner>();
            assert!(owner.play.as_ref().ok_or("play")?.link.market_query(query));
            outbox.bevy_market_reply(&feature(commands)?, &result(&potions)?);
            app.update();
            Ok(())
        };
    for category in [None, Some("Potions".into())] {
        let filter = Filter {
            category,
            ..default()
        };
        reads(
            &mut app,
            &mut commands,
            MarketQuery::Catalogue { filter, page: 0 },
        )?;
    }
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
    assert!(shows_text(&mut app, "102"));
    let gold = find(&mut app, "market.funds")?;
    assert_eq!(
        app.world()
            .get::<super::super::super::parts::HoverText>(gold)
            .ok_or("cash and bank")?
            .0,
        "Cash: 19\nBank: 83"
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
    let visible = |app: &mut App| !app.world().resource::<State>().listed.is_empty();
    assert!(visible(&mut app));
    click(&mut app, "market.filter.one_handed")?;
    assert!(!visible(&mut app));
    click(&mut app, "market.filter.one_handed")?;
    assert!(visible(&mut app));
    Ok(())
}
mod catalogue_tier;
mod character_filter;
mod open_item;
mod price_warning;
mod search_filters;
mod settlement;
mod small_findings;
