//! The lever of a native fight writes the cooldown of its boss for the whole party, with the paid
//! entry of `court_warlock`.
#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::durability::boss_encounter::SourceBossLever;
#[cfg(test)]
use oteryn_gameplay_quests::quest::entry_cooldowns as source;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::lever_of;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::lever;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::wait_words;

#[cfg(test)]
#[path = "entry_cooldowns_tests.rs"]
mod tests;
