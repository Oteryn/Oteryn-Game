//! Session-fenced recipient review and Platform-authoritative gifts.

use oteryn_protocol_oteryn::coin_transfer as wire;
use serde_json::Value;

pub fn reply(v: Value) -> Option<Vec<u8>> {
    wire::encode_reply(&v.to_string())
        .map_err(|_| refused_step("reply_encode", "invalid_reply"))
        .ok()
}

/// Names the step that returned no reply; the connection then closes.
pub fn refused_step(stage: &'static str, cause: &'static str) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=coin_transfer_refused stage={stage} cause={cause}"
    ));
}

pub fn step<T>(
    stage: &'static str,
    result: Result<T, crate::durability::DurabilityError>,
) -> Option<T> {
    result
        .map_err(|error| {
            refused_step(
                stage,
                oteryn_gameplay_dispatch_core::gameplay_transport::logout::durability_failure_kind(
                    &error,
                ),
            )
        })
        .ok()
}

pub fn uuid(v: &[u8; 16]) -> String {
    let h = v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}
