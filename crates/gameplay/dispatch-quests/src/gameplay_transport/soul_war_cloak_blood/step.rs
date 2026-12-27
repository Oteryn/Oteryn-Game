//! Native blood entry uses the same retained Item/HP delivery as Primal pods.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_cloak_blood::step::stage;
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn resolve_cloak_blood_steps(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, crate::durability::HolderBusy> {
        for _ in 0..32 {
            let pending = self
                .states
                .spell_states
                .lock()
                .await
                .cloak_blood_steps
                .first()
                .map(Arc::clone);
            let Some(pending) = pending else {
                return Ok(true);
            };
            let receipt = match self
                .root
                .commit_cloak_blood_step(permit, self.character, self.holder, &pending.source)
                .await
            {
                Ok(receipt) => receipt,
                // The retained step keeps its source; the lane owner retries through the FIFO.
                Err(crate::durability::spell_item_transaction::SpellItemError::Durability(
                    error,
                )) => {
                    if let Some(busy) = crate::durability::classify_checkout_error(&error) {
                        return Err(busy);
                    }
                    return Ok(false);
                }
                Err(error) => {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("Cloak blood STEP commit: {error:?}");
                    #[cfg(not(any(test, feature = "test-support")))]
                    let _ = error;
                    return Ok(false);
                }
            };
            self.states.loop_ground.invalidate();
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let Some(index) = states
                .cloak_blood_steps
                .iter()
                .position(|step| Arc::ptr_eq(step, &pending))
            else {
                continue;
            };
            if let Some(receipt) = receipt {
                let Some(native) = self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                else {
                    return Ok(false);
                };
                for (event, percent) in receipt
                    .percentages()
                    .iter()
                    .enumerate()
                    .skip(pending.applied.load(Ordering::Relaxed))
                {
                    let damage = u32::try_from(
                        u64::from(pending.maximum_health) * u64::from(*percent) / 100,
                    );
                    let Ok(damage) = damage else {
                        return Ok(false);
                    };
                    let hit = states.apply_soul_war_blood_loss(
                        &runtime,
                        native,
                        pending.actor,
                        pending.session,
                        damage,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            self.owner_now().get(),
                        ),
                    );
                    if hit.is_none() && !states.is_dead(pending.actor) {
                        return Ok(false);
                    }
                    pending.applied.store(event + 1, Ordering::Relaxed);
                }
            }
            states.cloak_blood_steps.remove(index);
            states.cloak_blood_cells.remove(&pending.cell);
        }
        Ok(self
            .states
            .spell_states
            .lock()
            .await
            .cloak_blood_steps
            .is_empty())
    }
}
