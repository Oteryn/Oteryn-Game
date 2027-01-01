use super::{
    super::parts::{Amount, Combo},
    *,
};
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::ui_widgets::ValueChange;
use oteryn_client_runtime::{
    cui3::store::{self as wire, browse},
    server_mechanic::{CommandStatus, ServerMechanicCommand, ServerMechanicResponse},
};
use oteryn_renderer::TileCoord;
mod art;
mod batch16_clicks;
#[path = "batch29_tokens.rs"]
mod batch29_tokens;
mod batch32_history;
mod batch40_history_filter;
#[path = "batch7_purchase.rs"]
mod batch7_purchase;
mod calm;
#[path = "entry_tests.rs"]
mod entry_tests;
mod layout;
mod otclient_window;
type ResultTest = Result<(), Box<dyn std::error::Error>>;
type Receiver = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;
fn command(rx: &mut Receiver) -> Result<ServerMechanicCommand, Box<dyn std::error::Error>> {
    match rx.try_recv()? {
        PlayCommand::ServerMechanic(c) => Ok(c),
        _ => Err("store command".into()),
    }
}
fn page(total: u64) -> browse::Page {
    browse::Page {
        categories: vec![
            browse::Category {
                key: "featured".into(),
                parent: String::new(),
                title: "Home".into(),
            },
            browse::Category {
                key: "cosmetics".into(),
                parent: String::new(),
                title: "Cosmetics".into(),
            },
            browse::Category {
                key: "cosmetics.outfits".into(),
                parent: "cosmetics".into(),
                title: "Outfits".into(),
            },
        ],
        products: vec![browse::Product {
            details: None,
            category: "featured".into(),
            revision: "server-revision".into(),
            artwork: browse::Artwork::default(),
            offer: wire::StoreOffer {
                offer_key: "store:test".into(),
                title: "Test product".into(),
                price: 100,
                currency: "TIBIA_COIN".into(),
            },
        }],
        next: String::new(),
        total,
        transferable: total,
        transferable_known: true,
    }
}
fn reply(outbox: &Outbox, payload: Vec<u8>, status: CommandStatus) {
    outbox.bevy_store_reply(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    });
}
fn fixture(total: u64) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    fixture_in(App::new(), total)
}
fn fixture_in(app: App, total: u64) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (link, mut rx, outbox) = play_channel();
    outbox.bevy_store_initialize();
    link.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
    reply(
        &outbox,
        page(total).encode().map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    Ok((store_app(app, link)?, rx, outbox))
}

fn store_app(mut app: App, link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
    });
    app.insert_non_send(owner)
        .init_resource::<InputFocus>()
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
        });
    install(&mut app);
    app.update();
    Ok(app)
}
fn click(app: &mut App, kind: Kind) -> ResultTest {
    if let Kind::Sort(order) = kind {
        // The order is an option of a combo box.
        let source = app
            .world_mut()
            .query_filtered::<Entity, With<Combo>>()
            .iter(app.world())
            .next()
            .ok_or("sort box")?;
        app.world_mut().trigger(ValueChange {
            source,
            value: usize::from(order),
            is_final: true,
        });
        app.update();
        return Ok(());
    }
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == kind).then_some(e))
        .ok_or("store button")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn text(app: &mut App) -> String {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn specialized_store(
    tokens: bool,
    offer_key: &str,
    category: &str,
) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (link, mut rx, outbox) = play_channel();
    outbox.bevy_store_specialize(tokens, !tokens);
    link.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
    let mut page = page(250);
    page.products[0].offer.offer_key = offer_key.into();
    page.products[0].category = category.into();
    reply(
        &outbox,
        page.encode().map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    Ok((store_app(App::new(), link)?, rx, outbox))
}

#[test]
fn native_store_token_balance_refusal_explains_refresh() -> ResultTest {
    let (mut app, mut rx, outbox) =
        specialized_store(true, "store:outfit:field-surgeon", "cosmetics.outfits")?;
    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "The server refused the Cosmetic Token balance request. Use Refresh token balance to try again.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The Cosmetic Token balance reply expired. Use Refresh token balance to try again.",
        ),
    ] {
        let sent = command(&mut rx)?;
        assert_eq!((sent.capability, sent.command_type), (479, 6187));
        assert!(sent.payload.is_empty());
        reply(&outbox, Vec::new(), status);
        app.update();
        assert!(text(&mut app).contains(expected), "{}", text(&mut app));
        click(&mut app, Kind::TokenPayment)?;
    }
    assert_eq!(command(&mut rx)?.command_type, 6187);
    reply(
        &outbox,
        250_u64.to_le_bytes().to_vec(),
        CommandStatus::Accepted,
    );
    app.update();
    assert!(text(&mut app).contains("Cosmetic Tokens (this character): 250"));
    Ok(())
}

#[test]
fn native_store_token_purchase_shows_every_result() -> ResultTest {
    use wire::StorePurchaseCode as Code;
    let (mut app, mut rx, outbox) =
        specialized_store(true, "store:outfit:field-surgeon", "cosmetics.outfits")?;
    assert_eq!(command(&mut rx)?.command_type, 6187);
    reply(
        &outbox,
        250_u64.to_le_bytes().to_vec(),
        CommandStatus::Accepted,
    );
    app.update();
    click(&mut app, Kind::TokenPayment)?;

    for (code, expected) in [
        (
            Code::StaleQuote,
            "The price quote expired or the catalogue changed. Refresh the Store and review the new price.",
        ),
        (
            Code::OfferUnavailable,
            "This offer is no longer available. Refresh the Store to see current offers.",
        ),
        (
            Code::PurchaseDisabled,
            "Store purchases are currently disabled.",
        ),
        (
            Code::InsufficientBalance,
            "You do not have enough of the selected currency for this purchase.",
        ),
        (
            Code::AccountRestricted,
            "Your account is restricted from making this purchase.",
        ),
        (Code::Accepted, "Purchase completed."),
    ] {
        click(&mut app, Kind::Buy)?;
        click(&mut app, Kind::Confirm)?;
        let original = command(&mut rx)?;
        assert_eq!((original.capability, original.command_type), (479, 6188));
        let purchase =
            wire::decode_purchase_request(&original.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(purchase.currency, "COSMETIC_TOKEN");

        for (status, expected) in [
            (
                CommandStatus::Rejected,
                "The server refused the Cosmetic Token purchase. Use Retry purchase to try again.",
            ),
            (
                CommandStatus::DuplicateOutcomeExpired,
                "The Cosmetic Token purchase receipt expired. Use Retry purchase to check the original purchase.",
            ),
        ] {
            reply(&outbox, Vec::new(), status);
            app.update();
            assert!(text(&mut app).contains(expected), "{}", text(&mut app));
            click(&mut app, Kind::RetryPurchase)?;
            assert_eq!(command(&mut rx)?, original);
        }

        let id = (code == Code::Accepted).then_some(purchase.purchase_request_id);
        reply(
            &outbox,
            wire::encode_purchase_result(&wire::StorePurchaseResult {
                code,
                order_id: id,
                operation_id: id,
            })
            .map_err(|e| format!("{e:?}"))?,
            CommandStatus::Accepted,
        );
        app.update();
        assert!(text(&mut app).contains(expected), "{}", text(&mut app));
    }
    Ok(())
}

#[test]
fn native_store_hireling_selection_refusal_offers_retry() -> ResultTest {
    let (mut app, mut rx, outbox) = specialized_store(false, "store:hireling:25438", "featured")?;
    for (field, mut value) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == HIRELING {
            *value = EditableText::new("Morgan");
        }
    }
    click(&mut app, Kind::Buy)?;
    click(&mut app, Kind::Confirm)?;
    let original = command(&mut rx)?;
    assert_eq!((original.capability, original.command_type), (450, 6196));
    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "The server refused the Hireling selection. Use Retry purchase to request the selection again.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The Hireling selection reply expired. Use Retry purchase to request the selection again.",
        ),
    ] {
        reply(&outbox, Vec::new(), status);
        app.update();
        assert!(text(&mut app).contains(expected), "{}", text(&mut app));
        click(&mut app, Kind::RetryPurchase)?;
        assert_eq!(command(&mut rx)?, original);
    }
    Ok(())
}

#[test]
fn store_category_selects_products() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    assert!(text(&mut app).contains("Test product"));
    click(&mut app, Kind::Category(1))?;
    let query = browse::Query::decode(&command(&mut rx)?.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(query.category, "cosmetics");
    let mut next = page(250);
    next.products[0].offer.title = "Outfit from server".into();
    next.products[0].category = query.category;
    reply(
        &outbox,
        next.encode().map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    app.update();
    assert!(text(&mut app).contains("Outfit from server"));
    assert!(!text(&mut app).contains("server-revision"));
    assert!(!text(&mut app).contains("store:test"));
    assert!(!text(&mut app).contains("Test product"));
    Ok(())
}
#[test]
fn store_refused_category_and_sort_keep_both_paging_directions_bound() -> ResultTest {
    refused_query_keeps_paging(
        browse::COMMAND_TYPE,
        &[
            Some((Kind::Category(1), CommandStatus::Rejected)),
            Some((Kind::Sort(1), CommandStatus::Accepted)),
        ],
    )
}

#[test]
fn store_refused_home_page_keeps_both_paging_directions_bound() -> ResultTest {
    // The home has no order of its own; only its pages can be refused.
    refused_query_keeps_paging(browse::COMMAND_TYPE_RECENT, &[None])
}

#[test]
fn store_history_hotkey_with_home_selects_history() -> ResultTest {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    for busy in [false, true] {
        let (link, mut rx, outbox) = play_channel();
        outbox.bevy_store_home_initialize();
        if busy {
            link.store_browse("featured", "", 0, 0);
            assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
            reply(
                &outbox,
                page(250).encode().map_err(|error| format!("{error:?}"))?,
                CommandStatus::Accepted,
            );
            entry_tests::start_checkout_refresh(&link, &mut rx)?;
        }
        let mut app = store_app(App::new(), link)?;
        app.world_mut().non_send_mut::<HostOwner>().route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::new(11)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
                repeat: false,
            }],
            false,
        );
        if !busy {
            assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_RECENT);
            assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_BANNERS);
        }
        assert_eq!(command(&mut rx)?.command_type, 501);
        assert!(rx.try_recv().is_err());
        reply(&outbox, Vec::new(), CommandStatus::Rejected);
        if !busy {
            reply(&outbox, Vec::new(), CommandStatus::Rejected);
        }
        app.update();
        assert!(matches!(
            app.world().resource::<State>().page,
            Page::History
        ));
    }
    Ok(())
}

fn refused_query_keeps_paging(
    command_type: u32,
    changes: &[Option<(Kind, CommandStatus)>],
) -> ResultTest {
    let (link, mut rx, outbox) = play_channel();
    let recent = command_type == browse::COMMAND_TYPE_RECENT;
    if recent {
        outbox.bevy_store_home_initialize();
    } else {
        outbox.bevy_store_initialize();
    }
    link.store_set_open(true);
    let mut first = page(250);
    first.next = "featured-second".into();
    let initial = command(&mut rx)?;
    let query = |command: &ServerMechanicCommand| {
        assert_eq!(command.command_type, command_type);
        browse::Query::decode(&command.payload).map_err(|error| format!("{error:?}"))
    };
    let initial = query(&initial)?;
    let accept = |page: &browse::Page| -> ResultTest {
        reply(
            &outbox,
            page.encode().map_err(|error| format!("{error:?}"))?,
            CommandStatus::Accepted,
        );
        Ok(())
    };
    accept(&first)?;
    if recent {
        assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_BANNERS);
        reply(&outbox, Vec::new(), CommandStatus::Rejected);
    }
    let mut app = store_app(App::new(), link)?;
    click(&mut app, Kind::Page(1))?;
    assert_eq!(query(&command(&mut rx)?)?.cursor, first.next);
    let mut second = first.clone();
    second.next = "featured-third".into();
    accept(&second)?;
    app.update();

    for &change in changes {
        if let Some((action, status)) = change {
            click(&mut app, action)?;
            let proposed = query(&command(&mut rx)?)?;
            assert!(proposed.cursor.is_empty());
            assert_ne!(proposed, initial);
            // An accepted empty payload is a decode failure.
            reply(&outbox, Vec::new(), status);
            app.update();
        }
        for (step, cursor) in [(1, second.next.as_str()), (-1, initial.cursor.as_str())] {
            click(&mut app, Kind::Page(step))?;
            assert_eq!(
                query(&command(&mut rx)?)?,
                browse::Query {
                    cursor: cursor.into(),
                    ..initial.clone()
                }
            );
            reply(&outbox, Vec::new(), CommandStatus::Rejected);
            app.update();
        }
    }
    Ok(())
}

#[test]
fn store_buy_disabled_when_short() -> ResultTest {
    let (mut app, mut rx, _) = fixture(99)?;
    assert!(text(&mut app).contains("99"));
    let disabled = app
        .world_mut()
        .query::<(&Action, Option<&bevy::ui::InteractionDisabled>)>()
        .iter(app.world())
        .any(|(a, d)| a.kind == Kind::Buy && d.is_some());
    assert!(disabled);
    click(&mut app, Kind::Buy)?;
    assert!(app.world().resource::<State>().confirmation.is_none());
    assert!(rx.try_recv().is_err());
    Ok(())
}
#[test]
fn store_purchase_confirm_sends_intent() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    click(&mut app, Kind::Buy)?;
    assert!(rx.try_recv().is_err());
    assert!(
        text(&mut app)
            .contains("Do you want to buy the product \"Test product\" for 100 regular coins?")
    );
    click(&mut app, Kind::Confirm)?;
    let c = command(&mut rx)?;
    assert_eq!((c.capability, c.command_type), (154, 185));
    let purchase = wire::decode_purchase_request(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (
            purchase.offer_key.as_str(),
            purchase.price,
            purchase.catalog_revision.as_str()
        ),
        ("store:test", 100, "server-revision")
    );
    reply(&outbox, vec![], CommandStatus::Rejected);
    app.update();
    assert!(text(&mut app).contains("refused"));
    Ok(())
}
#[test]
fn store_purchase_receipt_explains_stale_quote() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    click(&mut app, Kind::Buy)?;
    click(&mut app, Kind::Confirm)?;
    let sent = command(&mut rx)?;
    assert_eq!((sent.capability, sent.command_type), (154, 185));
    reply(
        &outbox,
        wire::encode_purchase_result(&wire::StorePurchaseResult {
            code: wire::StorePurchaseCode::StaleQuote,
            order_id: None,
            operation_id: None,
        })
        .map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    app.update();
    assert!(text(&mut app).contains(
        "The price quote expired or the catalogue changed. Refresh the Store and review the new price."
    ));
    Ok(())
}
fn answer_coin_refresh(app: &mut App, rx: &mut Receiver, outbox: &Outbox) -> ResultTest {
    assert_eq!(command(rx)?.command_type, browse::COMMAND_TYPE);
    reply(
        outbox,
        page(150).encode().map_err(|error| format!("{error:?}"))?,
        CommandStatus::Accepted,
    );
    app.update();
    Ok(())
}

#[test]
fn store_unresolved_purchase_retries_with_original_bytes() -> ResultTest {
    for status in [CommandStatus::Rejected, CommandStatus::Accepted] {
        let (mut app, mut rx, outbox) = fixture(250)?;
        click(&mut app, Kind::Buy)?;
        click(&mut app, Kind::Confirm)?;
        let original = command(&mut rx)?;
        reply(&outbox, Vec::new(), status);
        app.update();
        let store_panel = |app: &App| -> Result<StorePanel, Box<dyn std::error::Error>> {
            Ok(app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .store_panel())
        };
        let unresolved = store_panel(&app)?;
        assert!(!unresolved.pending);
        assert_eq!(
            unresolved.confirmed_purchase.as_ref(),
            Some(&original.payload)
        );
        assert!(text(&mut app).contains("Retry purchase"));
        let retry = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| (action.kind == Kind::RetryPurchase).then_some(entity))
            .ok_or("retry action missing")?;
        app.world_mut().trigger(Activate { entity: retry });
        assert_eq!(command(&mut rx)?, original);
        app.world_mut().trigger(Activate { entity: retry });
        assert!(rx.try_recv().is_err());
        let request = wire::decode_purchase_request(&original.payload)
            .map_err(|error| format!("{error:?}"))?;
        reply(
            &outbox,
            wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some([7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7]),
                operation_id: Some(request.purchase_request_id),
            })
            .map_err(|error| format!("{error:?}"))?,
            CommandStatus::Accepted,
        );
        app.update();
        answer_coin_refresh(&mut app, &mut rx, &outbox)?;
        assert!(store_panel(&app)?.confirmed_purchase.is_none());
        assert!(!text(&mut app).contains("Retry purchase"));
        app.world_mut().trigger(Activate { entity: retry });
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(!link.store_retry_purchase_bound(&unresolved));
        assert!(!link.store_retry_purchase_bound(&link.store_panel()));
        assert!(rx.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn store_character_switch_attributes_self_gift_and_cosmetic_purchase_once() -> ResultTest {
    // audit row L12-210
    for status in [CommandStatus::Rejected, CommandStatus::Accepted] {
        let (mut app, mut rx, outbox) = fixture(250)?;
        click(&mut app, Kind::Buy)?;
        click(&mut app, Kind::Confirm)?;
        let original = command(&mut rx)?;
        reply(&outbox, Vec::new(), status);
        app.update();
        let store_panel = |app: &App| -> Result<StorePanel, Box<dyn std::error::Error>> {
            Ok(app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .store_panel())
        };
        let unresolved = store_panel(&app)?;
        assert!(!unresolved.pending);
        assert_eq!(
            unresolved.confirmed_purchase.as_ref(),
            Some(&original.payload)
        );
        assert!(text(&mut app).contains("Retry purchase"));
        let retry = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| (action.kind == Kind::RetryPurchase).then_some(entity))
            .ok_or("retry action missing")?;
        app.world_mut().trigger(Activate { entity: retry });
        assert_eq!(command(&mut rx)?, original);
        app.world_mut().trigger(Activate { entity: retry });
        assert!(rx.try_recv().is_err());
        let request = wire::decode_purchase_request(&original.payload)
            .map_err(|error| format!("{error:?}"))?;
        reply(
            &outbox,
            wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some([7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7]),
                operation_id: Some(request.purchase_request_id),
            })
            .map_err(|error| format!("{error:?}"))?,
            CommandStatus::Accepted,
        );
        app.update();
        answer_coin_refresh(&mut app, &mut rx, &outbox)?;
        assert!(store_panel(&app)?.confirmed_purchase.is_none());
        assert!(!text(&mut app).contains("Retry purchase"));
        app.world_mut().trigger(Activate { entity: retry });
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(!link.store_retry_purchase_bound(&unresolved));
        assert!(!link.store_retry_purchase_bound(&link.store_panel()));
        assert!(rx.try_recv().is_err());
    }
    Ok(())
}

fn write(app: &mut App, index: usize, words: &str) {
    for (field, mut value) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == index {
            *value = EditableText::new(words);
        }
    }
}
/// Opens the transfer window, fills it and presses Gift.
fn give(app: &mut App, recipient: &str, coins: u32) -> ResultTest {
    click(app, Kind::Transfer)?;
    let shown = text(app);
    assert!(shown.contains("Gift Tibia Coins"), "{shown}");
    assert!(shown.contains("Recipient:"), "{shown}");
    write(app, RECIPIENT, recipient);
    let source = app
        .world_mut()
        .query_filtered::<Entity, With<Amount>>()
        .iter(app.world())
        .next()
        .ok_or("amount of coins")?;
    app.world_mut().trigger(ValueChange {
        source,
        value: coins,
        is_final: true,
    });
    click(app, Kind::GiftControl(0))
}

#[test]
fn store_gift_panel() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    let mut gift = outbox.gift_test_driver()?;
    give(&mut app, "Recipient Name", 100)?;
    let c = gift.command(&mut rx)?;
    assert_eq!(
        (c.capability, c.kind),
        (
            oteryn_client_runtime::coin_transfer::CAPABILITY,
            oteryn_client_runtime::coin_transfer::COMMAND
        )
    );
    use oteryn_client_runtime::coin_transfer as transfer;
    let review = transfer::decode(&c.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (review.action, review.recipient.as_str(), review.amount),
        (1, "Recipient Name", 100)
    );
    gift.reply(
        CommandStatus::Accepted,
        transfer::encode_reply(r#"{"result":"recipient_not_found"}"#)
            .map_err(|e| format!("{e:?}"))?,
    )?;
    app.update();
    assert!(text(&mut app).contains("The recipient was not found. Check the full character name."));
    click(&mut app, Kind::Dismiss)?;
    give(&mut app, "Recipient Name", 100)?;
    assert_eq!(gift.command(&mut rx)?, c);
    let quote = serde_json::json!({"result":"ok","quote":"019a65f0-0000-7000-8000-000000000001","recipient":"Recipient NAME","amount":"100","transferable":"250","non_transferable":"0"});
    gift.reply(
        CommandStatus::Accepted,
        transfer::encode_reply(&quote.to_string()).map_err(|e| format!("{e:?}"))?,
    )?;
    app.update();
    // The quote repeats what the player asked for, so nothing is asked again.
    let confirmation = gift.command(&mut rx)?;
    let request = transfer::decode(&confirmation.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (request.action, request.recipient.as_str(), request.amount),
        (2, "Recipient NAME", 100)
    );
    gift.reply(CommandStatus::Rejected, vec![])?;
    app.update();
    assert!(
        text(&mut app)
            .contains("The server refused the gift request. Retry uses the same confirmation.")
    );
    click(&mut app, Kind::GiftControl(3))?;
    assert_eq!(gift.command(&mut rx)?.payload, confirmation.payload);
    let hex = request.operation.map(|byte| format!("{byte:02x}")).concat();
    let operation = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    let pending = serde_json::json!({
        "result": "ok", "operation": operation, "pending": true,
        "error": "insufficient_transferable"
    });
    gift.reply(
        CommandStatus::Accepted,
        transfer::encode_reply(&pending.to_string()).map_err(|e| format!("{e:?}"))?,
    )?;
    app.update();
    assert!(text(&mut app).contains("You do not have enough transferable coins for this gift."));
    Ok(())
}

include!("store_session_cases.rs");

#[test]
fn disabling_store_confirmation_submits_the_displayed_quote() -> ResultTest {
    let (mut app, mut rx, _) = fixture(250)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .confirm_store_purchase = false;
    click(&mut app, Kind::Buy)?;
    let quote = wire::decode_purchase_request(&command(&mut rx)?.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(quote.catalog_revision, "server-revision");
    assert_eq!(quote.price, 100);
    assert!(app.world().resource::<State>().confirmation.is_none());
    Ok(())
}

#[path = "extension_tests.rs"]
mod extension_tests;

#[test]
fn lane03_coin_purchase_refreshes_authoritative_balance() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    click(&mut app, Kind::Buy)?;
    click(&mut app, Kind::Confirm)?;
    let purchase = command(&mut rx)?;
    assert_eq!(purchase.command_type, wire::COMMAND_TYPE_STORE_PURCHASE);
    let id = wire::decode_purchase_request(&purchase.payload)
        .map_err(|error| format!("{error:?}"))?
        .purchase_request_id;
    reply(
        &outbox,
        wire::encode_purchase_result(&wire::StorePurchaseResult {
            code: wire::StorePurchaseCode::Accepted,
            order_id: Some(id),
            operation_id: Some(id),
        })
        .map_err(|error| format!("{error:?}"))?,
        CommandStatus::Accepted,
    );
    app.update();
    let refresh = rx.try_recv();
    assert!(
        matches!(refresh, Ok(PlayCommand::ServerMechanic(cmd)) if cmd.command_type == browse::COMMAND_TYPE)
    );
    reply(
        &outbox,
        page(150).encode().map_err(|error| format!("{error:?}"))?,
        CommandStatus::Accepted,
    );
    app.update();
    assert!(text(&mut app).contains("Coin balance: 150"));
    assert!(rx.try_recv().is_err());
    Ok(())
}

fn name_hireling(app: &mut App, name: &str) {
    write(app, HIRELING, name);
}
fn click_caption(app: &mut App, caption: &str) -> ResultTest {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or_else(|| format!("missing {caption}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn hireling_purchase_sends_the_chosen_sex() -> ResultTest {
    for (choices, words, sex) in [
        (vec!["Male"], "Sex: Male", 1),
        (vec!["Female"], "Sex: Female", 2),
        (vec!["Male", "Female"], "Sex: Female", 2),
    ] {
        let (mut app, mut rx, _) = specialized_store(false, "store:hireling:25440", "featured")?;
        assert!(!text(&mut app).contains("Sex (0 or 1)"));
        name_hireling(&mut app, "Morgan");
        for choice in &choices {
            click_caption(&mut app, choice)?;
        }
        click(&mut app, Kind::Buy)?;
        assert!(text(&mut app).contains(words), "{}", text(&mut app));
        click(&mut app, Kind::Confirm)?;
        let sent = command(&mut rx)?;
        let (purchase, hireling) = wire::decode_purchase_request_with_hireling(&sent.payload)
            .map_err(|error| format!("{error:?}"))?;
        let hireling = hireling.ok_or("hireling customization")?;
        assert_eq!(purchase.offer_key, "store:hireling:25440");
        assert_eq!(
            (hireling.name.as_deref(), hireling.sex),
            (Some("Morgan"), Some(sex))
        );
    }
    Ok(())
}

#[test]
fn hireling_purchase_without_a_sex_sends_nothing() -> ResultTest {
    let (mut app, mut rx, _) = specialized_store(false, "store:hireling:25440", "featured")?;
    name_hireling(&mut app, "Morgan");
    click(&mut app, Kind::Buy)?;
    // Buying may stop at either step; no purchase command leaves the client.
    let confirmed = click(&mut app, Kind::Confirm).is_ok();
    assert!(rx.try_recv().is_err(), "confirmed: {confirmed}");
    Ok(())
}
