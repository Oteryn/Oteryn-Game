//! Replay the live Store browser, re-confirmation, ledger and Inbox in the native panel.
use super::*;
use oteryn_client_runtime::cui3::store as wire;
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_protocol_oteryn::{Direction, MessageType, decode_command_result, decode_wire_envelope};
use std::path::{Path, PathBuf};

const SWORD: &str = "store:exercise-sword";
const SWORD_ITEM: u16 = 28552;

#[test]
fn g22_replays_live_store_reconfirm_debit_and_inbox() -> Result<(), Box<dyn std::error::Error>> {
    // The node-boot replay gate requires a fresh capture directory. Ordinary
    // crate tests can run without access to a live Store or its captures.
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR").map(PathBuf::from) else {
        return Ok(());
    };
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    if !head.status.success() {
        return Err("G22 replay could not resolve the Game commit".into());
    }
    assert_eq!(
        std::fs::read_to_string(root.join("g22-head.txt"))?.trim(),
        std::str::from_utf8(&head.stdout)?.trim(),
        "G22 capture belongs to a different Game commit"
    );

    let mut panel = StorePanel {
        open: true,
        selected: true,
        ..Default::default()
    };
    let featured = browse(&mut panel, "featured", "Exercise Sword", 1, 0)
        .ok_or("featured Store search action")?;
    assert_eq!(featured.command_type, 6118);
    apply_result(&mut panel, &captured(&root, "g22-browse.bin")?);
    let page = panel.browser.page.as_ref().ok_or("featured Store page")?;
    assert_eq!(page.total, 0);
    assert!(page.categories.iter().any(|category| {
        category.key == "consumables.exercise-weapons" && category.parent == "consumables"
    }));
    let matching: Vec<_> = page
        .products
        .iter()
        .enumerate()
        .filter(|(_, product)| product.offer.offer_key == SWORD)
        .collect();
    let [(index, sword)] = matching.as_slice() else {
        return Err("featured Store search must show one exact Exercise Sword offer".into());
    };
    assert_eq!(sword.offer.title, "Exercise Sword");
    assert_eq!(sword.offer.price, 25);
    assert_eq!(sword.offer.currency, "TIBIA_COIN");
    assert_eq!(sword.artwork.kind, 1);
    assert_eq!(sword.artwork.looks, [u32::from(SWORD_ITEM); 2]);
    let index = *index;
    assert!(select_product(&mut panel, index));
    panel.purchase_request_id = [0x17; 16];
    panel.purchase_request_id[6] = 0x77;
    panel.purchase_request_id[8] = 0x87;
    panel.purchase_confirmed = true;
    let confirmed = purchase(&mut panel).ok_or("Exercise Sword confirmation action")?;
    assert_eq!(confirmed.command_type, 185);
    let quote = wire::decode_purchase_request(&confirmed.payload)
        .map_err(|error| format!("Exercise Sword confirmation decode: {error:?}"))?;
    assert_eq!(
        (
            quote.offer_key.as_str(),
            quote.price,
            quote.currency.as_str()
        ),
        (SWORD, 25, "TIBIA_COIN")
    );
    apply_result(&mut panel, &captured(&root, "g22-purchase.bin")?);
    let result = panel.purchase.as_ref().ok_or("Store confirmation reply")?;
    assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
    assert!(result.operation_id.is_some());
    let order = result.order_id.ok_or("Store confirmation order")?;

    let history = coin_history(&mut panel, false).ok_or("Store History action")?;
    assert_eq!(history.command_type, 184);
    apply_result(&mut panel, &captured(&root, "g22-history.bin")?);
    assert_eq!(panel.page, StorePage::CoinHistory);
    let ledger = panel
        .coin_history
        .page
        .as_ref()
        .ok_or("Store coin history")?;
    let debits: Vec<_> = ledger
        .entries
        .iter()
        .filter(|row| row.kind == "STORE_PURCHASE")
        .collect();
    let [debit] = debits.as_slice() else {
        return Err("Store ledger must show exactly one purchase".into());
    };
    assert_eq!(debit.order_id, Some(order));
    assert_eq!(debit.offer_key.as_deref(), Some(SWORD));
    assert_eq!(debit.quantity, Some(1));
    assert_eq!(debit.currency, "COINS");
    assert_eq!((debit.available_delta, debit.reserved_delta), (-25, 0));
    assert!(debit.created_at > 0 && ledger.next_page_cursor.is_empty());
    let rendered = coin_history_text(&panel.coin_history);
    assert!(rendered.contains("Available: -25; reserved: +0; timestamp "));
    assert!(rendered.contains("1 × store:exercise-sword"));

    let query = command(
        wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
        wire::STORE_INBOX_QUERY.to_vec(),
    )
    .ok_or("Store Inbox query")?;
    request(&mut panel, query).ok_or("Store Inbox action")?;
    apply_result(&mut panel, &captured(&root, "g22-inbox.bin")?);
    let [item] = panel.inbox.entries.as_slice() else {
        return Err("Store Inbox must show exactly one delivered item".into());
    };
    assert_eq!(item.item_id, SWORD_ITEM);
    assert!(panel.inbox.next.is_none());
    assert!(panel.feedback.is_none());
    Ok(())
}

fn captured(root: &Path, name: &str) -> Result<ServerMechanicResponse, Box<dyn std::error::Error>> {
    let frame = std::fs::read(root.join(name))?;
    let envelope = decode_wire_envelope(&frame)?;
    envelope.validate(Direction::ServerToClient, true)?;
    assert_eq!(envelope.message_type(), MessageType::CommandResult);
    let reply = decode_command_result(envelope.payload())?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    Ok(ServerMechanicResponse {
        command_id: reply.command_id,
        status: reply.status,
        server_sequence: envelope.server_sequence(),
        payload: reply.payload.to_vec(),
    })
}
