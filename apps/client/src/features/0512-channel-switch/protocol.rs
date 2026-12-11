//! chsw (capability 512): server answers for the Change Channel window.
#[path = "exchange.rs"]
pub(super) mod exchange;
use crate::play::{Outbox, mailbox::lock};

/// Client wall clock in ms; it only times the cooldown the server reported.
pub(in crate::play) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

impl Outbox {
    pub(in crate::play) fn channel_switch_initialize(&self, selected: bool) {
        lock(&self.0).channel_switch.selected = selected;
    }

}
