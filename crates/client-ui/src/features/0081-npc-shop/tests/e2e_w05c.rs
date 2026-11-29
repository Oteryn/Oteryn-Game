//! Guard against comparing NPC shop windows by offer count alone.
use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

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
