use super::{
    r59_navigation::{book, click, link, projected, query},
    *,
};
use oteryn_client_runtime::market::market::MarketRow;
use oteryn_client_ui::market::details::DepotCount;

fn named(app: &mut App, name: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(id, n)| (n.as_str() == name).then_some(id))
}

fn press(app: &mut App, name: &str) -> TestResult {
    let entity = named(app, name).ok_or_else(|| name.to_owned())?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

fn edit(app: &mut App, name: &str, value: &str) -> TestResult {
    let entity = named(app, name).ok_or_else(|| name.to_owned())?;
    app.world_mut()
        .entity_mut(entity)
        .insert(EditableText::new(value));
    app.update();
    Ok(())
}

#[test]
fn market_code_six_sale_refreshes_the_live_remainder() -> TestResult {
    refused_accept(1, false, Reopen::None)
}

#[test]
fn market_code_six_accept_purchase_refreshes_the_live_remainder() -> TestResult {
    refused_accept(2, false, Reopen::None)
}

#[test]
fn market_code_six_confirmed_purchase_refreshes_the_live_remainder() -> TestResult {
    refused_accept(2, true, Reopen::None)
}

#[test]
fn market_code_six_refresh_waits_for_the_closed_market_to_reopen() -> TestResult {
    refused_accept(2, false, Reopen::Toolbar)
}

#[test]
fn market_code_six_legacy_open_uses_the_deferred_book() -> TestResult {
    refused_accept(2, false, Reopen::Legacy)
}

#[test]
fn market_code_six_refresh_waits_for_an_abandoned_task_board_read() -> TestResult {
    refused_accept(2, false, Reopen::BehindShortcut)
}

#[test]
fn market_new_stash_book_supersedes_a_deferred_accept_refresh() -> TestResult {
    refused_accept(2, false, Reopen::Stash)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reopen {
    None,
    Toolbar,
    Legacy,
    BehindShortcut,
    Stash,
}

fn open_offer_book(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    side: u8,
) -> Result<MarketRow, Box<dyn std::error::Error>> {
    click(app, |kind| matches!(kind, Kind::Item(0)))?;
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    let row = MarketRow {
        offer,
        definition: 42,
        side,
        amount: 5,
        price: 100,
        state: 1,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    };
    outbox.bevy_market_reply(&feature(commands)?, &result(&book(vec![row.clone()]))?);
    app.update();
    Ok(row)
}

fn refused_accept(side: u8, confirm: bool, reopen: Reopen) -> TestResult {
    let mut catalogue = catalogue();
    if let wire::Reply::Catalogue { items, .. } = &mut catalogue {
        items[0].depot_units = 5;
    }
    let (mut app, mut commands, outbox, _) = app_with_catalogue(&catalogue)?;
    projected(&mut app);
    let row = open_offer_book(&mut app, &mut commands, &outbox, side)?;
    let offer = row.offer;
    assert_eq!(
        link(&app)?.market_panel().details.depot_count(42),
        DepotCount::Known(5)
    );
    if confirm {
        press(&mut app, "market.purchase.row")?;
        edit(&mut app, "market.purchase.quantity", "5")?;
        press(&mut app, "market.purchase.review")?;
        press(&mut app, "market.purchase.confirm")?;
    } else {
        press(&mut app, "market.offer.select.0")?;
        edit(&mut app, "market.offer.quantity", "5")?;
        press(&mut app, "market.offer.accept")?;
    }
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("missing Accept".into());
    };
    assert_eq!(
        (command.0.action, command.0.offer, command.0.amount),
        (8, offer, 5)
    );
    let remainder = MarketRow { amount: 1, ..row };
    if reopen != Reopen::None {
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Close))?;
    }
    let refreshed = outbox
        .bevy_execute_refused_market_trade(&command, remainder.clone())
        .map_err(|error| error.to_string())?;
    if reopen != Reopen::None {
        assert!(!refreshed);
        assert!(commands.try_recv().is_err());
        if reopen == Reopen::Stash {
            assert!(
                link(&app)?.market_panel().rows.is_empty(),
                "a refused page is stale while closed"
            );
            assert!(link(&app)?.market_open_stash_book(43));
            let stash_book = feature(&mut commands)?;
            app.update();
            outbox.bevy_market_reply(&stash_book, &result(&wire::Reply::Refused { code: 15 })?);
            app.update();
            assert!(
                matches!(
                    query(&feature(&mut commands)?)?,
                    MarketQuery::Catalogue { .. }
                ),
                "the former book's deferred refresh must not run in the new book"
            );
            assert_eq!(link(&app)?.market_panel().definition, 43);
            return Ok(());
        }
        let shortcut = if reopen == Reopen::BehindShortcut {
            outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
                open: true,
                open_weekly: true,
                ..default()
            });
            assert!(link(&app)?.market_open_book(43));
            Some(feature(&mut commands)?)
        } else {
            None
        };
        if reopen == Reopen::Legacy {
            link(&app)?.open_market();
        } else {
            open(&mut app.world_mut().non_send_mut::<HostOwner>());
        }
        app.update();
        if let Some(shortcut) = shortcut {
            assert!(commands.try_recv().is_err());
            outbox.bevy_market_reply(&shortcut, &result(&wire::Reply::Refused { code: 15 })?);
            app.update();
        }
        let deferred = feature(&mut commands);
        assert!(
            deferred.is_ok(),
            "reopen must use the detailed book when statistics are loaded"
        );
        let deferred = deferred?;
        assert_eq!(
            query(&deferred)?,
            MarketQuery::Book {
                definition: 42,
                page: 0
            },
            "reopening must refresh the refused Accept's book"
        );
        outbox.bevy_market_reply(&deferred, &result(&book(vec![remainder.clone()]))?);
        assert_eq!(link(&app)?.market_panel().rows, vec![remainder]);
        return Ok(());
    }
    assert!(refreshed, "code 6 must request the correlated book");
    app.update();
    let panel = link(&app)?.market_panel();
    assert_eq!(panel.rows, vec![remainder]);
    assert!(panel.pending.is_none());
    assert!(panel.selected_offer.is_none());
    assert!(app.world().resource::<State>().offer.is_none());
    assert_eq!(panel.amount, 1);
    assert!(named(&mut app, "market.purchase.confirm").is_none());
    if let Some(entity) = named(&mut app, "market.offer.accept") {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }
    assert!(
        commands.try_recv().is_err(),
        "stale consent must not resubmit five"
    );
    press(&mut app, "market.offer.select.0")?;
    edit(&mut app, "market.offer.quantity", "1")?;
    press(&mut app, "market.offer.accept")?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Market(command)
        if command.0.offer == offer && command.0.amount == 1));
    Ok(())
}

#[test]
fn market_pending_purchase_keeps_its_book_during_another_statistics_read() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    let row = open_offer_book(&mut app, &mut commands, &outbox, 2)?;
    press(&mut app, "market.offer.select.0")?;
    press(&mut app, "market.offer.accept")?;
    let PlayCommand::Market(command) = commands.try_recv()? else {
        return Err("missing Accept".into());
    };
    assert!(
        !link(&app)?.market_query(MarketQuery::Statistics { definition: 43 }),
        "an unrelated statistics query must not erase the pending purchase's book route"
    );
    assert!(commands.is_empty());
    assert!(
        outbox
            .bevy_execute_refused_market_trade(&command, MarketRow { amount: 0, ..row })
            .map_err(|error| error.to_string())?
    );
    app.update();
    assert!(link(&app)?.market_panel().rows.is_empty());
    Ok(())
}

const BUSY: &str = "Market refused: order book busy";

fn assert_feedback(app: &mut App, expected: &str) {
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == expected),
        "Market must still render this read refusal: {expected}"
    );
}

fn assert_bootstrap(
    app: &mut App,
    commands: &mut CommandsReceiver,
    outbox: &Outbox,
    expected: &str,
) -> TestResult {
    let bootstrap = feature(commands)?;
    assert!(matches!(query(&bootstrap)?, MarketQuery::Catalogue { .. }));
    assert_feedback(app, expected);
    outbox.bevy_market_reply(&bootstrap, &result(&catalogue())?);
    app.update();
    assert_feedback(app, expected);
    Ok(())
}

#[test]
fn market_stash_book_refusal_survives_first_catalogue() -> TestResult {
    use oteryn_client_runtime::stash::{StashResponse, stash};
    let empty = wire::Reply::Catalogue {
        items: vec![],
        categories: vec![],
        page: 0,
        has_next: false,
    };
    let (mut app, mut commands, outbox, _) = app_with_catalogue(&empty)?;
    link(&app)?.market_set_open(false);
    projected(&mut app);
    outbox.bevy_stash_initialize(true);
    outbox.bevy_stash_actions_selected();
    link(&app)?.open_stash();
    assert!(outbox.stash_fixture_request(commands.try_recv()?).is_some());
    outbox.bevy_stash_result(&StashResponse {
        status: CommandStatus::Accepted,
        reply: stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: 0,
            has_more: false,
            rows: vec![stash::StashRow {
                handle: [7; 16],
                definition_key: "item.apple".into(),
                definition_revision: "r1".into(),
                quantity: 1,
                migration_required: false,
                marketable: None,
                stack_maximum: None,
            }],
        },
    });
    let play = link(&app)?;
    play.stash_row_action(
        &play.stash_panel(),
        stash::StashRowIntent {
            row: [7; 16],
            action: stash::StashRowAction::Market,
        },
    );
    let stash = feature(&mut commands)?;
    let definition = std::num::NonZeroU32::new(42).ok_or("definition")?;
    outbox.bevy_stash_row_reply(
        &stash,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: oteryn_session::stash::encode_stash_row_result(definition),
        },
    );
    link(&app)?.stash_open_row_market();
    let command = feature(&mut commands)?;
    assert_eq!(
        query(&command)?,
        MarketQuery::Book {
            definition: 42,
            page: 0
        }
    );
    app.update();
    outbox.bevy_market_reply(&command, &result(&wire::Reply::Refused { code: 15 })?);
    app.update();
    assert_bootstrap(&mut app, &mut commands, &outbox, BUSY)?;
    assert_eq!(link(&app)?.market_panel().definition, 42);
    Ok(())
}

#[test]
fn market_book_refusal_survives_reopen_bootstrap() -> TestResult {
    reopen_refusal(Kind::Item(0))
}

#[test]
fn market_catalogue_refusal_survives_reopen_bootstrap() -> TestResult {
    reopen_refusal(Kind::Catalogue(1))
}

#[test]
fn market_statistics_refusal_survives_reopen_bootstrap() -> TestResult {
    reopen_refusal(Kind::Statistics)
}

fn reopen_refusal(kind: Kind) -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    if matches!(kind, Kind::Statistics) {
        click(&mut app, |kind| matches!(kind, Kind::Item(0)))?;
        outbox.bevy_market_reply(&feature(&mut commands)?, &result(&book(vec![]))?);
        app.update();
    }
    click(&mut app, |action| {
        matches!(
            (action, kind),
            (Kind::Item(0), Kind::Item(0))
                | (Kind::Catalogue(1), Kind::Catalogue(1))
                | (Kind::Statistics, Kind::Statistics)
        )
    })?;
    let refused = feature(&mut commands)?;
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    outbox.bevy_market_reply(&refused, &result(&wire::Reply::Refused { code: 15 })?);
    open(&mut app.world_mut().non_send_mut::<HostOwner>());
    app.update();
    let expected = if matches!(kind, Kind::Statistics) {
        "Too many market statistics requests. Please wait and try again."
    } else {
        BUSY
    };
    assert_bootstrap(&mut app, &mut commands, &outbox, expected)
}

#[test]
fn market_automatic_personal_refresh_preserves_read_refusal() -> TestResult {
    use oteryn_client_runtime::market::{MarketResponse, market::MarketReply};
    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    let personal_reply = MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(MarketReply {
            action: 3,
            code: 1,
            offer: [0; 16],
            rows: vec![],
        }),
    };
    click(&mut app, |kind| {
        matches!(kind, Kind::Intent(Intent::OwnOffers))
    })?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == 3));
    outbox.bevy_market_response(&personal_reply);
    let query = MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0,
    };
    assert!(link(&app)?.market_query(query));
    let read = feature(&mut commands)?;
    outbox.bevy_market_reply(&read, &result(&wire::Reply::Refused { code: 15 })?);
    app.update();
    assert_feedback(&mut app, BUSY);

    app.init_resource::<Time>()
        .init_resource::<refresh::Refresh>()
        .add_systems(Update, refresh::own.before(project));
    app.update();
    assert!(matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == 3));
    outbox.bevy_market_response(&personal_reply);
    app.update();
    assert_feedback(&mut app, BUSY);

    click(&mut app, |kind| {
        matches!(kind, Kind::Intent(Intent::History))
    })?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == 4));
    assert!(link(&app)?.market_panel().details.feedback.is_none());
    Ok(())
}

#[test]
fn market_automatic_personal_refresh_preserves_legacy_refusal() -> TestResult {
    use oteryn_client_runtime::market::{MarketResponse, market::MarketReply};

    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    let mut reply = MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(MarketReply {
            action: 3,
            code: 1,
            offer: [0; 16],
            rows: vec![],
        }),
    };
    for code in [1, 12] {
        click(&mut app, |kind| {
            matches!(kind, Kind::Intent(Intent::OwnOffers))
        })?;
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == 3)
        );
        reply.reply.as_mut().ok_or("market reply")?.code = code;
        outbox.bevy_market_response(&reply);
        app.update();
    }
    let refusal = "Market refused: Premium required";
    assert_feedback(&mut app, refusal);

    app.init_resource::<Time>()
        .init_resource::<refresh::Refresh>()
        .add_systems(Update, refresh::own.before(project));
    app.update();
    assert!(matches!(commands.try_recv()?, PlayCommand::Market(command) if command.0.action == 3));
    assert_feedback(&mut app, refusal);
    reply.reply.as_mut().ok_or("market reply")?.code = 1;
    outbox.bevy_market_response(&reply);
    app.update();
    assert_feedback(&mut app, refusal);
    Ok(())
}

#[test]
fn market_stock_lookup_refusal_keeps_the_explicit_statistics_refusal() -> TestResult {
    let (mut app, mut commands, outbox, _) = app()?;
    projected(&mut app);
    assert!(link(&app)?.market_open_stash_book(43));
    let request = feature(&mut commands)?;
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    outbox.bevy_market_reply(
        &request,
        &result(&wire::Reply::Book {
            definition: 43,
            page: 0,
            rows: vec![MarketRow {
                offer,
                definition: 43,
                side: 1,
                amount: 5,
                price: 100,
                state: 1,
                expires_at_us: None,
                occurred_at_us: None,
                holder_name: None,
                anonymous: false,
            }],
            statistics: wire::Statistics {
                definition: 43,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    assert!(link(&app)?.market_query(MarketQuery::Statistics { definition: 43 }));
    outbox.bevy_market_reply(
        &feature(&mut commands)?,
        &result(&wire::Reply::Refused { code: 15 })?,
    );
    app.update();
    let lookup = feature(&mut commands)?;
    assert_eq!(
        query(&lookup)?,
        MarketQuery::Catalogue {
            filter: Filter {
                depot_only: true,
                ..default()
            },
            page: 0,
        }
    );
    outbox.bevy_market_reply(&lookup, &result(&wire::Reply::Refused { code: 9 })?);
    app.update();
    assert_feedback(
        &mut app,
        "Too many market statistics requests. Please wait and try again.",
    );
    Ok(())
}
