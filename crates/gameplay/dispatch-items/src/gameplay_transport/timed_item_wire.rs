//! Timed results and the item-view deltas of a known committed command.

use oteryn_protocol_oteryn::timed_item::{TimedDisposition, decode_timed_item_result};

// Keep negotiation scoped to this dispatch across the shared authority interface.
tokio::task_local! {
    pub static ALLOW_REFUSAL_REVISION: bool;
}

pub fn refusal_revision_selected() -> bool {
    ALLOW_REFUSAL_REVISION.try_get().unwrap_or_default()
}

pub fn accepted(payload: &[u8]) -> bool {
    decode_timed_item_result(payload).is_ok_and(|result| result.disposition == TimedDisposition::Ok)
}
