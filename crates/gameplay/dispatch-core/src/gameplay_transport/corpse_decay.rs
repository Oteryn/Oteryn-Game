//! Core part of `gameplay_transport::corpse_decay`, moved unchanged from `oteryn-gameplay-dispatch`.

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
