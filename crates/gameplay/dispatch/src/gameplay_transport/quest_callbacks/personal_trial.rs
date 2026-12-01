//! Preflight a personal STEP encounter before its durable progress receipt.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
pub(super) use oteryn_gameplay_dispatch_questcb::personal_trial::cleanup;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn personal_trial_ready(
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
        if pending.len() >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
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
