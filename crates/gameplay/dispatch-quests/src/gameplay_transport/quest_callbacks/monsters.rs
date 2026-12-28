//! Value-free monster plates derive occupancy from the current creature carrier.

use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn attempt_weapon_destruction_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        spawn: &world_callbacks::EncounterMonster,
    ) {
        use crate::content::CollisionClass;
        use crate::content::LogicalCell;

        let at = local(spawn.position);
        if self.movement_cells.index().lookup(
            self.movement_cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) != Ok(CollisionClass::Walkable)
            || map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(spawn.position), false)
            || runtime.positioned_melee_census().map_or(true, |census| {
                census
                    .iter()
                    .any(|(_, position, _)| position.position() == at)
            })
        {
            return;
        }
        if let Ok(policy) = runtime.companion_policy(&spawn.creature) {
            let _ = runtime.commit_quest_creature_spawn(&[(
                spawn.creature.as_str(),
                policy.maximum_health,
                at,
            )]);
        }
    }
}
