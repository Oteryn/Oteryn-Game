//! Channel-local delayed quest effects. The source-owner loop supplies monotonic time
//! and applies each due event under the existing runtime turn.

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scheduler::QuestScheduler;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scheduler::add_event_deadline;

#[cfg(test)]
mod tests;
