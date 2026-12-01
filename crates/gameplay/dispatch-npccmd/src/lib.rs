//! NPC command rules shared by the gameplay transport.

use oteryn_gameplay_dispatch_core::NpcTalkOutcome;
use oteryn_protocol_oteryn::npc_service::{
    NpcConversation, NpcConversationState, NpcIntentDisposition, NpcTalkIntent,
};

pub mod bank_balance;
pub mod bank_dialogue;
pub mod catalogue_track_mutation;
pub mod jimmy;
pub mod mordecai_shop;
pub mod reward_offers;
pub mod service_context;

pub fn bank_reply(intent: &NpcTalkIntent, line: String) -> NpcTalkOutcome {
    reply_with_state(intent, line, NpcConversationState::Open)
}

pub fn reply_with_state(
    intent: &NpcTalkIntent,
    line: String,
    state: NpcConversationState,
) -> NpcTalkOutcome {
    NpcTalkOutcome {
        unknown: false,
        inventory_changed: false,
        disposition: NpcIntentDisposition::Ok,
        conversation: Some(NpcConversation {
            open: Some((intent.npc_actor, state)),
            lines: vec![line],
        }),
        window: None,
    }
}
