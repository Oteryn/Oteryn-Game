//! Receipt-only settlement for legacy House routes with opaque live failures.

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, encode_npc_intent_result};

pub fn npc_purchase_reply(committed: bool) -> (bool, Vec<u8>) {
    let disposition = if committed {
        NpcIntentDisposition::Ok
    } else {
        NpcIntentDisposition::Rejected
    };
    (!committed, encode_npc_intent_result(disposition))
}

pub fn failed<T>(error: &crate::durability::DurabilityError) -> Option<T> {
    oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(error);
    None
}
