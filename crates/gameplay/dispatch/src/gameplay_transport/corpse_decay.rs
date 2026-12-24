//! D113/D135 and NIGHT-W1 decision 11: corpse deadlines are independent of ordinary Ground.
use super::channel_journal::Corpses;
use super::{CheckoutOutcome, ComposedFreshAdmission};
use crate::durability::item_decay_retire::CorpseDecayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called by the server's one-second item clock, including with no connected players.
    /// The complete bounded read also recovers missed/partial drains after a restart. Each
    /// retirement re-proves the deadline and current scope authority inside the existing writer.
    pub(super) async fn drain_corpse_deadlines(&self) {
        self.drain_corpse_deadline_batch(1).await;
    }

    /// Reuse the lane permit across passes. Each pass reads a fresh schedule
    /// and each retirement still re-proves the durable fences.
    pub(super) async fn drain_corpse_deadline_batch(&self, budget: usize) {
        self.root
            .with_background_operation(self.drain_corpse_deadline_unit(budget))
            .await;
    }

    async fn drain_corpse_deadline_unit(&self, budget: usize) {
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        let mut batch_fence = None;
        for _ in 0..budget {
            let fence = {
                let runtime = self.runtime.lock().await;
                if runtime.binding().world_id() != self.world_id {
                    return;
                }
                let Ok(owner) = runtime.owner_fence() else {
                    return;
                };
                CorpseDecayFence {
                    runtime_scope: runtime.binding().runtime_scope(),
                    scope_ownership_generation: owner.generation(),
                }
            };
            if batch_fence.is_some_and(|previous| previous != fence) {
                break;
            }
            batch_fence = Some(fence);
            if !self.drain_corpse_deadline_pass(&permit, fence).await {
                break;
            }
        }
    }

    async fn drain_corpse_deadline_pass(
        &self,
        permit: &SpellLanePermit,
        fence: CorpseDecayFence,
    ) -> bool {
        let mut schedule = match self
            .root
            .checkout_corpse_schedule_page(self.character, fence.runtime_scope, None)
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(schedule) => schedule,
            CheckoutOutcome::Busy(_) => return false,
            CheckoutOutcome::Failed(error) => {
                super::operator_event(&format!("corpse_decay_read_deferred reason={error}"));
                return false;
            }
        };
        let mut live: Vec<_> = schedule
            .corpses
            .iter()
            .map(|corpse| corpse.corpse_item_instance_id)
            .collect();
        let due: Vec<_> = schedule
            .corpses
            .iter()
            .filter(|corpse| {
                corpse
                    .decay_at_unix_ms
                    .is_some_and(|deadline| deadline <= schedule.database_now_unix_ms)
            })
            .collect();
        let start = self.background_start("corpse", due.len());
        let retired = if let Some(corpse) = due.get(start) {
            if let Ok(mut cursors) = self.states.background_cursors.lock() {
                cursors.insert("corpse", start + 1);
            }
            // The lane is held here, so nobody waits for the save of loot. The corpse stays due.
            let decayed = [corpse.corpse_item_instance_id];
            let Some(_corpse_write) = self.states.corpse_write(Corpses::These(&decayed)) else {
                return false;
            };
            match self
                .root
                .retire_decayed_corpse(
                    permit,
                    self.character,
                    self.holder,
                    fence,
                    corpse.corpse_item_instance_id,
                )
                .await
            {
                Ok(_) => {
                    live.retain(|item| *item != corpse.corpse_item_instance_id);
                    if corpse.loop_ground_spatial_position.is_some() {
                        self.states.loop_ground.invalidate();
                    }
                    true
                }
                Err(error) => {
                    super::operator_event(&format!("corpse_decay_retire_deferred reason={error}"));
                    false
                }
            }
        } else {
            false
        };
        // An incomplete page cannot prove absence. Rotate through bindings
        // outside it, checking one exact Ground row per pass under the same lane.
        let mut confirmed_absent = None;
        if !schedule.complete {
            let candidates: Vec<_> = self
                .runtime
                .lock()
                .await
                .corpse_item_binding_ids()
                .into_iter()
                .filter(|item| !live.contains(item))
                .collect();
            let cursor = self.background_start("corpse_projection", candidates.len());
            if let Some(&item) = candidates.get(cursor) {
                match self
                    .root
                    .checkout_corpse_schedule_page(self.character, fence.runtime_scope, Some(item))
                    .await
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(mut exact) => {
                        if let Some(row) = exact.corpses.pop() {
                            live.push(row.corpse_item_instance_id);
                            schedule.corpses.push(row);
                        } else {
                            confirmed_absent = Some(item);
                        }
                        if let Ok(mut cursors) = self.states.background_cursors.lock() {
                            cursors.insert("corpse_projection", cursor + 1);
                        }
                    }
                    CheckoutOutcome::Busy(_) => {}
                    CheckoutOutcome::Failed(error) => super::operator_event(&format!(
                        "corpse_decay_projection_deferred reason={error}"
                    )),
                }
            }
        }
        let mut runtime = self.runtime.lock().await;
        if runtime
            .owner_fence()
            .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
            && runtime.binding().runtime_scope() == fence.runtime_scope
        {
            let removed_from_view = retired
                || ((schedule.complete || confirmed_absent.is_some())
                    && runtime.visible_corpses().iter().any(|corpse| {
                        let item = corpse.item.item_instance_id;
                        confirmed_absent == Some(item)
                            || (schedule.complete && !live.contains(&item))
                    }));
            // A cache containing off-page items must be rebuilt from Ground custody.
            self.states
                .loop_ground
                .reconcile_ground_corpses(fence.runtime_scope, &live);
            if let Some(item) = confirmed_absent {
                let _ = runtime.set_corpse_item_ground_position(item, None);
            }
            if schedule.complete {
                let _ = runtime.retain_live_corpse_items(&live);
            }
            for corpse in &schedule.corpses {
                if !live.contains(&corpse.corpse_item_instance_id) {
                    if !schedule.complete {
                        self.states.loop_ground.invalidate();
                        let _ = runtime
                            .set_corpse_item_ground_position(corpse.corpse_item_instance_id, None);
                    }
                    continue;
                }
                if let Some(position) = corpse.relocated_position() {
                    let _ = runtime.relocate_corpse_item(corpse.corpse_item_instance_id, position);
                }
                let _ = runtime.refresh_corpse_item(
                    corpse.corpse_item_instance_id,
                    &corpse.definition.family,
                    &corpse.definition.production_key,
                    &corpse.definition.revision_ref,
                );
            }
            if removed_from_view {
                // A connection holding the corpse open must also refresh its container.
                self.states
                    .item_deadline_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::Release);
            }
            return retired;
        }
        false
    }
}
