//! Store behaviour around a purchase: the bought product, the balance and the locks.
use super::*;

fn enabled(app: &mut App, kind: Kind) -> Option<bool> {
    app.world_mut()
        .query::<(&Action, Has<InteractionDisabled>)>()
        .iter(app.world())
        .find_map(|(action, disabled)| (action.kind == kind).then_some(!disabled))
}

/// Every button with this action; History and Coin history show both a tab and a refresh.
fn all_enabled(app: &mut App, kind: Kind) -> Vec<bool> {
    app.world_mut()
        .query::<(&Action, Has<InteractionDisabled>)>()
        .iter(app.world())
        .filter(|(action, _)| action.kind == kind)
        .map(|(_, disabled)| !disabled)
        .collect()
}

fn edit(app: &mut App, index: usize, value: &str) {
    let world = app.world_mut();
    for (field, mut text) in world.query::<(&Field, &mut EditableText)>().iter_mut(world) {
        if field.0 == index {
            *text = EditableText::new(value);
        }
    }
}

fn fields(app: &App) -> [String; 5] {
    app.world().resource::<State>().fields.clone()
}

fn product(key: &str, title: &str, price: u64) -> browse::Product {
    let mut product = page(0).products.remove(0);
    product.offer.offer_key = key.into();
    product.offer.title = title.into();
    product.offer.price = price;
    product
}

fn stock(total: u64, products: Vec<browse::Product>) -> browse::Page {
    browse::Page {
        products,
        ..page(total)
    }
}

/// Buys the chosen product and returns the exact request that left the client.
fn buy(
    app: &mut App,
    rx: &mut Receiver,
) -> Result<wire::StorePurchaseRequest, Box<dyn std::error::Error>> {
    click(app, Kind::Buy)?;
    click(app, Kind::Confirm)?;
    let sent = command(rx)?;
    wire::decode_purchase_request_with_hireling(&sent.payload)
        .map(|(request, _)| request)
        .map_err(|error| format!("{error:?}").into())
}

fn settle(outbox: &Outbox, id: [u8; 16], code: wire::StorePurchaseCode) -> ResultTest {
    let accepted = (code == wire::StorePurchaseCode::Accepted).then_some(id);
    reply(
        outbox,
        wire::encode_purchase_result_selected(
            true,
            &wire::StorePurchaseResult {
                code,
                order_id: accepted,
                operation_id: accepted,
            },
        )
        .map_err(|error| format!("{error:?}"))?,
        CommandStatus::Accepted,
    );
    Ok(())
}

/// The second page of Cosmetics, holding two products and a third page behind it.
fn second_page() -> Result<(App, Receiver, Outbox, browse::Query), Box<dyn std::error::Error>> {
    let (mut app, mut rx, outbox) = fixture(250)?;
    link(&app)?.store_browse("cosmetics", "", 2, 0);
    query(&mut rx)?;
    let mut first = page(250);
    first.next = "second".into();
    accept(&outbox, &first)?;
    app.update();
    click(&mut app, Kind::Page(1))?;
    let shown = query(&mut rx)?;
    assert_eq!(shown.cursor, "second");
    accept(&outbox, &two_products(250))?;
    app.update();
    Ok((app, rx, outbox, shown))
}

fn two_products(total: u64) -> browse::Page {
    let mut both = stock(
        total,
        vec![
            product("store:first", "First product", 5),
            product("store:second", "Second product", 10),
        ],
    );
    both.next = "third".into();
    both
}

#[test]
fn crv10_store_purchase_keeps_the_bought_product_selected() -> ResultTest {
    for still_sold in [true, false] {
        let (mut app, mut rx, outbox, shown) = second_page()?;
        click(&mut app, Kind::Product(1))?;
        let bought = buy(&mut app, &mut rx)?;
        assert_eq!(bought.offer_key, "store:second");
        settle(
            &outbox,
            bought.purchase_request_id,
            wire::StorePurchaseCode::Accepted,
        )?;
        app.update();
        assert_eq!(query(&mut rx)?, shown, "the shown page is read again");
        let mut again = two_products(240);
        // A new product ahead of the bought one must not take its place.
        again
            .products
            .insert(0, product("store:new", "New product", 1));
        if !still_sold {
            again
                .products
                .retain(|product| product.offer.offer_key != "store:second");
        }
        accept(&outbox, &again)?;
        app.update();
        let panel = link(&app)?.store_panel();
        assert!(text(&mut app).contains("Coin balance: 240"));
        assert_eq!(panel.browser.cursors, ["", "second"]);
        if still_sold {
            let quote = panel.catalogue.ok_or("the bought product")?;
            assert_eq!(quote.offers[0].offer_key, "store:second");
            assert!(text(&mut app).contains("› Second product"));
        } else {
            assert!(panel.catalogue.is_none(), "another product took its place");
            // Only the open category is marked; no product is.
            let shown = text(&mut app);
            let marked: Vec<_> = shown.lines().filter(|line| line.contains("› ")).collect();
            assert_eq!(marked, ["› Cosmetics"]);
            assert_ne!(enabled(&mut app, Kind::Buy), Some(true));
        }
        assert!(rx.try_recv().is_err(), "one purchase reads the page once");
    }
    Ok(())
}

#[test]
fn crv10_store_left_history_opens_products_again() -> ResultTest {
    for leave in [Kind::Products, Kind::Ledger(false), Kind::Close] {
        let (mut app, mut rx, outbox) = fixture(250)?;
        click(&mut app, Kind::History(false))?;
        assert_eq!(command(&mut rx)?.command_type, 501);
        outbox.bevy_purchase_history_reply(&ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            payload: Vec::new(),
        });
        app.update();
        click(&mut app, leave)?;
        if leave != Kind::Close {
            command(&mut rx)?;
            refuse(&mut app, &outbox);
            if leave == Kind::Ledger(false) {
                assert!(app.world().resource::<State>().page == Page::Ledger);
            }
            click(&mut app, Kind::Close)?;
        }
        app.update();
        link(&app)?.store_set_open(true);
        app.update();
        assert!(
            app.world().resource::<State>().page == Page::Products,
            "{leave:?}"
        );
    }
    Ok(())
}

fn name_page() -> browse::Page {
    stock(
        250,
        vec![
            product("store:other", "Character Name Change (other)", 10),
            product(
                wire::CHARACTER_NAME_CHANGE_OFFER,
                "Character Name Change",
                250,
            ),
        ],
    )
}

fn check_name(app: &mut App, rx: &mut Receiver, outbox: &Outbox, name: &str) -> ResultTest {
    edit(app, 4, name);
    click(app, Kind::ValidateName)?;
    let check = command(rx)?;
    assert_eq!(check.command_type, wire::COMMAND_TYPE_NAME_INPUT);
    assert_eq!(check.payload, name.as_bytes());
    reply(outbox, vec![1], CommandStatus::Accepted);
    app.update();
    Ok(())
}

#[test]
fn crv10_store_name_change_tab_buys_the_checked_name() -> ResultTest {
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_name_initialize();
    play.store_set_open(true);
    query(&mut rx)?;
    accept(&outbox, &page(250))?;
    let mut app = store_app(App::new(), play)?;
    search(&mut app, "Sword")?;
    query(&mut rx)?;
    accept(&outbox, &page(250))?;
    app.update();

    click(&mut app, Kind::NameChange)?;
    // The offer is not on the shown page, so the tab asks for it by its stable key.
    assert_eq!(query(&mut rx)?.search, wire::CHARACTER_NAME_CHANGE_OFFER);
    assert_ne!(enabled(&mut app, Kind::Buy), Some(true));
    accept(&outbox, &name_page())?;
    app.update();
    assert!(app.world().resource::<State>().page == Page::NameChange);
    assert_ne!(enabled(&mut app, Kind::Buy), Some(true), "unchecked name");
    check_name(&mut app, &mut rx, &outbox, "Aldric Vale")?;
    assert_eq!(enabled(&mut app, Kind::Buy), Some(true));
    let bought = buy(&mut app, &mut rx)?;
    assert_eq!(bought.offer_key, wire::CHARACTER_NAME_CHANGE_OFFER);
    assert_eq!(bought.requested_name.as_deref(), Some("Aldric Vale"));
    settle(
        &outbox,
        bought.purchase_request_id,
        wire::StorePurchaseCode::Accepted,
    )?;
    app.update();
    query(&mut rx)?;
    accept(&outbox, &name_page())?;
    app.update();

    // Products shows the player's own search again, not the offer key.
    click(&mut app, Kind::Products)?;
    assert_eq!(query(&mut rx)?.search, "Sword");
    assert_eq!(fields(&app)[3], "Sword");
    Ok(())
}

#[test]
fn crv10_store_search_from_home_looks_through_every_product() -> ResultTest {
    for action in [Kind::Search, Kind::Sort(1)] {
        let (mut app, mut rx, outbox) = recent_fixture()?;
        edit(&mut app, 3, "Sword");
        click(&mut app, action)?;
        let sent = query(&mut rx)?;
        assert_eq!(
            (sent.category.as_str(), sent.search.as_str()),
            ("featured", "Sword")
        );
        accept(&outbox, &page(250))?;
        app.update();
        assert!(!text(&mut app).contains("Recent offers"));
    }
    Ok(())
}

#[test]
fn crv10_store_reads_the_balance_after_a_paid_undelivered_purchase() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    outbox.bevy_store_paid_awaiting();
    app.update();
    let bought = buy(&mut app, &mut rx)?;
    let frozen = link(&app)?.store_panel();
    settle(
        &outbox,
        bought.purchase_request_id,
        wire::StorePurchaseCode::PaidAwaitingDelivery,
    )?;
    let notice = link(&app)?.store_panel().feedback.ok_or("paid notice")?;
    app.update();
    query(&mut rx)?;
    accept(&outbox, &page(150))?;
    app.update();
    assert!(text(&mut app).contains("Coin balance: 150"));
    assert!(text(&mut app).contains(&notice), "{}", text(&mut app));
    let panel = link(&app)?.store_panel();
    // The purchase is not settled: its bytes and its quote stay frozen.
    assert_eq!(panel.confirmed_purchase, frozen.confirmed_purchase);
    assert_eq!(panel.catalogue, frozen.catalogue);
    assert!(rx.try_recv().is_err());
    let original = frozen.confirmed_purchase.ok_or("frozen purchase")?;
    click(&mut app, Kind::RetryPurchase)?;
    assert_eq!(command(&mut rx)?.payload, original);
    Ok(())
}

#[test]
fn crv10_store_reads_the_balance_after_the_hireling_answer() -> ResultTest {
    use oteryn_client_runtime::server_modal::{Answer, Dialog, Reply};
    for (button_id, choice_id, refreshed) in [(1, Some(1), true), (2, None, false)] {
        let (mut app, mut rx, outbox) =
            specialized_store(false, "store:hireling:25438", "featured")?;
        name_hireling(&mut app, "Morgan");
        buy(&mut app, &mut rx)?;
        reply(
            &outbox,
            Reply::Dialog(Dialog {
                id: 42,
                title: "Choose a Hireling".into(),
                message: "Select a hireling below".into(),
                choices: vec![(1, "Alex".into())],
                buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
                default_button: Some(1),
                cancel_button: Some(2),
                image: None,
            })
            .encode()?,
            CommandStatus::Accepted,
        );
        app.update();
        assert!(rx.try_recv().is_err());
        outbox.bevy_store_modal_answered(Answer {
            dialog_id: 42,
            button_id,
            choice_id,
        });
        app.update();
        assert_eq!(rx.try_recv().is_ok(), refreshed, "button {button_id}");
    }
    Ok(())
}

#[test]
fn crv10_store_reads_the_balance_after_a_completed_gift() -> ResultTest {
    use oteryn_client_runtime::coin_transfer as transfer;
    for pending in [false, true] {
        let (mut app, mut rx, outbox) = fixture(250)?;
        let mut gift = outbox.gift_test_driver()?;
        click(&mut app, Kind::Gift)?;
        edit(&mut app, 0, "Recipient Name");
        edit(&mut app, 1, "100");
        click(&mut app, Kind::GiftControl(0))?;
        gift.command(&mut rx)?;
        let quote = serde_json::json!({"result":"ok","quote":"019a65f0-0000-7000-8000-000000000001","recipient":"Recipient Name","amount":"100","transferable":"250","non_transferable":"0"});
        gift.reply(
            CommandStatus::Accepted,
            transfer::encode_reply(&quote.to_string()).map_err(|error| format!("{error:?}"))?,
        )?;
        app.update();
        click(&mut app, Kind::GiftControl(1))?;
        let sent = gift.command(&mut rx)?;
        let request = transfer::decode(&sent.payload).map_err(|error| format!("{error:?}"))?;
        let hex = request.operation.map(|byte| format!("{byte:02x}")).concat();
        let operation = format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        );
        let answer = if pending {
            serde_json::json!({"result":"ok","operation":operation,"pending":true})
        } else {
            serde_json::json!({"result":"ok","operation":operation,"pending":false,"receipt":{"receipt":{"amount":"100","transferable_after":"150","non_transferable_after":"0","occurred_at":"2026-12-22T10:00:00Z"}}})
        };
        gift.reply(
            CommandStatus::Accepted,
            transfer::encode_reply(&answer.to_string()).map_err(|error| format!("{error:?}"))?,
        )?;
        let receipt = link(&app)?.store_panel().gift.receipt;
        app.update();
        if pending {
            assert!(rx.try_recv().is_err(), "nothing was debited yet");
            continue;
        }
        query(&mut rx)?;
        accept(&outbox, &page(150))?;
        app.update();
        assert!(text(&mut app).contains("Coin balance: 150"));
        assert!(text(&mut app).contains(&receipt));
        assert!(rx.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn crv10_store_entries_do_not_move_to_another_product() -> ResultTest {
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_specialize(false, true);
    play.store_set_open(true);
    query(&mut rx)?;
    accept(
        &outbox,
        &stock(
            250,
            vec![
                product("store:hireling:25440", "Hireling", 150),
                product("store:hireling:25438", "Hireling name change", 100),
            ],
        ),
    )?;
    let mut app = store_app(App::new(), play)?;
    edit(&mut app, 0, "Morgan");
    edit(&mut app, 2, "019a65f0-0000-7000-8000-000000000001");
    click(&mut app, Kind::HirelingSex(1))?;
    assert_eq!(fields(&app)[0], "Morgan");
    // Choosing the same product again keeps what was typed.
    click(&mut app, Kind::Product(0))?;
    assert_eq!(fields(&app)[0], "Morgan");
    click(&mut app, Kind::Product(1))?;
    let kept = fields(&app);
    assert_eq!([&kept[0], &kept[1], &kept[2]], ["", "", ""]);
    Ok(())
}

#[test]
fn crv10_store_token_switch_is_offered_only_where_tokens_pay() -> ResultTest {
    for (category, offered) in [("featured", false), ("cosmetics.outfits", true)] {
        let (mut app, mut rx, outbox) =
            specialized_store(true, "store:outfit:field-surgeon", category)?;
        assert_eq!(command(&mut rx)?.command_type, 6187);
        refuse(&mut app, &outbox);
        // The balance itself can always be read again.
        assert_eq!(enabled(&mut app, Kind::TokenPayment), Some(true));
        click(&mut app, Kind::TokenPayment)?;
        assert_eq!(command(&mut rx)?.command_type, 6187);
        reply(
            &outbox,
            250_u64.to_le_bytes().to_vec(),
            CommandStatus::Accepted,
        );
        app.update();
        assert_eq!(
            enabled(&mut app, Kind::TokenPayment),
            Some(offered),
            "{category}"
        );
    }
    Ok(())
}

#[test]
fn crv10_store_controls_wait_for_the_running_request() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    let mut gift = outbox.gift_test_driver()?;
    click(&mut app, Kind::Gift)?;
    edit(&mut app, 0, "Recipient Name");
    edit(&mut app, 1, "100");
    click(&mut app, Kind::GiftControl(0))?;
    gift.command(&mut rx)?;
    show_tab(&mut app, Page::Products);
    for kind in [
        Kind::Search,
        Kind::ClearSearch,
        Kind::Sort(1),
        Kind::Category(2),
        Kind::Product(0),
        Kind::Buy,
    ] {
        assert_eq!(enabled(&mut app, kind), Some(false), "gift, {kind:?}");
    }
    show_tab(&mut app, Page::History);
    assert_eq!(all_enabled(&mut app, Kind::History(false)), [false, false]);

    let (mut app, mut rx, _) = fixture(250)?;
    link(&app)?.store_refresh_products();
    query(&mut rx)?;
    show_tab(&mut app, Page::Gift);
    assert_eq!(enabled(&mut app, Kind::GiftControl(0)), Some(false));
    show_tab(&mut app, Page::History);
    assert_eq!(all_enabled(&mut app, Kind::History(false)), [false, false]);
    Ok(())
}

#[test]
fn crv10_store_completed_notice_ends_with_the_next_choice() -> ResultTest {
    for next in [
        Kind::Product(0),
        Kind::Category(2),
        Kind::Search,
        Kind::Products,
        Kind::Ledger(false),
    ] {
        let (mut app, mut rx, outbox, _) = second_page()?;
        click(&mut app, Kind::Product(1))?;
        let bought = buy(&mut app, &mut rx)?;
        settle(
            &outbox,
            bought.purchase_request_id,
            wire::StorePurchaseCode::Accepted,
        )?;
        app.update();
        query(&mut rx)?;
        accept(&outbox, &two_products(240))?;
        app.update();
        // Reading the balance is not the player's next choice.
        assert!(text(&mut app).contains("Purchase completed."), "{next:?}");
        click(&mut app, next)?;
        assert!(!text(&mut app).contains("Purchase completed."), "{next:?}");
    }
    Ok(())
}

#[test]
fn crv10_store_background_token_read_keeps_the_earlier_message() -> ResultTest {
    const REFUSED: &str = "Store browse refused; refresh the page";
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_specialize(true, false);
    play.store_set_open(true);
    query(&mut rx)?;
    let mut app = store_app(App::new(), play)?;
    refuse(&mut app, &outbox);
    assert_eq!(command(&mut rx)?.command_type, 6187);
    app.update();
    assert!(text(&mut app).contains(REFUSED), "{}", text(&mut app));
    reply(
        &outbox,
        250_u64.to_le_bytes().to_vec(),
        CommandStatus::Accepted,
    );
    app.update();
    assert!(text(&mut app).contains(REFUSED), "{}", text(&mut app));
    assert!(text(&mut app).contains("Cosmetic Tokens (this character): 250"));
    let console = link(&app)?.chat_panel().console;
    let notices = console.notices.text(console.filters, console.display);
    assert_eq!(notices.matches(REFUSED).count(), 1, "{notices}");
    Ok(())
}

#[test]
fn crv10_store_checkout_during_a_request_reads_the_balance_afterwards() -> ResultTest {
    use std::time::{Duration, Instant};
    let (mut app, mut rx, outbox) = fixture(250)?;
    link(&app)?.store_browse("cosmetics", "", 0, 0);
    query(&mut rx)?;
    finish_checkout(link(&app)?)?;
    // The worker reaches the busy Store before the running request is answered.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !link(&app)?.store_panel().balance_refresh {
        if Instant::now() >= deadline {
            return Err("the finished checkout never reached the busy Store".into());
        }
        std::thread::yield_now();
    }
    accept(&outbox, &page(250))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let refresh = loop {
        app.update();
        match rx.try_recv() {
            Ok(command) => break Some(command),
            Err(_) if Instant::now() < deadline => std::thread::yield_now(),
            Err(_) => break None,
        }
    };
    let Some(PlayCommand::ServerMechanic(refresh)) = refresh else {
        return Err("the finished checkout never refreshed the Store".into());
    };
    let refresh = browse::Query::decode(&refresh.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(refresh.category, "cosmetics");
    accept(&outbox, &page(500))?;
    app.update();
    assert!(text(&mut app).contains("Coin balance: 500"));
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn crv10_store_checkout_keeps_store_home() -> ResultTest {
    let (mut app, mut rx, outbox) = recent_fixture()?;
    let refresh = checkout_refresh(link(&app)?, &mut rx)?;
    assert_eq!(refresh.command_type, browse::COMMAND_TYPE_RECENT);
    accept(&outbox, &page(500))?;
    app.update();
    let shown = text(&mut app);
    assert!(shown.contains("Recent offers"));
    assert!(shown.contains("Coin balance: 500"));
    Ok(())
}

#[test]
fn crv10_store_purchase_settles_after_an_abandoned_inbox_read() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    link(&app)?.store_inbox_set_open(true);
    let mut asked = false;
    while let Ok(sent) = rx.try_recv() {
        asked |= matches!(sent, PlayCommand::ServerMechanic(command)
            if command.command_type == wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    }
    assert!(asked, "the Store Inbox was read");
    outbox.bevy_store_cancel_activity();
    link(&app)?.store_inbox_set_open(false);
    app.update();
    if link(&app)?.store_panel().catalogue.is_none() {
        link(&app)?.store_refresh_products();
        query(&mut rx)?;
        accept(&outbox, &page(250))?;
        app.update();
    }
    let bought = buy(&mut app, &mut rx)?;
    settle(
        &outbox,
        bought.purchase_request_id,
        wire::StorePurchaseCode::Accepted,
    )?;
    let panel = link(&app)?.store_panel();
    assert!(!panel.pending);
    assert!(
        panel.confirmed_purchase.is_none(),
        "the settled purchase stayed locked"
    );
    assert_eq!(
        panel.purchase.map(|purchase| purchase.code),
        Some(wire::StorePurchaseCode::Accepted)
    );
    Ok(())
}

/// Tokens were chosen, so a balance read must never turn the next purchase into coins.
#[test]
fn crv10_store_balance_read_keeps_the_token_payment() -> ResultTest {
    const OFFER: &str = "store:outfit:field-surgeon";
    for (category, payable) in [("cosmetics.outfits", true), ("featured", false)] {
        let (mut app, mut rx, outbox) = specialized_store(true, OFFER, "cosmetics.outfits")?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .confirm_store_purchase = false;
        assert_eq!(command(&mut rx)?.command_type, 6187);
        reply(
            &outbox,
            250_u64.to_le_bytes().to_vec(),
            CommandStatus::Accepted,
        );
        app.update();
        click(&mut app, Kind::TokenPayment)?;
        link(&app)?.store_reload_page();
        query(&mut rx)?;
        let mut again = stock(240, vec![product(OFFER, "Field Surgeon", 100)]);
        again.products[0].category = category.into();
        accept(&outbox, &again)?;
        app.update();
        if payable {
            click(&mut app, Kind::Buy)?;
            let sent = command(&mut rx)?;
            assert_eq!(sent.command_type, wire::cosmetic_tokens::PURCHASE);
        } else {
            assert!(link(&app)?.store_panel().catalogue.is_none());
            assert_ne!(enabled(&mut app, Kind::Buy), Some(true));
        }
        assert!(rx.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn crv10_store_cancelled_purchase_does_not_show_the_old_result() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    for repeat in [false, true] {
        if repeat {
            click(&mut app, Kind::Product(0))?;
            click(&mut app, Kind::Buy)?;
            click(&mut app, Kind::Cancel)?;
            assert!(!text(&mut app).contains("Purchase completed."));
        }
        let bought = buy(&mut app, &mut rx)?;
        settle(
            &outbox,
            bought.purchase_request_id,
            wire::StorePurchaseCode::Accepted,
        )?;
        app.update();
        query(&mut rx)?;
        accept(&outbox, &page(250))?;
        app.update();
        assert!(text(&mut app).contains("Purchase completed."));
    }
    Ok(())
}

/// The name offer, selected from the start on a Store that checks names.
fn name_store(shown: &browse::Page) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_name_initialize();
    play.store_set_open(true);
    query(&mut rx)?;
    accept(&outbox, shown)?;
    Ok((store_app(App::new(), play)?, rx, outbox))
}

#[test]
fn crv10_store_name_change_does_not_take_over_the_gift_recipient() -> ResultTest {
    let mut shown = name_page();
    shown.products.remove(0);
    let (mut app, _rx, _outbox) = name_store(&shown)?;
    click(&mut app, Kind::Gift)?;
    edit(&mut app, 0, "Recipient Name");
    edit(&mut app, 1, "1");
    click(&mut app, Kind::NameChange)?;
    let kept = fields(&app);
    assert_eq!([&kept[0], &kept[1], &kept[2]], ["", "", ""]);
    Ok(())
}

#[test]
fn crv10_store_closed_during_the_name_lookup_reopens_with_products() -> ResultTest {
    let (mut app, mut rx, outbox) = name_store(&page(250))?;
    click(&mut app, Kind::NameChange)?;
    assert_eq!(query(&mut rx)?.search, wire::CHARACTER_NAME_CHANGE_OFFER);
    link(&app)?.store_set_open(false);
    app.update();
    link(&app)?.store_set_open(true);
    app.update();
    assert!(rx.try_recv().is_err(), "the lookup is still running");
    accept(&outbox, &name_page())?;
    assert!(link(&app)?.store_panel().catalogue.is_none());
    app.update();
    let products = query(&mut rx)?;
    assert_eq!(
        (products.category.as_str(), products.search.as_str()),
        ("featured", "")
    );
    accept(&outbox, &page(250))?;
    app.update();
    assert!(text(&mut app).contains("Test product"));
    assert!(!text(&mut app).contains("Character Name Change (other)"));
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn store_says_why_a_paid_service_was_refused_and_allows_another_purchase() -> ResultTest {
    let (mut app, mut rx, outbox) = fixture(250)?;
    outbox.bevy_store_refusal_reason();
    app.update();
    buy(&mut app, &mut rx)?;
    let reason = wire::StoreRefusalReason::NameUnavailable;
    reply(
        &outbox,
        wire::encode_refused_purchase(reason),
        CommandStatus::Accepted,
    );
    app.update();
    query(&mut rx)?;
    accept(&outbox, &page(250))?;
    app.update();
    let notice = oteryn_client_ui::store_refusal_reason::notice(reason);
    assert!(text(&mut app).contains(notice), "{}", text(&mut app));
    assert!(link(&app)?.store_panel().confirmed_purchase.is_none());
    buy(&mut app, &mut rx)?;
    Ok(())
}
