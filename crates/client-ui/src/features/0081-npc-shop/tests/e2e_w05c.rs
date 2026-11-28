//! W05c replay ownership: `apply_conversation` and `apply_window` in
//! `crates/client-ui/src/features/0081-npc-shop/mod.rs` consume Rashid's real
//! conversation and trade-window domain payloads.
use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;
#[test]
fn w05c_rashid_payloads_replay_into_service_panel() -> TestResult {
    // Ordinary unit tests have no run capture. The live wrapper always supplies this path.
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let root = std::path::Path::new(&root);
    let conversation = std::fs::read(root.join("w05c-conversation.bin"))?;
    let window = std::fs::read(root.join("w05c-window.bin"))?;
    let expected = std::fs::read_to_string(root.join("w05c-expected.txt"))?;
    let details: bool = expected
        .trim()
        .strip_prefix("trade_details=")
        .ok_or("capture has no trade capability")?
        .parse()?;
    let expected_conversation = npc_service::decode_npc_conversation(&conversation)
        .map_err(|error| format!("captured conversation: {error:?}"))?;
    let expected_window = npc_service::decode_npc_trade_window_for(&window, details)
        .map_err(|error| format!("captured trade window: {error:?}"))?;
    let mut panel = NpcServicePanel::default();
    assert!(apply_conversation(&mut panel, &conversation));
    assert!(apply_window_for(&mut panel, &window, details));
    let shown_conversation = panel.conversation.as_ref().ok_or("conversation absent")?;
    let shown_window = panel.window.as_ref().ok_or("window absent")?;
    assert_eq!(shown_conversation, &expected_conversation);
    check_window(shown_window, &expected_window)?;
    let (actor, revision) = shown_window.open.ok_or("window closed")?;
    assert_eq!(shown_conversation.open.map(|open| open.0), Some(actor));
    assert!(revision > 0);

    let mut live = LiveShop {
        selected: true,
        conversation: Some(actor),
        ..Default::default()
    };
    crate::trade_details::apply_window(&mut live, expected_window.clone());
    check_window(&live.window, &expected_window)?;
    let expected_quotes: Vec<_> = expected_window
        .offers
        .iter()
        .enumerate()
        .map(|(offer_index, offer)| Quote {
            npc: actor,
            revision,
            offer_index,
            item: offer.item_definition_ref,
            side: offer.side,
            count: offer.count,
            price: offer.unit_price,
        })
        .collect();
    assert_eq!(live.quotes(), expected_quotes);

    let before = panel.clone();
    assert!(!apply_window_for(&mut panel, &[0xff, 0x00], details));
    assert!(!apply_conversation(&mut panel, &[0xff, 0x00]));
    assert_eq!(panel, before);
    Ok(())
}

fn check_window(
    shown: &npc_service::NpcTradeWindow,
    expected: &npc_service::NpcTradeWindow,
) -> TestResult {
    if shown != expected {
        return Err("replayed trade window changed its actor, revision, offers, or details".into());
    }
    Ok(())
}

#[test]
fn w05c_shop_comparison_refuses_same_count_wrong_offer() -> TestResult {
    use npc_service::{NpcOffer, NpcTradeSide, NpcTradeWindow};
    let offer = NpcOffer {
        item_definition_ref: 17,
        side: NpcTradeSide::Buy,
        count: 1,
        unit_price: 30,
    };
    let window = |offer| NpcTradeWindow {
        offers: vec![offer],
        ..Default::default()
    };
    let expected = window(offer);
    check_window(&expected, &expected)?;
    for changed in [
        NpcOffer {
            item_definition_ref: 18,
            ..offer
        },
        NpcOffer {
            side: NpcTradeSide::Sell,
            ..offer
        },
        NpcOffer {
            unit_price: 31,
            ..offer
        },
    ] {
        assert!(check_window(&window(changed), &expected).is_err());
    }
    Ok(())
}
