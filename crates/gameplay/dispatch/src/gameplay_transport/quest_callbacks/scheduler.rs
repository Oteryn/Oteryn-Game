//! Channel-local delayed quest effects. The source-owner loop supplies monotonic time
//! and applies each due event under the existing runtime turn.

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scheduler::QuestScheduler;

const ADD_EVENT_MIN_DELAY_MS: u32 = 100;

pub(super) fn add_event_deadline(now_us: u64, delay_ms: u32) -> Option<u64> {
    now_us.checked_add(u64::from(delay_ms.max(ADD_EVENT_MIN_DELAY_MS)) * 1000)
}

#[cfg(test)]
mod tests;
