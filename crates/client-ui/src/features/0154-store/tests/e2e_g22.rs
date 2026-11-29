//! Replay the Store panel from two complete, live command transcripts.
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
use std::path::PathBuf;

const SWORD: &str = "store:exercise-sword";
const SWORD_ITEM: u16 = 28552;
const EXERCISE: &str = "consumables.exercise-weapons";
const PLATFORM_CATALOGUE: &[u8] =
    include_bytes!("../../../../../../rulesets/economy/store/platform-catalogue.json");

type ReplayResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Capture {
    head: String,
    original: Transcript,
    fresh: Transcript,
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
    let capture: Capture = serde_json::from_slice(&std::fs::read(root.join("g22-journey.json"))?)?;
    assert_eq!(capture.head, std::str::from_utf8(&head.stdout)?.trim());
    let original = decode_transcript(capture.original)?;
    let fresh = decode_transcript(capture.fresh)?;
    assert_ne!(
        original.admission.game_session_id,
        fresh.admission.game_session_id
    );
    assert_eq!(original.admission.world_id, fresh.admission.world_id);
    assert_eq!(original.admission.channel_id, fresh.admission.channel_id);
    assert_ne!(
        original.admission.connection_trace,
        fresh.admission.connection_trace
    );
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

    let mut panel = StorePanel {
        open: true,
        selected: true,
        ..Default::default()
    };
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
    let paid = show_purchase(&mut panel, confirm, wire::StorePurchaseCode::Pending)?;
    let order = paid
        .order_id
        .ok_or("Pending purchase has no original order")?;
    assert_eq!(paid.operation_id, Some(capture.delivery.operation));

    assert_wallet(fresh_wallet, 0)?;
    assert!(show_inbox(&mut panel, fresh_inbox)?.is_empty());
    show_history(&mut panel, fresh_history, Some(order))?;
    show_search(&mut panel, fresh_search, &revision, 0)?;
    assert!(show_inbox(&mut panel, before_reconfirm)?.is_empty());

    assert_ne!(confirm.reply.command_id, reconfirm.reply.command_id);
    assert_eq!(confirm.request, reconfirm.request);
    let delivered = show_purchase(&mut panel, reconfirm, wire::StorePurchaseCode::Accepted)?;
    assert_eq!(delivered.order_id, Some(order));
    assert_eq!(delivered.operation_id, paid.operation_id);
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

    assert_eq!(inspect.kind, timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT);
    assert_eq!(inspect.reply.status, CommandStatus::Accepted);
    let intent = timed_item::decode_timed_item_intent(&inspect.request)
        .map_err(|error| format!("captured Sword Inspect request: {error:?}"))?;
    assert_eq!(intent.action, timed_item::TimedAction::Inspect);
    let inventory = fresh
        .inventories
        .iter()
        .rfind(|(sequence, _)| {
            *sequence > claim_reply.reply.server_sequence
                && *sequence < inspect.reply.server_sequence
        })
        .ok_or("no live claim inventory in the fresh session")?;
    let swords: Vec<_> = inventory
        .1
        .entries
        .iter()
        .filter(|entry| entry.appearance_id == SWORD_ITEM)
        .collect();
    let [carried] = swords.as_slice() else {
        return Err("fresh claim inventory did not show exactly one Exercise Sword".into());
    };
    assert_eq!(carried.handle, intent.target);
    assert_eq!(carried.count.get(), capture.delivery.quantity);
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
    panel: &mut StorePanel,
    exchange: &Exchange,
    code: wire::StorePurchaseCode,
) -> ReplayResult<wire::StorePurchaseResult> {
    assert_eq!(exchange.kind, wire::COMMAND_TYPE_STORE_PURCHASE);
    let action =
        command(exchange.kind, exchange.request.clone()).ok_or("captured purchase action")?;
    let action =
        request(panel, action).ok_or("Store panel did not accept captured purchase action")?;
    apply_exchange(panel, &action, exchange);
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
    let query = command(
        wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
        wire::encode_inbox_query(None),
    )
    .ok_or("Store Inbox query")?;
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
