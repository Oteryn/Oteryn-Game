//! Crystal moviments_pythius_boss_teleport.lua:11-42: entering the boss room
//! removes the portal, turns the cave passage back into lava and restores the
//! steam and the pick target, so the next challenger can open the cave again.
use super::*;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::pythius_portal::{FIGHT, OPEN};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn close_pythius_portal(&self, map: &BundleMap) -> bool {
        self.quests().close_pythius_portal(map)
    }
}
