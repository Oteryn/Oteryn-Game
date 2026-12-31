//! Core part of `gameplay_transport::corpse_decay`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::CheckoutOutcome;
use super::channel_journal::Corpses;
use crate::durability::item_decay_retire::CorpseDecayDeadline;
use crate::durability::item_decay_retire::CorpseDecayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::AdmissionOwners;
use std::collections::BTreeSet;

/// With more bodies than these, the comparison of all of them with the stored Ground costs too much
/// for each pass. It repairs what a lost answer left behind, so it may wait for
/// [`PASSES_PER_COMPARISON`]. What is due leaves at its time all the same.
const COMPARED_EACH_PASS: usize = 1_024;

/// A pass comes at least once a second.
const PASSES_PER_COMPARISON: usize = 5;

impl AdmissionOwners<'_, '_, '_> {
    /// The corpses that lie in memory alone look older, and leave at their time. This asks the
    /// store nothing and needs no lane.
    pub async fn age_corpses_in_memory(&self) {
        let Some(journal) = self.states.journal.get() else {
            return;
        };
        let mut runtime = self.runtime.lock().await;
        // The runtime first, so that a stage which is over never follows a newer one.
        let aged = journal.age_held_corpses();
        let mut shown = super::list_corpse::hide_due_corpses(&mut runtime, &aged.gone);
        for (corpse, definition) in &aged.changed {
            shown |= runtime
                .refresh_corpse_item(
                    *corpse,
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_ok();
        }
        if shown {
            self.states
                .item_deadline_epoch
                .fetch_add(1, std::sync::atomic::Ordering::Release);
        }
    }

    /// Retire up to `most` of `due`, beginning with the first. Answers the ones that are gone.
    pub async fn retire_due_corpses(
        &self,
        permit: &SpellLanePermit,
        fence: CorpseDecayFence,
        due: &[&CorpseDecayDeadline],
        most: usize,
    ) -> BTreeSet<[u8; 16]> {
        // The lane is held here, so nobody waits for the save of loot. Such a corpse stays due.
        let ids: Vec<_> = due
            .iter()
            .map(|corpse| corpse.corpse_item_instance_id)
            .filter(|corpse| {
                self.states
                    .corpse_write(Corpses::These(&[*corpse]))
                    .is_some()
            })
            .take(most)
            .collect();
        let Some(&first) = ids.first() else {
            return BTreeSet::new();
        };
        let Some(_corpse_write) = self.states.corpse_write(Corpses::These(&ids)) else {
            return BTreeSet::new();
        };
        // One corpse alone goes this way too: the single route retires what lies in a corpse in
        // transactions of its own, so a corpse that is refused in the end would stay empty.
        if most > 1 {
            match self
                .root
                .retire_decayed_corpses(permit, self.character, self.holder, fence, &ids)
                .await
            {
                Ok(done) => {
                    if let Some(reason) = done.reason {
                        super::operator_event(&format!(
                            "corpse_decay_retire_deferred corpses={} reason={reason}",
                            done.refused
                        ));
                    }
                    return done.retired.into_iter().collect();
                }
                // Nothing is known about any of them. One corpse by itself shows its own reason.
                Err(error) => super::operator_event(&format!(
                    "corpse_decay_retire_deferred corpses={} reason={error}",
                    ids.len()
                )),
            }
        }
        match self
            .root
            .retire_decayed_corpse(permit, self.character, self.holder, fence, first)
            .await
        {
            Ok(_) => BTreeSet::from([first]),
            Err(error) => {
                super::operator_event(&format!("corpse_decay_retire_deferred reason={error}"));
                BTreeSet::new()
            }
        }
    }

    /// Whether this pass compares every body with the stored Ground. `bodies` is how many there are.
    pub fn compares_all_corpses(&self, bodies: usize) -> bool {
        if bodies <= COMPARED_EACH_PASS {
            return true;
        }
        let Ok(mut cursors) = self.states.background_cursors.lock() else {
            return true;
        };
        let pass = cursors.entry("corpse_comparison").or_insert(0);
        *pass = pass.wrapping_add(1);
        *pass % PASSES_PER_COMPARISON == 1
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// `None`: nothing was retired. Else whether more corpses are due.
    pub async fn drain_corpse_deadline_pass(
        &self,
        permit: &SpellLanePermit,
        fence: CorpseDecayFence,
        most: usize,
    ) -> Option<bool> {
        let mut schedule = match self
            .root
            .checkout_corpse_schedule_page(self.character, fence.runtime_scope, None)
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(schedule) => schedule,
            CheckoutOutcome::Busy(_) => return None,
            CheckoutOutcome::Failed(error) => {
                super::operator_event(&format!("corpse_decay_read_deferred reason={error}"));
                return None;
            }
        };
        let in_memory = self
            .states
            .journal
            .get()
            .map_or(0, |journal| journal.held_corpses_len());
        // A page that is not complete looks for the corpses outside it, one in each pass.
        let compares = !schedule.complete
            || self.compares_all_corpses(schedule.corpses.len().saturating_add(in_memory));
        let mut live: BTreeSet<_> = schedule
            .corpses
            .iter()
            .filter(|_| compares)
            .map(|corpse| corpse.corpse_item_instance_id)
            .collect();
        // Players see these corpses already. Their save and their record both need the lane that is
        // held here, so nothing is between the schedule and this list.
        if let Some(journal) = self.states.journal.get() {
            // A page that is not complete does not count them, so nothing more finds a place.
            journal.stored_corpses(if schedule.complete {
                schedule.counted
            } else {
                usize::MAX
            });
            if compares {
                live.extend(journal.corpses_in_memory());
            }
        }
        let mut due: Vec<_> = schedule
            .corpses
            .iter()
            .filter(|corpse| {
                corpse.decay_at_unix_ms.is_some_and(|deadline| {
                    let now = schedule.database_now_unix_ms;
                    // The store counts on through a hold of the Channel, this owner does not.
                    self.states
                        .journal
                        .get()
                        .map_or(deadline <= now, |journal| {
                            journal.stored_corpse_is_over(
                                (corpse.materialized_at_unix_ms, deadline),
                                now,
                            )
                        })
                })
            })
            .collect();
        // A corpse that cannot be retired must not stand in the way of the others: every pass
        // begins behind the last one that it took.
        let start = self.background_start("corpse", due.len());
        due.rotate_left(start);
        // With the list on a corpse leaves the view at its time and its commit follows. One that
        // is refused stays out of view and is tried again in the next round. A corpse that was
        // dragged is an Item of the Ground copy and leaves with its commit.
        if self.states.journal.get().is_some() {
            let ids: Vec<_> = due
                .iter()
                .filter(|corpse| corpse.loop_ground_spatial_position.is_none())
                .map(|corpse| corpse.corpse_item_instance_id)
                .collect();
            let mut runtime = self.runtime.lock().await;
            if runtime.binding().runtime_scope() == fence.runtime_scope
                && runtime
                    .owner_fence()
                    .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
                && super::list_corpse::hide_due_corpses(&mut runtime, &ids)
            {
                self.states
                    .item_deadline_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::Release);
            }
        }
        let gone = self.retire_due_corpses(permit, fence, &due, most).await;
        if !due.is_empty()
            && let Ok(mut cursors) = self.states.background_cursors.lock()
        {
            cursors.insert("corpse", start + gone.len().max(1));
        }
        if due.iter().any(|corpse| {
            corpse.loop_ground_spatial_position.is_some()
                && gone.contains(&corpse.corpse_item_instance_id)
        }) {
            self.states.loop_ground.invalidate_items();
        }
        live.retain(|item| !gone.contains(item));
        let retired = !gone.is_empty();
        let left = due.len() > gone.len();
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
                            live.insert(row.corpse_item_instance_id);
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
            for corpse in schedule.corpses.iter().filter(|row| row.unsealed_visit) {
                if let Some((actor, session, at)) = self
                    .states
                    .quest_callbacks
                    .wake_visit(&mut runtime, corpse.corpse_item_instance_id)
                {
                    self.states.chat.publish_private_monster_speech(
                        &runtime,
                        actor,
                        session,
                        oteryn_protocol_oteryn::world_spatial::ActorPosition {
                            x: at.x,
                            y: at.y,
                            floor: at.floor,
                        },
                        oteryn_gameplay_content::content::visit_spawn::TAUNT,
                    );
                }
            }
            if !compares {
                for item in &gone {
                    let _ = runtime.set_corpse_item_ground_position(*item, None);
                }
                if retired {
                    // The containers of these bodies close, and the cached Ground still has them.
                    self.states.loop_ground.forget_corpses(&gone);
                    self.states
                        .item_deadline_epoch
                        .fetch_add(1, std::sync::atomic::Ordering::Release);
                }
                return retired.then_some(left);
            }
            let mut removed_from_view = retired;
            // A cache containing off-page items must be rebuilt from Ground custody.
            self.states
                .loop_ground
                .reconcile_ground_corpses(fence.runtime_scope, &live);
            if let Some(item) = confirmed_absent {
                removed_from_view |= runtime.visible_corpse_item(item).is_some();
                let _ = runtime.set_corpse_item_ground_position(item, None);
            }
            if schedule.complete {
                removed_from_view |= runtime.retain_live_corpse_items(&live).unwrap_or(false);
            }
            for corpse in &schedule.corpses {
                if !live.contains(&corpse.corpse_item_instance_id) {
                    if !schedule.complete {
                        self.states.loop_ground.invalidate_items();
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
            return retired.then_some(left);
        }
        None
    }
}
