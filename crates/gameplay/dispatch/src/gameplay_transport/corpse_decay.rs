//! D113/D135 and NIGHT-W1 decision 11: corpse deadlines are independent of ordinary Ground.
use super::ComposedFreshAdmission;
use crate::durability::item_decay_retire::CorpseDecayFence;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called by the server's one-second item clock, including with no connected players.
    /// The complete bounded read also recovers missed/partial drains after a restart. Each
    /// retirement re-proves the deadline and current scope authority inside the existing writer.
    pub(super) async fn drain_corpse_deadlines(&self) {
        self.drain_corpse_deadline_batch(1).await;
    }

    /// Share one bounded schedule observation across accelerated ticks. Each
    /// attributed retirement still acquires and commits its own durable fences.
    pub(super) async fn drain_corpse_deadline_batch(&self, budget: usize) {
        self.root
            .with_background_operation(self.drain_corpse_deadline_unit(budget))
            .await;
    }

    async fn drain_corpse_deadline_unit(&self, budget: usize) {
        let Some(permit) = self.spell_lane_permit().await else {
            return;
        };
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
        let mut schedule = match self
            .root
            .read_scoped_corpse_decay_schedule(self.character, fence.runtime_scope)
            .await
        {
            Ok(schedule) => schedule,
            Err(error) => {
                super::operator_event(&format!("corpse_decay_read_deferred reason={error}"));
                return;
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
        for (offset, corpse) in due
            .iter()
            .cycle()
            .skip(start)
            .take(budget.min(due.len()))
            .enumerate()
        {
            match self
                .root
                .retire_decayed_corpse(
                    &permit,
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
                    if let Ok(mut cursors) = self.states.background_cursors.lock() {
                        cursors.insert("corpse", start + offset + 1);
                    }
                }
                Err(error) => {
                    super::operator_event(&format!("corpse_decay_retire_deferred reason={error}"));
                }
            }
        }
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
            if let Some(&item) = candidates.get(cursor)
                && let Ok(mut exact) = self
                    .root
                    .read_corpse_schedule_page(self.character, fence.runtime_scope, Some(item))
                    .await
            {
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
        }
        let mut runtime = self.runtime.lock().await;
        if runtime
            .owner_fence()
            .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
            && runtime.binding().runtime_scope() == fence.runtime_scope
        {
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
        }
    }
}
