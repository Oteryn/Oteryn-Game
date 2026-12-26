//! Source-qualified native callbacks selected by the existing profile scheduler.
use super::*;
mod bog;
mod conditions;
mod death_items;
pub(in crate::gameplay_transport) mod ghulosh;
mod outburst_state;
#[cfg(test)]
#[allow(unused_imports)]
use crate::creature_auto_attack::ProfileAbilityProposal;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{ExactActorRef, MovementLocalPosition};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::plain_area;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::NativeCallbacks;
use sha2::Digest;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::NativeCallbacks;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::visual_position;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod retention_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod plain_area_tests;

/// The settlement of a source death action by the native callbacks, which reaches the admission.
pub(in crate::gameplay_transport) trait NativeCallbacksSettlement {
    async fn finish_source_death_action(
        &self,
        admission: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &crate::gameplay_transport::source_death::PreparedSourceDeathAction,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError>;
}

impl NativeCallbacksSettlement for NativeCallbacks {
    async fn finish_source_death_action(
        &self,
        admission: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &crate::gameplay_transport::source_death::PreparedSourceDeathAction,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError> {
        let callback = { self.owner.lock().await.death_items.callback(action)? };
        let Some(callback) = callback else {
            return Ok(());
        };
        let result = admission
            .root
            .commit_w01_death_ground(permit, admission.holder, &callback, action.now_us())
            .await;
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(error) => {
                #[cfg(test)]
                eprintln!(
                    "SRX3_W01_DEATH_ITEM_REFUSED event={} error={error:?}",
                    action.event().name()
                );
                return Err(error.into());
            }
        };
        admission.states.loop_ground.invalidate();
        self.owner
            .lock()
            .await
            .death_items
            .record(action, receipt.into_expiry())?;
        Ok(())
    }
}
