//! The lever of a native fight writes the cooldown of its boss for the whole party, with the paid
//! entry of `court_warlock`.
use super::court_warlock::SourceBossMember;
use super::*;
use crate::durability::boss_encounter::SourceBossLever;
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use oteryn_gameplay_quests::quest::entry_cooldowns as source;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::lever_of;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::{lever};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::entry_cooldowns::wait_words;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn tell_entry_waits(
        &self,
        map: &BundleMap,
        lever: SourceBossLever,
        session: GameSessionId,
        members: &[SourceBossMember],
        party: &[CurrentCharacterItemFence],
    ) {
        self.quests()
            .tell_entry_waits(map, lever, session, members, party)
            .await;
    }
}

#[cfg(test)]
#[path = "entry_cooldowns_tests.rs"]
mod tests;
