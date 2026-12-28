//! Preflight a personal STEP encounter before its durable progress receipt.

use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn personal_trial_ready(
        &self,
        runtime: &mut ChannelRuntimeV1,
        callback: &Callback,
        key: u64,
    ) -> bool {
        let Some(encounter) = &callback.effects.encounter else {
            return false;
        };
        let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return false;
        };
        if native.install_companion_policies(runtime).is_err() || runtime.owner_fence().is_err() {
            return false;
        }
        let Ok(pending) = self.states.quest_callbacks.timed.lock() else {
            return false;
        };
        if pending.len()
            >= crate::gameplay_transport::quest_callbacks::timed_encounter::MAX_TIMED_ENCOUNTERS
            || pending
                .iter()
                .any(|p| p.holds_source_key(key) || p.overlaps_merchant_wave(callback))
        {
            return false;
        }
        if callback.starts_merchant_wave()
            || world_callbacks::spike_mound::chances(callback).is_some()
        {
            // Digging and merchant waves settle even if placement fails at the spawn deadline.
            return encounter
                .monsters
                .iter()
                .all(|monster| runtime.companion_policy(&monster.creature).is_ok());
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let Ok(census) = runtime.positioned_melee_census() else {
            return false;
        };
        encounter.monsters.iter().all(|monster| {
            let at = local(monster.position);
            runtime.companion_policy(&monster.creature).is_ok()
                && !map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                )
                && !census
                    .iter()
                    .any(|(_, position, _)| position.position() == at)
                && self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
        })
    }
}
