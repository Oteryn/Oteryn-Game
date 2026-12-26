//! Core part of `gameplay_transport::timed_item_wire`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::timed_item::TimedDisposition;
use oteryn_protocol_oteryn::timed_item::TimedItemResult;
use oteryn_protocol_oteryn::timed_item::decode_timed_item_result_with_refusal_revision;
use oteryn_protocol_oteryn::timed_item::encode_timed_item_result;

pub fn reply(payload: Vec<u8>, allow_refusal_revision: bool) -> Option<(CommandStatus, Vec<u8>)> {
    let Ok(result) = decode_timed_item_result_with_refusal_revision(&payload) else {
        return Some((CommandStatus::Rejected, payload));
    };
    if result.disposition == TimedDisposition::Ok {
        return Some((CommandStatus::Accepted, payload));
    }
    // Durable results retain the authoritative revision, including on replay.
    // Project the refusal to the capability-39 layout for this connection only.
    let payload = if !allow_refusal_revision && result.revision != 0 {
        encode_timed_item_result(TimedItemResult::refused(result.disposition)).ok()?
    } else {
        payload
    };
    Some((CommandStatus::Rejected, payload))
}
