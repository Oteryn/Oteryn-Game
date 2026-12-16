//! Replays the two server-only recordings from E01's routed PostgreSQL journey.
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_client_ui::npc_shop::*;
use npc_service::{CAPABILITY_NPC_PACKED_QUOTES_V1, CAPABILITY_TRADE_DETAILS_V1, NpcQuoteDetails};
use oteryn_protocol_oteryn::{self as wire, item_view, logout};
use std::path::Path;

#[path = "e2e_e01_tape.rs"]
mod tape;
use tape::{Exchange, ReplayResult, Tape};

#[test]
fn e01_real_server_payloads_replay_into_native_panels() -> ReplayResult {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        eprintln!("E01.client replay not executed. No qualification capture directory.");
        return Ok(());
    };
    replay(&Path::new(&root).join("e01"))
}

fn replay(root: &Path) -> ReplayResult {
    // Written from activated server content before any capture is opened.
    let oracle: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("server-oracle.json"))?)?;
    let value = |key| {
        oracle[key]
            .as_u64()
            .ok_or("missing E01 server oracle field")
    };
    let gold = u32::try_from(value("gold")?)?;
    let dagger = u32::try_from(value("item")?)?;
    let revision = value("catalogue_revision")?;
    let look = oracle["look"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("missing server Item description")?;
    let offers: Vec<(u32, u32, u32, u32)> = serde_json::from_value(oracle["offers"].clone())?;

    let original = std::fs::read(root.join("original.wire"))?;
    let relog = std::fs::read(root.join("relog.wire"))?;
    assert!(!original.is_empty());
    assert!(
        Tape::read(&original[..original.len() - 1]).is_err(),
        "a truncated recording must be refused"
    );
    let first = Tape::read(&original)?;
    let fresh = Tape::read(&relog)?;
    assert_ne!(
        first.accepted.game_session_id,
        fresh.accepted.game_session_id
    );
    assert_eq!(first.accepted.world_id, fresh.accepted.world_id);
    assert_eq!(first.accepted.channel_id, fresh.accepted.channel_id);
    let [
        hi,
        trade,
        inspect,
        buy1,
        buy2,
        buy3,
        sell,
        sell_all,
        keep,
        bye,
        bank_hi,
        zero,
        deposit_quote,
        deposit,
        withdraw_quote,
        withdraw,
        transfer_quote,
        transfer,
        balance,
        quit,
    ] = first.commands.as_slice()
    else {
        return Err("E01 original session command sequence incomplete".into());
    };
    let [fresh_hi, fresh_balance, fresh_quit] = fresh.commands.as_slice() else {
        return Err("E01 fresh session command sequence incomplete".into());
    };

    // Greeting and dagger quotes from Crystal 201189f8's sam.lua, lines 154 and 180.
    let mut dialogue = DialoguePanel::default();
    let mut service = NpcServicePanel::default();
    let sam = first.npc("Sam")?;
    let paulie = first.npc("Paulie")?;
    conversation(
        hi,
        &mut service,
        &mut dialogue,
        Some(sam),
        "Welcome to my shop, adventurer Fixture Hero! I {trade} with weapons and armor.",
    )?;
    trade.npc_ok()?;
    assert!(apply_window(
        &mut service,
        trade.delta(npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW)?
    ));
    let window = service.window.as_ref().ok_or("Sam's shop did not open")?;
    assert_eq!(window.open, Some((sam, revision)));
    assert_eq!(
        window
            .offers
            .iter()
            .map(|row| (
                row.item_definition_ref,
                row.side as u32,
                row.count,
                row.unit_price
            ))
            .collect::<Vec<_>>(),
        offers,
        "the window must match the independent server catalogue",
    );
    assert!(offers.contains(&(dagger, NpcTradeSide::Buy as u32, 1, 5)));
    assert!(offers.contains(&(dagger, NpcTradeSide::Sell as u32, 1, 2)));
    let before = service.clone();
    assert!(!apply_window(&mut service, &[0xff, 0x00]));
    assert_eq!(service, before);

    let mut shop = NpcShopPanel {
        selected: true,
        ..NpcShopPanel::default()
    };
    shop_result(inspect, &mut shop, look, 0, 0)?;
    let mut bag = oteryn_client_ui::inventory::InventoryPanel::default();
    inventory(&mut bag, &first.inventory, gold, dagger, (100, 0))?;
    for (command, expected) in [
        (buy1, (95, 1)),
        (buy2, (90, 2)),
        (buy3, (85, 3)),
        (sell, (87, 2)),
        (sell_all, (91, 0)),
        (keep, (86, 1)),
    ] {
        if command.result.command_id == sell_all.result.command_id {
            shop_result(command, &mut shop, "Sold 2 units for 4 gold", 2, 4)?;
        } else {
            command.npc_ok()?;
        }
        inventory(
            &mut bag,
            command.delta(item_view::STATE_DOMAIN_CHARACTER_INVENTORY)?,
            gold,
            dagger,
            expected,
        )?;
    }
    conversation(
        bye,
        &mut service,
        &mut dialogue,
        None,
        "Good bye and come again, Fixture Hero.",
    )?;
    assert!(service.window.is_none());

    // The game's BANK-NPC command owner defines the prompt/result wording and amounts.
    for (command, line) in [
        (
            bank_hi,
            "Welcome to the bank. I can help with your account balance, deposits, withdrawals and transfers.",
        ),
        (zero, "Your account balance is 0 gold."),
        (deposit_quote, "Do you want to deposit 10 gold?"),
        (deposit, "You have deposited 10 gold."),
        (withdraw_quote, "Do you want to withdraw 5 gold?"),
        (withdraw, "You have withdrawn 5 gold."),
        (
            transfer_quote,
            "Do you want to transfer 3 gold to Bank Friend?",
        ),
        (
            transfer,
            "Very well. You have transferred 3 gold to Bank Friend.",
        ),
        (balance, "Your account balance is 2 gold."),
    ] {
        conversation(command, &mut service, &mut dialogue, Some(paulie), line)?;
    }
    inventory(
        &mut bag,
        deposit.delta(item_view::STATE_DOMAIN_CHARACTER_INVENTORY)?,
        gold,
        dagger,
        (76, 1),
    )?;
    inventory(
        &mut bag,
        withdraw.delta(item_view::STATE_DOMAIN_CHARACTER_INVENTORY)?,
        gold,
        dagger,
        (81, 1),
    )?;
    assert!(!transfer.has_delta(item_view::STATE_DOMAIN_CHARACTER_INVENTORY));
    quit.logout()?;

    // The accepted new session starts with closed panels and its own durable inventory snapshot.
    let mut service = NpcServicePanel::default();
    let mut dialogue = DialoguePanel::default();
    let mut bag = oteryn_client_ui::inventory::InventoryPanel::default();
    assert!(apply_conversation(&mut service, &fresh.closed_conversation));
    assert_eq!(
        service.conversation.as_ref().and_then(|value| value.open),
        None
    );
    assert!(apply_window(&mut service, &fresh.closed_window));
    let window = service
        .window
        .as_ref()
        .ok_or("fresh shop snapshot missing")?;
    assert_eq!(*window, npc_service::NpcTradeWindow::default());
    inventory(&mut bag, &fresh.inventory, gold, dagger, (81, 1))?;
    let paulie = fresh.npc("Paulie")?;
    conversation(
        fresh_hi,
        &mut service,
        &mut dialogue,
        Some(paulie),
        "Welcome to the bank. I can help with your account balance, deposits, withdrawals and transfers.",
    )?;
    conversation(
        fresh_balance,
        &mut service,
        &mut dialogue,
        Some(paulie),
        "Your account balance is 2 gold.",
    )?;
    fresh_quit.logout()?;
    Ok(())
}

fn conversation(
    command: &Exchange<'_>,
    service: &mut NpcServicePanel,
    dialogue: &mut DialoguePanel,
    actor: Option<EntityRef>,
    text: &str,
) -> ReplayResult {
    command.npc_ok()?;
    let bytes = command.delta(npc_service::STATE_DOMAIN_NPC_CONVERSATION)?;
    assert!(apply_conversation(service, bytes));
    let value = npc_service::decode_npc_conversation(bytes).map_err(tape::debug)?;
    assert_eq!(service.conversation.as_ref(), Some(&value));
    assert_eq!(
        value.open,
        actor.map(|npc| (npc, npc_service::NpcConversationState::Open))
    );
    assert_eq!(value.lines, [text]);
    dialogue.apply(value);
    assert_eq!(dialogue.open, actor.is_some());
    assert_eq!(dialogue.target, actor);
    assert_eq!(dialogue.text(), text);
    Ok(())
}

fn shop_result(
    command: &Exchange<'_>,
    panel: &mut NpcShopPanel,
    text: &str,
    units: u32,
    gold: u64,
) -> ReplayResult {
    let decoded = npc_shop::decode_npc_shop_result(command.result.payload).map_err(tape::debug)?;
    assert_eq!(decoded.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        (decoded.sold_units, decoded.total_gold_units),
        (units, gold)
    );
    apply_result(
        panel,
        &NpcShopResponse {
            status: command.result.status,
            result: Some(decoded),
        },
    );
    assert_eq!(panel_text(panel), text);
    Ok(())
}

fn inventory(
    panel: &mut oteryn_client_ui::inventory::InventoryPanel,
    bytes: &[u8],
    gold: u32,
    dagger: u32,
    expected: (u32, u32),
) -> ReplayResult {
    panel.apply(Some(
        item_view::decode_character_inventory(bytes).map_err(tape::debug)?,
    ));
    let rows = panel.rows();
    let units = |item| {
        rows.iter()
            .filter(|entry| entry.item_definition_ref.get() == item)
            .map(|entry| entry.count.get())
            .sum::<u32>()
    };
    assert_eq!((units(gold), units(dagger)), expected);
    Ok(())
}

#[test]
fn e01_detailed_quotes_replay_into_native_panels() -> ReplayResult {
    let (conversation, window, look, expected, capabilities) = {
        let npc = EntityRef {
            identity: [7; 16],
            generation: 3,
        };
        let conversation = npc_service::NpcConversation {
            open: Some((npc, npc_service::NpcConversationState::Open)),
            lines: vec!["Welcome. {trade}, {deposit}, {withdraw}, or {transfer}?".into()],
        };
        let window = npc_service::NpcTradeWindow {
            details: vec![NpcQuoteDetails {
                name: "Backpack".into(),
                maximum_quantity: 10,
                packed: None,
            }],
            open: Some((npc, 11)),
            offers: vec![npc_service::NpcOffer {
                item_definition_ref: 42,
                side: NpcTradeSide::Buy,
                count: 1,
                unit_price: 9,
            }],
        };
        let result = npc_shop::NpcShopResult {
            disposition: NpcIntentDisposition::Ok,
            look_text: "A sturdy backpack.".into(),
            sold_units: 0,
            total_gold_units: 0,
        };
        (
            npc_service::encode_npc_conversation(&conversation)
                .map_err(|error| format!("{error:?}"))?,
            npc_service::encode_npc_trade_window_selected(&window, true, true)
                .map_err(|error| format!("{error:?}"))?,
            npc_shop::encode_npc_shop_result(&result).map_err(|error| format!("{error:?}"))?,
            "conversation_open=true\nconversation_lines=Welcome. {trade}, {deposit}, {withdraw}, or {transfer}?\noffers=1\nlook=A sturdy backpack.\n",
            vec![CAPABILITY_TRADE_DETAILS_V1, CAPABILITY_NPC_PACKED_QUOTES_V1],
        )
    };

    let mut service = NpcServicePanel::default();
    assert!(apply_conversation(&mut service, &conversation));
    if capabilities.contains(&CAPABILITY_TRADE_DETAILS_V1) {
        assert!(!apply_window(&mut NpcServicePanel::default(), &window));
    }
    assert!(apply_window_selected(&mut service, &window, &capabilities));
    let decoded = npc_shop::decode_npc_shop_result(&look).map_err(|error| format!("{error:?}"))?;
    let mut shop = NpcShopPanel {
        selected: true,
        ..NpcShopPanel::default()
    };
    apply_result(
        &mut shop,
        &NpcShopResponse {
            status: CommandStatus::Accepted,
            result: Some(decoded),
        },
    );
    let conversation = service.conversation.as_ref().ok_or("conversation absent")?;
    let window = service.window.as_ref().ok_or("window absent")?;
    let visible = format!(
        "conversation_open={}\nconversation_lines={}\noffers={}\nlook={}\n",
        conversation.open.is_some(),
        conversation.lines.join("|"),
        window.offers.len(),
        panel_text(&shop)
    );
    assert_eq!(visible, expected);

    let decoded_conversation =
        npc_service::decode_npc_conversation(&conversation_payload(&service)?)
            .map_err(|error| format!("{error:?}"))?;
    let mut dialogue = DialoguePanel::default();
    dialogue.apply(decoded_conversation);
    assert_eq!(dialogue.text(), conversation.lines.join("\n"));

    let before = service.clone();
    assert!(!apply_window(&mut service, &[0xff, 0x00]));
    assert_eq!(service, before);
    Ok(())
}

fn conversation_payload(panel: &NpcServicePanel) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    npc_service::encode_npc_conversation(panel.conversation.as_ref().ok_or("conversation absent")?)
        .map_err(|error| format!("{error:?}").into())
}
