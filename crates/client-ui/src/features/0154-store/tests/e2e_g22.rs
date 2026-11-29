//! Replay the native Store and claim custody from three live admissions.
use super::*;
use oteryn_client_runtime::cui3::store as wire;
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
use oteryn_protocol_oteryn::{
    Direction, MessageType, ServerAcceptedFields, decode_command_result, decode_server_accepted,
    decode_snapshot_begin, decode_state_delta, decode_wire_envelope, item_view, timed_item,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const SWORD: &str = "store:exercise-sword";
const SWORD_ITEM: u16 = 28552;
const EXERCISE: &str = "consumables.exercise-weapons";
const PLATFORM_CATALOGUE: &[u8] =
    include_bytes!("../../../../../../rulesets/economy/store/platform-catalogue.json");

type ReplayResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Capture {
    head: String,
    admissions: String,
    character: [u8; 16],
    original: Transcript,
    fresh: Transcript,
    completed: Transcript,
    completed_inventory: Vec<u8>,
    delivery: Delivery,
}

#[derive(Deserialize)]
struct Transcript {
    admission: Vec<u8>,
    snapshot_begin: Vec<u8>,
    frames: Vec<CapturedFrame>,
}

#[derive(Deserialize)]
struct CapturedFrame {
    session: [u8; 16],
    payload: Vec<u8>,
}

#[derive(Deserialize)]
struct Delivery {
    operation: [u8; 16],
    fulfilment: String,
    quantity: u32,
}

struct Exchange {
    kind: u32,
    request: Vec<u8>,
    reply: ServerMechanicResponse,
}

struct Journey {
    admission: ServerAcceptedFields,
    exchanges: Vec<Exchange>,
    inventories: Vec<(u64, item_view::CharacterInventory)>,
}

#[test]
fn g22_replays_live_store_reconfirm_debit_and_inbox() -> ReplayResult {
    // The node-boot replay gate requires this file for the selected live row.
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
    let live = std::env::var("E2E_G22_LIVE_ADMISSIONS")?;
    let capture = load_capture(&root, std::str::from_utf8(&head.stdout)?.trim(), &live)?;
    let original = decode_transcript(capture.original)?;
    let fresh = decode_transcript(capture.fresh)?;
    let completed = decode_transcript(capture.completed)?;
    let admissions = [&original.admission, &fresh.admission, &completed.admission];
    assert_eq!(
        admissions
            .map(admission_id)
            .into_iter()
            .collect::<ReplayResult<Vec<_>>>()?
            .join(","),
        live
    );
    for (index, current) in admissions.iter().enumerate() {
        assert_eq!(original.admission.world_id, current.world_id);
        assert_eq!(original.admission.channel_id, current.channel_id);
        for previous in &admissions[..index] {
            assert_ne!(previous.game_session_id, current.game_session_id);
            assert_ne!(previous.connection_trace, current.connection_trace);
        }
    }
    let [wallet, initial_history, initial_inbox, search, confirm] = original.exchanges.as_slice()
    else {
        return Err("unexpected commands in the original Store session".into());
    };
    let [
        fresh_wallet,
        fresh_inbox,
        fresh_history,
        fresh_search,
        before_reconfirm,
        reconfirm,
        final_wallet,
        final_history,
        final_inbox,
        popularity @ ..,
        claim_reply,
        inspect,
        claimed_inbox,
    ] = fresh.exchanges.as_slice()
    else {
        return Err("unexpected commands in the fresh Store session".into());
    };
    assert!(!popularity.is_empty());
    for exchange in popularity {
        assert_eq!(exchange.kind, wire::browse::COMMAND_TYPE);
        let query = wire::browse::Query::decode(&exchange.request)
            .map_err(|error| format!("captured popularity query: {error:?}"))?;
        assert_eq!(
            (query.category.as_str(), query.search.as_str(), query.sort),
            ("featured", "", 0)
        );
        assert_eq!(exchange.reply.status, CommandStatus::Accepted);
    }

    let recovery = StoreReentry::default().character(capture.character);
    let mut panel = open_store();
    assert_wallet(wallet, 25)?;
    show_history(&mut panel, initial_history, None)?;
    assert!(show_inbox(&mut panel, initial_inbox)?.is_empty());
    let revision: String = Sha256::digest(PLATFORM_CATALOGUE)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    show_search(&mut panel, search, &revision, 25)?;
    assert!(select_product(&mut panel, 0));

    // The validated captured request drives this action. No replay-created ID
    // or confirmation flag can stand in for the player's original command.
    let quote = wire::decode_purchase_request(&confirm.request)
        .map_err(|error| format!("captured Sword quote: {error:?}"))?;
    assert_eq!(
        (
            quote.offer_key.as_str(),
            quote.price,
            quote.currency.as_str()
        ),
        (SWORD, 25, "TIBIA_COIN")
    );
    assert_eq!(quote.catalog_revision, revision);
    let confirmation = super::protocol::confirm_purchase_with_id(&mut panel, 0, true, || {
        Some(quote.purchase_request_id)
    })
    .ok_or("native Store could not reproduce the observed confirmation")?;
    let paid = show_purchase(
        &recovery,
        &mut panel,
        &confirmation,
        confirm,
        wire::StorePurchaseCode::Pending,
    )?;
    let order = paid
        .order_id
        .ok_or("Pending purchase has no original order")?;
    assert_eq!(paid.operation_id, Some(capture.delivery.operation));

    drop(panel);
    let mut panel = open_store();
    recovery.restore(&mut panel);
    assert_eq!(panel.purchase.as_ref(), Some(&paid));
    assert_wallet(fresh_wallet, 0)?;
    assert!(show_inbox(&mut panel, fresh_inbox)?.is_empty());
    show_history(&mut panel, fresh_history, Some(order))?;
    show_search(&mut panel, fresh_search, &revision, 0)?;
    assert!(show_inbox(&mut panel, before_reconfirm)?.is_empty());

    assert_ne!(confirm.reply.command_id, reconfirm.reply.command_id);
    assert_eq!(confirm.request, reconfirm.request);
    let retry =
        retry_purchase(&mut panel).ok_or("fresh native Store has no Retry Purchase action")?;
    let delivered = show_purchase(
        &recovery,
        &mut panel,
        &retry,
        reconfirm,
        wire::StorePurchaseCode::Accepted,
    )?;
    assert_eq!(delivered.order_id, Some(order));
    assert_eq!(delivered.operation_id, paid.operation_id);
    assert!(panel.confirmed_purchase.is_none());
    assert_wallet(final_wallet, 0)?;
    show_history(&mut panel, final_history, Some(order))?;
    let [item] = show_inbox(&mut panel, final_inbox)? else {
        return Err("Store Inbox must show exactly one delivered item".into());
    };
    assert_eq!(item.item_id, SWORD_ITEM);
    assert_eq!(item.claim_key(), capture.delivery.fulfilment);
    assert_eq!(capture.delivery.quantity, 1);

    panel.fulfilment_unit_id = item.claim_key();
    let claim_command = claim(&mut panel).ok_or("Store Inbox claim action")?;
    apply_exchange(&mut panel, &claim_command, claim_reply);
    let receipt = wire::decode_claim_receipt(&claim_reply.reply.payload)
        .map_err(|error| format!("captured Sword claim: {error:?}"))?;
    assert_eq!(receipt.fulfilment_unit_id, capture.delivery.fulfilment);
    assert_eq!(receipt.result, wire::StoreClaimCode::Committed);

    let inventory = fresh
        .inventories
        .iter()
        .rfind(|(sequence, _)| {
            *sequence > claim_reply.reply.server_sequence
                && *sequence < inspect.reply.server_sequence
        })
        .ok_or("no live claim inventory in the fresh session")?;
    check_carried_sword(&inventory.1, inspect, capture.delivery.quantity)?;
    check_claimed_inbox(&mut panel, claimed_inbox, &capture.delivery.fulfilment)?;

    let [wallet, history, inbox, inspect] = completed.exchanges.as_slice() else {
        return Err("unexpected commands after the claim relog".into());
    };
    let mut panel = open_store();
    recovery.restore(&mut panel);
    assert!(panel.confirmed_purchase.is_none());
    assert_wallet(wallet, 0)?;
    show_history(&mut panel, history, Some(order))?;
    check_claimed_inbox(&mut panel, inbox, &capture.delivery.fulfilment)?;
    let has = |capability| {
        completed
            .admission
            .selected_capabilities
            .contains(&capability)
    };
    let projection = item_view::decode_character_inventory_with_appearances(
        &capture.completed_inventory,
        has(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1),
        has(item_view::CAPABILITY_ITEM_APPEARANCE_V1),
    )
    .map_err(|error| format!("completed admission inventory: {error:?}"))?;
    check_carried_sword(&projection, inspect, capture.delivery.quantity)
}

fn open_store() -> StorePanel {
    StorePanel {
        open: true,
        selected: true,
        ..Default::default()
    }
}

fn load_capture(root: &Path, head: &str, live_admissions: &str) -> ReplayResult<Capture> {
    let capture: Capture = serde_json::from_slice(&std::fs::read(root.join("g22-journey.json"))?)?;
    if capture.head != head || capture.admissions != live_admissions {
        return Err("G22 capture does not belong to the current live admissions".into());
    }
    Ok(capture)
}

#[test]
fn g22_rejects_copied_same_head_capture_with_fresh_mtime() -> ReplayResult {
    let now = std::time::SystemTime::now();
    let root = std::env::temp_dir().join(format!(
        "g22-copy-{}-{}",
        std::process::id(),
        now.duration_since(std::time::UNIX_EPOCH)?.as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let result = (|| {
        let transcript = serde_json::json!({"admission": [], "snapshot_begin": [], "frames": []});
        let empty_id = vec![0u8; 16];
        let head = "501b1e4a5f5517e5cd8a7ec135953dbeb9257a25";
        let prior = "prior-admissions";
        let archive = serde_json::json!({
            "head": head, "admissions": prior, "character": empty_id,
            "original": transcript, "fresh": transcript, "completed": transcript,
            "completed_inventory": [],
            "delivery": {"operation": empty_id, "fulfilment": "", "quantity": 1},
        });
        let source = root.join("prior.json");
        let copy = root.join("g22-journey.json");
        std::fs::write(&source, serde_json::to_vec(&archive)?)?;
        std::fs::copy(source, &copy)?;
        let recent = now + std::time::Duration::from_secs(1);
        std::fs::File::options()
            .write(true)
            .open(&copy)?
            .set_modified(recent)?;
        assert!(copy.metadata()?.modified()? > now);
        load_capture(&root, head, prior)?;
        let Err(error) = load_capture(&root, head, "current-admissions") else {
            return Err("copied capture accepted for a different live run".into());
        };
        assert_eq!(
            error.to_string(),
            "G22 capture does not belong to the current live admissions"
        );
        Ok(())
    })();
    std::fs::remove_dir_all(root)?;
    result
}

fn admission_id(fields: &ServerAcceptedFields) -> ReplayResult<String> {
    fn uuid(bytes: &[u8; 16]) -> String {
        bytes
            .iter()
            .enumerate()
            .map(|(index, byte)| {
                let separator = if [4, 6, 8, 10].contains(&index) {
                    "-"
                } else {
                    ""
                };
                format!("{separator}{byte:02x}")
            })
            .collect()
    }
    Ok(format!(
        "{}:{}",
        uuid(fields.game_session_id.as_bytes()),
        uuid(
            &fields
                .connection_trace
                .ok_or("G22 admission trace missing")?
        )
    ))
}

fn check_claimed_inbox(
    panel: &mut StorePanel,
    exchange: &Exchange,
    fulfilment: &str,
) -> ReplayResult {
    assert!(
        show_inbox(panel, exchange)?
            .iter()
            .all(|entry| entry.claim_key() != fulfilment && entry.item_id != SWORD_ITEM)
    );
    Ok(())
}

fn check_carried_sword(
    inventory: &item_view::CharacterInventory,
    inspect: &Exchange,
    quantity: u32,
) -> ReplayResult {
    assert_eq!(inspect.kind, timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT);
    assert_eq!(inspect.reply.status, CommandStatus::Accepted);
    let intent = timed_item::decode_timed_item_intent(&inspect.request)
        .map_err(|error| format!("captured Sword Inspect request: {error:?}"))?;
    assert_eq!(intent.action, timed_item::TimedAction::Inspect);
    let swords: Vec<_> = inventory
        .entries
        .iter()
        .filter(|entry| entry.appearance_id == SWORD_ITEM)
        .collect();
    let [carried] = swords.as_slice() else {
        return Err("claimed inventory projection did not show exactly one Exercise Sword".into());
    };
    assert_eq!(carried.handle, intent.target);
    assert_eq!(carried.count.get(), quantity);
    let action =
        crate::timed_item::inspect_item(carried.handle).ok_or("native Sword inspection")?;
    assert_eq!(inspect.kind, action.kind);
    assert_eq!(inspect.request, action.payload);
    let timed = timed_item::decode_timed_item_result(&inspect.reply.payload)
        .map_err(|error| format!("captured Sword Inspect result: {error:?}"))?;
    assert_eq!(timed.disposition, timed_item::TimedDisposition::Ok);
    assert_eq!(timed.charges, Some(500));
    assert!(!timed.retired);
    Ok(())
}

fn decode_transcript(record: Transcript) -> ReplayResult<Journey> {
    let accepted = decode_wire_envelope(&record.admission)?;
    accepted.validate(Direction::ServerToClient, false)?;
    assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
    let admission = decode_server_accepted(accepted.payload())?;
    assert!(admission.connection_trace.is_some());
    let generation = admission.connection_generation;
    let begin = decode_wire_envelope(&record.snapshot_begin)?;
    begin.validate(Direction::ServerToClient, true)?;
    assert_eq!(begin.connection_generation(), generation);
    assert_eq!(begin.message_type(), MessageType::SnapshotBegin);
    let mut sequence = decode_snapshot_begin(begin.payload())?.target_server_sequence;
    assert!(sequence >= admission.current_server_sequence);

    let mut exchanges = Vec::new();
    let mut inventories = Vec::new();
    let mut next = admission.next_command_id;
    let mut outstanding = None;
    for raw in &record.frames {
        assert_eq!(&raw.session, admission.game_session_id.as_bytes());
        let frame = decode_wire_envelope(&raw.payload)?;
        assert_eq!(frame.connection_generation(), generation);
        if frame.message_type() == MessageType::ClientCommand {
            let command = frame.client_command(generation)?;
            if let Some(session) = frame.client_command_session_id()? {
                assert_eq!(session, admission.game_session_id.as_bytes());
            }
            assert_eq!(command.command_id, next);
            assert!(
                outstanding.replace(command).is_none(),
                "overlapping Store commands"
            );
            continue;
        }
        frame.validate(Direction::ServerToClient, true)?;
        assert_eq!(Some(frame.server_sequence()), sequence.checked_add(1));
        sequence = frame.server_sequence();
        match frame.message_type() {
            MessageType::CommandResult => {
                let request = outstanding
                    .take()
                    .ok_or("Store result has no wire request")?;
                let result = decode_command_result(frame.payload())?;
                assert_eq!(request.command_id, result.command_id);
                exchanges.push(Exchange {
                    kind: request.command_type,
                    request: request.payload.to_vec(),
                    reply: ServerMechanicResponse {
                        command_id: result.command_id,
                        status: result.status,
                        server_sequence: sequence,
                        payload: result.payload.to_vec(),
                    },
                });
                next = next.checked_add(1).ok_or("command ID overflow")?;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload())?;
                if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let has = |capability| admission.selected_capabilities.contains(&capability);
                    let inventory = item_view::decode_character_inventory_with_appearances(
                        delta.payload,
                        has(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1),
                        has(item_view::CAPABILITY_ITEM_APPEARANCE_V1),
                    )
                    .map_err(|error| format!("captured inventory: {error:?}"))?;
                    inventories.push((sequence, inventory));
                }
            }
            kind => return Err(format!("unexpected captured Store frame {kind:?}").into()),
        }
    }
    assert!(outstanding.is_none(), "Store capture ends before a reply");
    Ok(Journey {
        admission,
        exchanges,
        inventories,
    })
}

fn apply_exchange(panel: &mut StorePanel, command: &ServerMechanicCommand, exchange: &Exchange) {
    assert_eq!(exchange.kind, command.command_type);
    assert_eq!(exchange.request, command.payload);
    assert_eq!(exchange.reply.status, CommandStatus::Accepted);
    apply_result(panel, &exchange.reply);
    assert!(panel.feedback.is_none());
}

fn assert_wallet(exchange: &Exchange, balance: u64) -> ReplayResult {
    assert_eq!(exchange.kind, wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE);
    assert_eq!(exchange.reply.status, CommandStatus::Accepted);
    let query = wire::decode_catalogue_request(&exchange.request)
        .map_err(|error| format!("captured catalogue request: {error:?}"))?;
    assert_eq!(query.category, EXERCISE);
    assert!(query.page_cursor.is_empty());
    let page = wire::decode_catalogue_page(&exchange.reply.payload)
        .map_err(|error| format!("captured catalogue page: {error:?}"))?;
    assert_eq!(
        (page.total_coins, page.transferable_coins),
        (balance, balance)
    );
    Ok(())
}

fn show_search(
    panel: &mut StorePanel,
    exchange: &Exchange,
    revision: &str,
    balance: u64,
) -> ReplayResult {
    let query = browse(panel, "featured", SWORD, 1, 0).ok_or("featured Store search action")?;
    apply_exchange(panel, &query, exchange);
    let page = panel.browser.page.as_ref().ok_or("featured Store page")?;
    assert_eq!(page.total, balance);
    assert!(page.next.is_empty());
    assert!(page.categories.iter().any(|category| {
        category.key == EXERCISE
            && category.parent == "consumables"
            && category.title == "Exercise Weapons"
    }));
    let [sword] = page.products.as_slice() else {
        return Err("featured search must show the Exercise Sword alone".into());
    };
    assert_eq!(sword.category, EXERCISE);
    assert_eq!(sword.revision, revision);
    assert_eq!(sword.offer.offer_key, SWORD);
    assert_eq!(sword.offer.title, "Exercise Sword");
    assert_eq!(sword.offer.price, 25);
    assert_eq!(sword.offer.currency, "TIBIA_COIN");
    assert_eq!(sword.artwork.kind, 1);
    assert_eq!(sword.artwork.looks, [u32::from(SWORD_ITEM); 2]);
    Ok(())
}

fn show_purchase(
    recovery: &StoreRecovery,
    panel: &mut StorePanel,
    action: &ServerMechanicCommand,
    exchange: &Exchange,
    code: wire::StorePurchaseCode,
) -> ReplayResult<wire::StorePurchaseResult> {
    assert_eq!(exchange.kind, wire::COMMAND_TYPE_STORE_PURCHASE);
    assert_eq!(exchange.kind, action.command_type);
    assert_eq!(exchange.request, action.payload);
    assert_eq!(exchange.reply.status, CommandStatus::Accepted);
    recovery.apply(panel, &exchange.reply);
    assert!(panel.feedback.is_none());
    let result = panel
        .purchase
        .clone()
        .ok_or("Store confirmation response")?;
    assert_eq!(result.code, code);
    Ok(result)
}

fn show_inbox<'a>(
    panel: &'a mut StorePanel,
    exchange: &Exchange,
) -> ReplayResult<&'a [wire::StoreInboxEntry]> {
    let query = inbox_query(None).ok_or("Store Inbox query")?;
    let action = request(panel, query).ok_or("Store Inbox action")?;
    apply_exchange(panel, &action, exchange);
    assert!(panel.inbox.next.is_none());
    Ok(&panel.inbox.entries)
}

fn show_history(
    panel: &mut StorePanel,
    exchange: &Exchange,
    order: Option<[u8; 16]>,
) -> ReplayResult {
    let action = coin_history(panel, false).ok_or("Store History action")?;
    apply_exchange(panel, &action, exchange);
    assert_eq!(panel.page, StorePage::CoinHistory);
    let ledger = panel
        .coin_history
        .page
        .as_ref()
        .ok_or("Store coin history")?;
    assert!(ledger.next_page_cursor.is_empty());
    let debits: Vec<_> = ledger
        .entries
        .iter()
        .filter(|row| row.kind == "STORE_PURCHASE")
        .collect();
    match (order, debits.as_slice()) {
        (None, []) => {}
        (Some(order), [debit]) => {
            assert_eq!(debit.order_id, Some(order));
            assert_eq!(debit.offer_key.as_deref(), Some(SWORD));
            assert_eq!(debit.quantity, Some(1));
            assert_eq!(debit.currency, "COINS");
            assert_eq!((debit.available_delta, debit.reserved_delta), (-25, 0));
            assert!(debit.created_at > 0);
            let rendered = coin_history_text(&panel.coin_history);
            assert!(rendered.contains("Available: -25; reserved: +0; timestamp "));
            assert!(rendered.contains("1 × store:exercise-sword"));
        }
        _ => return Err("unexpected player-visible Store debits".into()),
    }
    Ok(())
}
