//! Carried tools on whatever a map object shows now, and the tool that nothing else takes.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::live_targets::LiveTarget;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::live_targets::matches;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::live_targets::place;

#[cfg(test)]
#[path = "live_targets_tests.rs"]
mod tests;
