//! S10 client replay: Rashid's weekday shop conversation and trade window reach the client as
//! `STATE_DOMAIN_NPC_CONVERSATION` / `STATE_DOMAIN_NPC_TRADE_WINDOW` deltas, consumed by
//! `Session::apply_state_delta` (`domain_dispatch.rs`) and exposed as
//! `SessionEvent::NpcConversation` / `SessionEvent::NpcTradeWindow`.
use super::*;
use crate::tests::npc_conversation_replay::{built, built_window, captured, replay_selected};
use oteryn_protocol_oteryn::{
    npc_service,
    trade_details::{
        CAPABILITY_NPC_PACKED_QUOTES_V1, CAPABILITY_TRADE_DETAILS_V1, NpcQuoteDetails,
    },
};

const NPC: [u8; 16] = [0x10; 16];

#[test]
fn e2e_s10_rashid_shop_conversation_and_window_replay() -> Result<(), BoxError> {
    let (frames, capabilities) = if let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let dir = std::path::Path::new(&dir);
        let selected = std::fs::read_to_string(dir.join("s10-capabilities.txt"))?
            .lines()
            .map(str::parse)
            .collect::<Result<Vec<u32>, _>>()?;
        (captured("s10", dir)?, selected)
    } else {
        let capabilities = vec![
            npc_service::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_TRADE_DETAILS_V1,
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
            CAPABILITY_NPC_PACKED_QUOTES_V1,
        ];
        let open = Some((NPC, 2));
        let window = npc_service::NpcTradeWindow {
            details: vec![NpcQuoteDetails {
                nested_sell_units: 0,
                name: "Rashid offer".into(),
                maximum_quantity: 5,
                packed: Some(oteryn_protocol_oteryn::trade_details::NpcPackedQuote {
                    maximum_quantity: 3,
                    stack_maximum: std::num::NonZeroU32::MIN,
                }),
            }],
            open: Some((
                EntityRef {
                    identity: NPC,
                    generation: 2,
                },
                9,
            )),
            offers: vec![npc_service::NpcOffer {
                item_definition_ref: 7,
                side: NpcTradeSide::Buy,
                count: 1,
                unit_price: 15,
            }],
        };
        (
            vec![
                built("hi", (21, 0), open, &["Welcome. Ask to {trade}."])?,
                built("trade", (23, 1), open, &["Here are my wares."])?,
                built_window("trade", (24, 0), (NPC, 2), &window, &capabilities)?,
            ],
            capabilities,
        )
    };
    assert!(
        frames
            .iter()
            .any(|frame| frame.domain == npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW),
        "S10 replay lacks the shop window frame"
    );
    replay_selected("s10", frames, &capabilities)
}
