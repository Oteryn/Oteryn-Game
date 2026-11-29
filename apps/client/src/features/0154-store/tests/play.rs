use crate::play::play_channel;

#[test]
fn store_paid_confirmation_reappears_in_a_new_mailbox() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{cui3::store as wire, server_mechanic::ServerMechanicResponse};
    use oteryn_client_ui::store::StoreReentry;
    let reply = |command_id, payload| ServerMechanicResponse {
        command_id, payload, server_sequence: command_id, status: oteryn_session::CommandStatus::Accepted,
    };
    let reentry = StoreReentry::default();
    let buyer = reentry.character([1; 16]);
    let (link, mut original, outbox) = play_channel();
    outbox.bind_store_recovery(buyer.clone());
    outbox.store_initialize(true, false);
    assert!(link.store_category("consumables.exercise-weapons"));
    assert!(matches!(original.try_recv()?, PlayCommand::ServerMechanic(command) if command.command_type == wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE));
    let page = wire::StoreCataloguePage {
        catalog_revision: "test-revision".into(), next_page_cursor: String::new(), total_coins: 25,
        transferable_coins: 25, offers: vec![wire::StoreOffer {
            offer_key: "store:exercise-sword".into(), title: "Exercise Sword".into(), price: 25, currency: "TIBIA_COIN".into(),
        }],
    };
    outbox.store_result(&reply(1, wire::encode_catalogue_page(&page).map_err(|error| format!("{error:?}"))?));
    assert!(link.store_confirm_purchase(&page, "", "", ""));
    let PlayCommand::ServerMechanic(confirmed) = original.try_recv()? else { return Err("native confirmation missing".into()) };
    let request = wire::decode_purchase_request(&confirmed.payload).map_err(|error| format!("{error:?}"))?;
    let pending = wire::StorePurchaseResult {
        code: wire::StorePurchaseCode::Pending,
        order_id: Some([7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7]),
        operation_id: Some(request.purchase_request_id),
    };
    outbox.store_result(&reply(2, wire::encode_purchase_result(&pending).map_err(|error| format!("{error:?}"))?));
    drop((link, outbox));

    let (other, _, other_outbox) = play_channel();
    other_outbox.bind_store_recovery(reentry.character([2; 16]));
    other_outbox.store_initialize(true, false);
    assert!(other.store_panel().confirmed_purchase.is_none());

    let (link, mut fresh, fresh_outbox) = play_channel();
    fresh_outbox.bind_store_recovery(buyer.clone());
    fresh_outbox.store_initialize(true, false);
    link.store_set_open(true);
    assert!(fresh.try_recv().is_err());
    assert_eq!(link.store_panel().purchase.as_ref(), Some(&pending));
    assert!(link.store_retry_purchase_bound(&link.store_panel()));
    assert!(matches!(fresh.try_recv()?, PlayCommand::ServerMechanic(command) if command == confirmed));
    let completed = wire::StorePurchaseResult { code: wire::StorePurchaseCode::Accepted, ..pending };
    fresh_outbox.store_result(&reply(1, wire::encode_purchase_result(&completed).map_err(|error| format!("{error:?}"))?));

    let (link, _, final_outbox) = play_channel();
    final_outbox.bind_store_recovery(buyer);
    final_outbox.store_initialize(true, false);
    assert!(link.store_panel().confirmed_purchase.is_none());
    Ok(())
}

#[test]
fn cosmetic_token_balance_uses_real_store_input_queue() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut incoming, outbox) = play_channel();
    outbox.store_initialize(true, false);
    outbox.store_tokens_initialize(true);
    link.store_request(6187, vec![]);
    let command = incoming.try_recv()?;
    assert!(
        matches!(command, crate::combat_input::PlayCommand::ServerMechanic(c) if c.capability == 479 && c.command_type == 6187)
    );
    use oteryn_client_runtime::{
        cui3::store::*,
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };
    outbox.store_result(&ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: 870_u64.to_le_bytes().to_vec(),
    });
    assert_eq!(link.store_panel().cosmetic_tokens, Some(870));
    link.store_browse("cosmetics.outfits", "", 0, 0);
    assert!(
        matches!(incoming.try_recv(), Ok(crate::combat_input::PlayCommand::ServerMechanic(c)) if c.command_type == browse::COMMAND_TYPE)
    );
    let page = browse::Page {
        categories: vec![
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
            category: "cosmetics.outfits".into(),
            revision: "reference-revision".into(),
            artwork: browse::Artwork {
                kind: 2,
                looks: [1814, 1815],
            },
            offer: StoreOffer {
                offer_key: "store:outfit:field-surgeon".into(),
                title: "Field Surgeon (full outfit)".into(),
                price: 870,
                currency: "TIBIA_COIN".into(),
            },
        }],
        next: String::new(),
        total: 1000,
        transferable: 0,
        transferable_known: false,
    };
    outbox.store_result(&ServerMechanicResponse {
        command_id: 2,
        status: CommandStatus::Accepted,
        server_sequence: 2,
        payload: page.encode().map_err(|e| format!("{e:?}"))?,
    });
    assert!(link.store_payment(true));
    let quote = oteryn_client_ui::store::confirmation_quote(&link.store_panel())
        .ok_or("displayed quote")?;
    assert_eq!(quote.offers[0].currency, "COSMETIC_TOKEN");
    assert!(link.store_confirm_purchase(&quote, "", "", ""));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = incoming.try_recv()? else {
        return Err("wrong queue command".into());
    };
    assert_eq!((command.capability, command.command_type), (479, 6188));
    let request = decode_purchase_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (request.price, request.currency.as_str()),
        (870, "COSMETIC_TOKEN")
    );
    assert!(
        !link.store_payment(false),
        "an uncertain confirmed payment cannot change currency"
    );
    outbox.store_result(&ServerMechanicResponse {
        command_id: 3,
        status: CommandStatus::Accepted,
        server_sequence: 3,
        payload: encode_purchase_result(&StorePurchaseResult {
            code: StorePurchaseCode::Accepted,
            order_id: Some(request.purchase_request_id),
            operation_id: Some(request.purchase_request_id),
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    assert!(link.store_panel().token_balance_refresh);
    link.store_request(6187, vec![]);
    assert!(incoming.try_recv().is_ok());
    outbox.store_result(&ServerMechanicResponse {
        command_id: 4,
        status: CommandStatus::Accepted,
        server_sequence: 4,
        payload: 0_u64.to_le_bytes().to_vec(),
    });
    assert_eq!(link.store_panel().cosmetic_tokens, Some(0));
    assert!(
        oteryn_client_ui::store::panel_text(&link.store_panel())
            .contains("Cosmetic Tokens (this character): 0")
    );
    Ok(())
}

#[test]
fn store_hireling_confirmation_queues_server_modal_selection()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cui3::store::*;
    let (link, mut commands, outbox) = play_channel();
    outbox.store_initialize(true, true);
    let page = StoreCataloguePage {
        catalog_revision: "revision".into(),
        offers: vec![StoreOffer {
            offer_key: "store:hireling:25438".into(),
            title: "Name Change".into(),
            price: 250,
            currency: "TIBIA_COIN".into(),
        }],
        next_page_cursor: String::new(),
        total_coins: 1000,
        transferable_coins: 0,
    };
    crate::play::mailbox::lock(&link.mailbox).store.catalogue = Some(page.clone());
    assert!(link.store_confirm_purchase(&page, "Morgan", "1", ""));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("modal command".into());
    };
    assert_eq!((command.capability, command.command_type), (450, 6196));
    let (_, custom) =
        decode_purchase_request_with_hireling(&command.payload).map_err(|_| "request")?;
    assert_eq!(custom.and_then(|c| c.name), Some("Morgan".into()));
    let answer = oteryn_client_runtime::server_modal::Answer {
        dialog_id: 42,
        button_id: 1,
        choice_id: Some(1),
    };
    let dialog = oteryn_client_runtime::server_modal::Dialog {
        id: 42,
        title: "Choose a Hireling".into(),
        message: "Select a hireling below".into(),
        choices: vec![(1, "Alex".into())],
        buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
        default_button: None,
        cancel_button: Some(2),
        image: None,
    };
    outbox.store_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: oteryn_client_runtime::server_modal::Reply::Dialog(dialog).encode()?,
        },
    );
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .store
            .confirmed_purchase
            .is_some()
    );
    outbox.store_modal_answered(oteryn_client_runtime::server_modal::Answer {
        dialog_id: 43,
        ..answer
    });
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .store
            .confirmed_purchase
            .is_some()
    );
    outbox.store_modal_answered(answer);
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .store
            .confirmed_purchase
            .is_none()
    );
    Ok(())
}
#[test]
fn store_panel_opens_and_sends() {
    let (link, mut rx, outbox) = play_channel();
    outbox.store_initialize(true, false);
    link.store_request(183, vec![]);
    assert!(matches!(
        rx.try_recv(),
        Ok(crate::combat_input::PlayCommand::ServerMechanic(_))
    ));
}

use crate::play::feature_0154_store::view::native;

#[test]
fn native_store_confirmation_and_server_quote() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cui3::store::*;
    let mut p = oteryn_client_ui::store::StorePanel {
        selected: true,
        catalogue: Some(StoreCataloguePage {
            catalog_revision: "rev-7".into(),
            offers: vec![StoreOffer {
                offer_key: "mount".into(),
                title: "Mount".into(),
                price: 25,
                currency: "coins".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 100,
            transferable_coins: 0,
        }),
        ..Default::default()
    };
    assert!(native::purchase(&mut p, 0, false).is_none());
    let c = native::purchase(&mut p, 0, true).ok_or("missing purchase")?;
    let quote = decode_purchase_request(&c.payload).map_err(|_| "invalid purchase")?;
    assert_eq!(
        (
            quote.offer_key.as_str(),
            quote.catalog_revision.as_str(),
            quote.price
        ),
        ("mount", "rev-7", 25)
    );
    assert!(native::purchase(&mut p, 0, true).is_none());
    assert!(native::panel_text(&p).contains("Pending"));
    assert_eq!(c.command_type, 185);
    let response = oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
        command_id: 1,
        status: oteryn_client_runtime::server_mechanic::CommandStatus::Accepted,
        server_sequence: 1,
        payload: encode_purchase_result(&StorePurchaseResult {
            code: StorePurchaseCode::Accepted,
            order_id: Some(quote.purchase_request_id),
            operation_id: Some(quote.purchase_request_id),
        })
        .map_err(|_| "invalid fixture")?,
    };
    oteryn_client_ui::store::apply_result(&mut p, &response);
    assert!(native::panel_text(&p).contains("Accepted"));
    assert!(!p.pending);
    oteryn_client_ui::store::apply_result(
        &mut p,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            status: oteryn_client_runtime::server_mechanic::CommandStatus::Rejected,
            ..response
        },
    );
    assert!(native::panel_text(&p).contains("refused"));
    p.category = "featured".into();
    let catalogue = oteryn_client_ui::store::catalogue(&mut p).ok_or("missing catalogue")?;
    assert_eq!(catalogue.command_type, 183);
    assert_eq!(
        decode_catalogue_request(&catalogue.payload)
            .map_err(|_| "invalid catalogue")?
            .category,
        "featured"
    );
    Ok(())
}

#[test]
fn gap_store_confirmation_retry_keeps_transaction_and_quote()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cui3::store::*;
    let mut p = oteryn_client_ui::store::StorePanel {
        selected: true,
        catalogue: Some(StoreCataloguePage {
            catalog_revision: "server-revision".into(),
            offers: vec![StoreOffer {
                offer_key: "mount".into(),
                title: "Mount".into(),
                price: 77,
                currency: "coins".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 100,
            transferable_coins: 0,
        }),
        ..Default::default()
    };
    native::customization(&mut p, "Alex", "2", "01010101-0101-7001-8001-010101010101");
    assert_eq!(p.hireling_sex, 2);
    assert!(p.hireling_id.is_some());
    native::customization(&mut p, "Alex", "bad", "invalid");
    assert!(p.hireling_id.is_none());
    let first = native::purchase(&mut p, 0, true).ok_or("first confirmation")?;
    p.pending = false; // Lost response: retry the same explicit confirmation.
    let retry = native::purchase(&mut p, 0, true).ok_or("retry")?;
    assert_eq!(first.payload, retry.payload);
    let quote = decode_purchase_request(&first.payload).map_err(|_| "quote")?;
    oteryn_client_ui::store::apply_result(
        &mut p,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status: oteryn_client_runtime::server_mechanic::CommandStatus::Accepted,
            server_sequence: 1,
            payload: encode_purchase_result(&StorePurchaseResult {
                code: StorePurchaseCode::Accepted,
                order_id: Some(quote.purchase_request_id),
                operation_id: Some(quote.purchase_request_id),
            })
            .map_err(|_| "result")?,
        },
    );
    assert!(p.confirmed_purchase.is_none());
    let next = native::purchase(&mut p, 0, true).ok_or("new transaction")?;
    assert_ne!(first.payload, next.payload);
    Ok(())
}

#[test]
fn store_native_preview_remains_visible_after_catalogue_feedback() {
    use oteryn_client_runtime::cui3::store as wire;
    use oteryn_client_ui::store::StorePanel;
    let p = StorePanel {
        selected: true,
        feedback: Some("Catalogue received".into()),
        catalogue: Some(wire::StoreCataloguePage {
            catalog_revision: "r1".into(),
            total_coins: 100,
            transferable_coins: 0,
            next_page_cursor: String::new(),
            offers: vec![wire::StoreOffer {
                offer_key: "mount".into(),
                title: "Horse".into(),
                price: 73,
                currency: "coins".into(),
            }],
        }),
        ..StorePanel::default()
    };
    assert!(native::panel_text(&p).contains("Preview: Horse — 73 coins"));
}

#[test]
fn coin_gift_real_caller_requires_server_review_and_retries_exact_confirmation()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.store_initialize(true, false);
    let fields = ["Alice".into(), "25".into()];
    assert!(!link.coin_gift_control(1, fields.clone()));
    assert!(commands.try_recv().is_err());
    assert!(link.coin_gift_control(0, fields.clone()));
    let crate::combat_input::PlayCommand::ServerMechanic(review) = commands.try_recv()? else {
        return Err("review".into());
    };
    assert_eq!(
        (review.capability, review.command_type),
        (154, oteryn_protocol_oteryn::coin_transfer::COMMAND)
    );
    let wire = oteryn_protocol_oteryn::coin_transfer::decode(&review.payload)
        .map_err(|_| "review wire")?;
    assert_eq!(wire.amount, 25);
    outbox.coin_gift_result(&oteryn_session::GatedCommandResult{command_id:1,server_sequence:1,status:oteryn_session::CommandStatus::Accepted,payload:oteryn_protocol_oteryn::coin_transfer::encode_reply(r#"{"result":"ok","quote":"019a65f0-0000-7000-8000-000000000001","recipient":"Alice","amount":"25","transferable":"100","non_transferable":"50"}"#).map_err(|_|"quote")?});
    assert!(!link.coin_gift_control(1, ["Bob".into(), "25".into()]));
    assert!(commands.try_recv().is_err());
    assert!(link.coin_gift_control(0, fields.clone()));
    commands.try_recv()?;
    outbox.coin_gift_result(&oteryn_session::GatedCommandResult{command_id:2,server_sequence:2,status:oteryn_session::CommandStatus::Accepted,payload:oteryn_protocol_oteryn::coin_transfer::encode_reply(r#"{"result":"ok","quote":"019a65f0-0000-7000-8000-000000000002","recipient":"Alice","amount":"25","transferable":"100","non_transferable":"50"}"#).map_err(|_|"quote")?});
    assert!(link.coin_gift_control(1, fields.clone()));
    let crate::combat_input::PlayCommand::ServerMechanic(first) = commands.try_recv()? else {
        return Err("confirm".into());
    };
    outbox.coin_gift_result(&oteryn_session::GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: oteryn_session::CommandStatus::Accepted,
        payload: oteryn_protocol_oteryn::coin_transfer::encode_reply(r#"{"result":"unavailable"}"#)
            .map_err(|_| "reply")?,
    });
    assert!(!link.coin_gift_control(1, fields.clone()));
    assert!(link.coin_gift_control(3, fields));
    let crate::combat_input::PlayCommand::ServerMechanic(retry) = commands.try_recv()? else {
        return Err("retry".into());
    };
    assert_eq!(first, retry);
    assert!(link.store_panel().gift.receipt.is_empty());
    Ok(())
}

include!("ledger.rs");

#[test]
fn store_category_navigation_sends_server_key_with_fresh_cursor()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cui3::store::*;
    let (link, mut rx, outbox) = play_channel();
    outbox.store_initialize(true, false);
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.store.catalogue_category = "consumables.exercise-weapons".into();
        mailbox.store.catalogue = Some(StoreCataloguePage {
            catalog_revision: "previous-category".into(),
            offers: Vec::new(),
            next_page_cursor: "previous-page".into(),
            total_coins: 0,
            transferable_coins: 0,
        });
    }
    assert!(link.store_category("houses.hirelings"));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("missing catalogue request".into());
    };
    let request = decode_catalogue_request(&command.payload).map_err(|_| "bad category request")?;
    assert_eq!(request.category, "houses.hirelings");
    assert!(request.page_cursor.is_empty());
    assert!(!link.store_category("not-a-category"));
    Ok(())
}
#[path = "browser.rs"]
mod browser;

#[path = "cosmetic_tokens.rs"]
mod cosmetic_tokens;

#[test]
fn store_review_open_inbox_requests_the_store_entitlement_projection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{
        cui3::store::COMMAND_TYPE_STORE_INBOX_CLAIM,
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };
    let (link, mut incoming, outbox) = play_channel();
    outbox.store_initialize(true, false);
    link.store_inbox_set_open(true);
    let request = incoming.try_recv().ok();
    assert!(
        matches!(request, Some(PlayCommand::ServerMechanic(command))
        if command.capability == 154 && command.command_type == COMMAND_TYPE_STORE_INBOX_CLAIM
           // The 21st-delivery finding requires the query that returns a claim cursor.
           && command.payload == [16, 2]),
        "opening the native Inbox must request the buyer's claimable items"
    );
    let mut reply = vec![10, 22, 10, 16];
    reply.extend([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]);
    reply.extend([16, 0x88, 0xdf, 0x01]);
    outbox.store_result(&ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: reply,
    });
    assert!(link.store_panel().feedback.is_none());
    Ok(())
}

#[test]
fn store_inbox_waits_for_pending_browse_before_requesting_claims()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{
        cui3::store::{COMMAND_TYPE_STORE_INBOX_CLAIM, StoreInboxEntry, browse, encode_inbox_query, encode_inbox_entries},
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };

    let (link, mut commands, outbox) = play_channel();
    outbox.store_initialize(true, false);
    link.store_set_open(true);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::ServerMechanic(command))
        if command.command_type == browse::COMMAND_TYPE));
    link.store_set_open(false);
    link.store_inbox_set_open(true);
    assert!(commands.try_recv().is_err(), "the browse still owns the Store request slot");

    outbox.store_result(&ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Rejected,
        server_sequence: 1,
        payload: Vec::new(),
    });
    link.pump_store_inbox_refresh();
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::ServerMechanic(command))
        if command.command_type == COMMAND_TYPE_STORE_INBOX_CLAIM
            && command.payload == encode_inbox_query(None)),
        "opening the Inbox must enqueue one claim query after the browse reply");
    let entry = StoreInboxEntry {
        fulfilment_unit_id: [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2],
        item_id: 28552,
    };
    outbox.store_result(&ServerMechanicResponse {
        command_id: 2,
        status: CommandStatus::Accepted,
        server_sequence: 2,
        payload: encode_inbox_entries(&[entry]).map_err(|e| format!("{e:?}"))?,
    });
    assert_eq!(link.store_panel().inbox.entries, [entry]);
    link.pump_store_inbox_refresh();
    assert!(commands.try_recv().is_err());
    Ok(())
}
