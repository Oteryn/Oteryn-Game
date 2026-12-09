use oteryn_client_runtime::cui3::store as wire;
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_client_ui::{purchase_history, store};

#[test]
fn recorded_store_replies_keep_quote_claim_and_history_consistent_after_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = store::StorePanel {
        selected: true,
        category: "consumables.exercise-weapons".into(),
        purchase_request_id: [62, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 62],
        ..store::StorePanel::default()
    };
    let request = store::catalogue(&mut panel).ok_or("catalogue request")?;
    assert_eq!(
        request.command_type,
        wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE
    );
    store::apply_result(&mut panel, &response(1, CATALOGUE));
    let page = panel.catalogue.as_ref().ok_or("recorded catalogue")?;
    assert_eq!(page.total_coins, 50);
    panel.selected_offer = page
        .offers
        .iter()
        .position(|offer| offer.offer_key == "store:exercise-sword")
        .ok_or("Exercise Sword")?;
    assert!(store::panel_text(&panel).contains("Exercise Sword: 25 TIBIA_COIN"));

    panel.purchase_confirmed = true;
    let original = store::purchase(&mut panel).ok_or("confirm original purchase")?;
    assert_eq!(original.command_type, wire::COMMAND_TYPE_STORE_PURCHASE);
    let quote = wire::decode_purchase_request(&original.payload)
        .map_err(|error| format!("purchase request: {error:?}"))?;
    assert_eq!(quote.offer_key, "store:exercise-sword");
    assert_eq!((quote.price, quote.currency.as_str()), (25, "TIBIA_COIN"));

    // After the unanswered request, the buyer's selection no longer points at the sword.
    panel.pending = false;
    panel.selected_offer = usize::MAX;
    panel.purchase_confirmed = true;
    let retry = store::purchase(&mut panel).ok_or("retry original purchase")?;
    assert_eq!(retry.command_type, original.command_type);
    assert_eq!(retry.payload, original.payload);
    store::apply_result(&mut panel, &response(2, PURCHASE));
    let purchase = panel.purchase.as_ref().ok_or("recorded purchase")?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    assert!(panel.confirmed_purchase.is_none());
    assert!(store::panel_text(&panel).contains("Purchase completed."));
    let order = purchase.order_id.ok_or("settled order")?;
    let delivery = purchase.operation_id.ok_or("settled delivery")?;

    let inbox_query = store::command(
        wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
        wire::encode_inbox_query(None),
    )
    .ok_or("inbox command")?;
    store::request(&mut panel, inbox_query).ok_or("inbox request")?;
    store::apply_result(&mut panel, &response(3, INBOX));
    assert_eq!(
        panel.inbox.entries,
        [wire::StoreInboxEntry {
            fulfilment_unit_id: delivery,
            item_id: 28552,
        }]
    );
    panel.fulfilment_unit_id = panel.inbox.entries[0].claim_key();
    let original = store::claim(&mut panel).ok_or("claim request")?;
    store::apply_result(&mut panel, &response(4, CLAIM));
    let receipt = panel.claim.clone().ok_or("recorded claim")?;
    assert_eq!(receipt.result, wire::StoreClaimCode::Committed);
    assert_eq!(receipt.fulfilment_unit_id, panel.fulfilment_unit_id);
    assert!(
        panel.inbox.entries.is_empty(),
        "claim must remove the delivered inbox item"
    );

    let retry = store::claim(&mut panel).ok_or("claim retry")?;
    assert_eq!(retry.payload, original.payload);
    store::apply_result(&mut panel, &response(5, CLAIM_RETRY));
    assert_eq!(panel.claim.as_ref(), Some(&receipt));
    assert!(panel.inbox.entries.is_empty());
    assert!(
        store::panel_text(&panel).contains(&format!("{}: Committed", receipt.fulfilment_unit_id))
    );

    let mut history = purchase_history::Panel {
        selected: true,
        ..purchase_history::Panel::default()
    };
    let request = purchase_history::protocol::request(&mut history, false)
        .ok_or("reopen purchase history")?;
    assert_eq!(
        request.command_type,
        wire::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE
    );
    purchase_history::protocol::apply_result(&mut history, &response(6, HISTORY));
    let page = history.page.as_ref().ok_or("recorded history")?;
    assert_eq!(page.entries.len(), 1);
    assert!(page.next_page_cursor.is_empty());
    let entry = &page.entries[0];
    assert_eq!(entry.order_id, order);
    assert_eq!(entry.catalog_revision, quote.catalog_revision);
    assert_eq!(entry.offer_key, quote.offer_key);
    assert_eq!(entry.price, quote.price);
    assert_eq!(entry.currency, quote.currency);
    let shown = purchase_history::panel_text(&history);
    assert!(shown.contains("Order: 7902030405067008800a0b0c0d0e0f79"));
    assert!(shown.contains("Debit: 25 TIBIA_COIN"));
    Ok(())
}

fn response(command_id: u64, payload: &[u8]) -> ServerMechanicResponse {
    ServerMechanicResponse {
        command_id,
        status: CommandStatus::Accepted,
        server_sequence: command_id,
        payload: payload.to_vec(),
    }
}

// Reply payloads recorded by f_e10_history against PostgreSQL with E2E_ALL_CAPTURE_DIR.
const CATALOGUE: &[u8] =
    b"\x0a@00bd3bed40f508850021af9f4e00e65ea6a4b195258d832dff87355a3e08fb7a\x12@\x0a\x1asto\
    re:durable-exercise-axe\x12\x14Durable Exercise Axe\x18Z\x22\x0aTIBIA_COIN\x12@\x0a\
    \x1astore:durable-exercise-bow\x12\x14Durable Exercise Bow\x18Z\x22\x0aTIBIA_COIN\x12\
    B\x0a\x1bstore:durable-exercise-club\x12\x15Durable Exercise Club\x18Z\x22\x0aTIBIA_C\
    OIN\x12@\x0a\x1astore:durable-exercise-rod\x12\x14Durable Exercise Rod\x18Z\x22\x0aTI\
    BIA_COIN\x12F\x0a\x1dstore:durable-exercise-shield\x12\x17Durable Exercise Shield\x18\
    Z\x22\x0aTIBIA_COIN\x12D\x0a\x1cstore:durable-exercise-sword\x12\x16Durable Exercise \
    Sword\x18Z\x22\x0aTIBIA_COIN\x12B\x0a\x1bstore:durable-exercise-wand\x12\x15Durable E\
    xercise Wand\x18Z\x22\x0aTIBIA_COIN\x12D\x0a\x1cstore:durable-exercise-wraps\x12\x16D\
    urable Exercise Wraps\x18Z\x22\x0aTIBIA_COIN\x120\x0a\x12store:exercise-axe\x12\x0cEx\
    ercise Axe\x18\x19\x22\x0aTIBIA_COIN\x120\x0a\x12store:exercise-bow\x12\x0cExercise B\
    ow\x18\x19\x22\x0aTIBIA_COIN\x122\x0a\x13store:exercise-club\x12\x0dExercise Club\x18\
    \x19\x22\x0aTIBIA_COIN\x120\x0a\x12store:exercise-rod\x12\x0cExercise Rod\x18\x19\x22\
    \x0aTIBIA_COIN\x126\x0a\x15store:exercise-shield\x12\x0fExercise Shield\x18\x19\x22\
    \x0aTIBIA_COIN\x124\x0a\x14store:exercise-sword\x12\x0eExercise Sword\x18\x19\x22\x0a\
    TIBIA_COIN\x122\x0a\x13store:exercise-wand\x12\x0dExercise Wand\x18\x19\x22\x0aTIBIA_\
    COIN\x124\x0a\x14store:exercise-wraps\x12\x0eExercise Wraps\x18\x19\x22\x0aTIBIA_COIN\
    \x12A\x0a\x1astore:lasting-exercise-axe\x12\x14Lasting Exercise Axe\x18\xd0\x05\x22\
    \x0aTIBIA_COIN\x12A\x0a\x1astore:lasting-exercise-bow\x12\x14Lasting Exercise Bow\x18\
    \xd0\x05\x22\x0aTIBIA_COIN\x12C\x0a\x1bstore:lasting-exercise-club\x12\x15Lasting Exe\
    rcise Club\x18\xd0\x05\x22\x0aTIBIA_COIN\x12A\x0a\x1astore:lasting-exercise-rod\x12\
    \x14Lasting Exercise Rod\x18\xd0\x05\x22\x0aTIBIA_COIN\x12G\x0a\x1dstore:lasting-exer\
    cise-shield\x12\x17Lasting Exercise Shield\x18\xd0\x05\x22\x0aTIBIA_COIN\x12E\x0a\x1c\
    store:lasting-exercise-sword\x12\x16Lasting Exercise Sword\x18\xd0\x05\x22\x0aTIBIA_C\
    OIN\x12C\x0a\x1bstore:lasting-exercise-wand\x12\x15Lasting Exercise Wand\x18\xd0\x05\
    \x22\x0aTIBIA_COIN\x12E\x0a\x1cstore:lasting-exercise-wraps\x12\x16Lasting Exercise W\
    raps\x18\xd0\x05\x22\x0aTIBIA_COIN 2(2";
const PURCHASE: &[u8] =
    b"\x08\x01\x12\x10y\x02\x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fy\x1a\x10e\x02\
    \x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fe";
const INBOX: &[u8] =
    b"\x0a\x16\x0a\x10e\x02\x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fe\x10\x88\xdf\
    \x01";
const CLAIM: &[u8] =
    b"\x0a\x10q\x02\x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fq\x12$65020304-0506-700\
    8-800a-0b0c0d0e0f65\x18\x01 \x01(\xc0\x90\x8e\xe6\xa54";
const CLAIM_RETRY: &[u8] =
    b"\x0a\x10q\x02\x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fq\x12$65020304-0506-700\
    8-800a-0b0c0d0e0f65\x18\x01 \x01(\xc0\x90\x8e\xe6\xa54";
const HISTORY: &[u8] =
    b"\x0a\x7f\x0a\x10y\x02\x03\x04\x05\x06p\x08\x80\x0a\x0b\x0c\x0d\x0e\x0fy\x12\x14store:\
    exercise-sword\x1a@00bd3bed40f508850021af9f4e00e65ea6a4b195258d832dff87355a3e08fb7a \
    \x19*\x0aTIBIA_COIN0\xb7\x90\x8e\xe6\xa54";
