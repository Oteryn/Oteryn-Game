//! The due-item pass of `gameplay_transport::source_item_cycle` in `oteryn-gameplay-dispatch`.

use crate::durability::spell_item_transaction::{ItemDeadlinePass, SpellItemError};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::{channel_journal, loop_move, owner_copy};

pub const SOURCE_ITEM_HOLDER_RETRY_US: u64 = 50_000;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn drain_source_item_deadlines(&self) {
        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        // Lock order (§1.2): the lane before any Channel guard.
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        let (scope, generation, now) = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let now = deadline_clock_us(self.clock_origin);
            if now < states.next_item_deadline_pass_us
                || runtime.owner_fence().is_err()
                || source.source_digest() != runtime.content_pin().server_artifact_digest()
            {
                return;
            }
            // Failed or uncertain commits also retry on the next bounded owner
            // pass. Immutable SQL deadlines reconcile them without another cause.
            states.next_item_deadline_pass_us = now.saturating_add(1_000_000);
            (
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation().get(),
                now,
            )
        };
        let mut change = DeadlineChange {
            ground: loop_move::GroundChange(Some(&self.states.loop_ground)),
            inventory: Some(&self.states.item_deadline_epoch),
            worn: Some(&self.states.owner_copies),
            carried: self.states.journal.get().map(AsRef::as_ref),
        };
        // An item that a player just used or moved ends after that action, not before it.
        let journal = self.states.journal.get();
        let unsaved = journal.map_or_else(Vec::new, |journal| journal.unsaved_items());
        let result = self
            .root
            .drain_spell_item_deadlines_with_next(
                &permit,
                self.character,
                self.holder,
                scope,
                generation,
                &unsaved,
            )
            .await;
        let put_off = matches!(&result, Ok(ItemDeadlinePass { put_off: true, .. }));
        if put_off && let Some(journal) = journal {
            journal.save_early();
        }
        if let Ok(ItemDeadlinePass {
            next_ms: Some(next_ms),
            ..
        }) = &result
        {
            let mut states = self.states.spell_states.lock().await;
            states.next_item_deadline_pass_us = states.next_item_deadline_pass_us.min(
                now.saturating_add(next_ms.saturating_mul(1000))
                    .max(deadline_clock_us(self.clock_origin).saturating_add(1_000)),
            );
        }
        let holder_unavailable = matches!(
            &result,
            Err(SpellItemError::Durability(error)) if error.is_holder_unavailable()
        );
        // Corpses and fields decay all the time. They are no reason to read what players carry.
        if matches!(result, Ok(ItemDeadlinePass { carried: false, .. })) {
            change.carried = None;
        }
        if matches!(result, Ok(ItemDeadlinePass { changed: 0, .. })) || holder_unavailable {
            change.ground.0 = None;
            change.inventory = None;
            change.worn = None;
            change.carried = None;
        }
        drop(change);
        if holder_unavailable || put_off {
            // A refused checkout did no work, and an item that was put off is due already. Retry on a short owner wake, with
            // fresh scope and lane checks, so a due corpse stage does not wait a
            // whole sweep for a holder that another pass held. Other outcomes,
            // including unknown commits, keep the ordinary sweep cadence.
            let retry_at =
                deadline_clock_us(self.clock_origin).saturating_add(SOURCE_ITEM_HOLDER_RETRY_US);
            let mut states = self.states.spell_states.lock().await;
            states.next_item_deadline_pass_us = states.next_item_deadline_pass_us.min(retry_at);
        }
    }
}

// Cancelled passes and lost acknowledgements may still commit. Invalidate the
// display projections before releasing the lane so readers re-observe custody.
struct DeadlineChange<'a> {
    ground: loop_move::GroundChange<'a>,
    inventory: Option<&'a std::sync::atomic::AtomicU64>,
    // The sweep does not name the Characters whose worn items it changed.
    worn: Option<&'a owner_copy::OwnerCopies>,
    carried: Option<&'a channel_journal::ChannelJournal>,
}

impl Drop for DeadlineChange<'_> {
    fn drop(&mut self) {
        if let Some(epoch) = self.inventory {
            epoch.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        if let Some(copies) = self.worn {
            copies.drop_part(owner_copy::Whose::Everyone, owner_copy::Part::Worn);
        }
        if let Some(journal) = self.carried {
            journal.forget_all_carried();
        }
    }
}

/// Use the sweep timer's monotonic clock even when gameplay time is paused.
pub fn deadline_clock_us(origin: std::time::Instant) -> u64 {
    let elapsed = tokio::time::Instant::now().saturating_duration_since(origin.into());
    u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX)
}
