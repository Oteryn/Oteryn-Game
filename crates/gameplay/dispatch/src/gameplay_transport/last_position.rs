//! The native actor owner's side of the durable last position (CHAR-POSITION-1, decision
//! CHAR-POSITION-0, `reviews/OTERYN_GAME_CHAR_POSITION0_LOGOUT_POSITION_DECISION_2026-09-30.md`
//! §3.2 and §3.3), with the Character's saved health and mana (CHAR-VITALS-1, owner decision
//! 2026-10-13, `reviews/OTERYN_GAME_CHAR_VITALS0_DURABLE_VITALS_DECISION_2026-10-13.md`).
//!
//! - **Admission (§3.3).** When a new runtime actor is admitted, its durable position is read
//!   under the session fence before the first-entry Channel-owner step: a pending respawn, else
//!   the Character's last position. It replaces `entry_start` as that step's input: the actor
//!   is placed in the same owner step that initializes its position, before the lock is
//!   released, so party presence and the familiar's login placement, which run after it, read
//!   the placed cell. A pending respawn's cell, or a valid last position (same World, a tile
//!   the pinned movement cells hold, and not a house tile), places the actor there or by the
//!   NPC-0 §6.1 fallback (nearest free admissible cell within 3, else `entry_start`). The
//!   row's frame, map and content digests are diagnostics, so a World cutover keeps every
//!   position its new map still holds. Anything else (a house tile, a missing tile, another
//!   World, no row) leaves the actor at `entry_start`. A read that fails (a storage or fence
//!   error) or a placement that cannot complete leaves the admission not playable, as a pending
//!   respawn that cannot be placed does: the actor never becomes input-eligible at a location
//!   its durable row did not decide. Resume reads nothing.
//! - **Tracking.** Only a session whose placement was decided from a successful read (or a
//!   consumed respawn) is tracked, so a failed read never lets the new session overwrite the
//!   stored position with `entry_start`.
//! - **Periodic write (§3.2, `CHARPOS0-RL-01`).** Every [`LAST_POSITION_WRITE_INTERVAL`], a
//!   tracked actor whose cell (or vitals) changed since its last write is written under the
//!   session fence.
//!   The writer runs on its own loop and wakes at the earliest absolute deadline, each deadline
//!   measured from the capture the stored row holds, with [`WRITE_PASS_SLACK`] left for the
//!   pass itself; a capture later than the interval is reported. A pass works in batches of
//!   [`LAST_POSITION_WRITE_BATCH`] sessions, each one fence read and one fenced write
//!   transaction, so even [`MAX_TRACKED_SESSIONS`] sessions due together take at most
//!   [`MAX_WRITE_PASS`] of durability work (each pass bounded by [`DB_PASS_DEADLINE`]), and a
//!   due session's batch completes at most [`MAX_WRITE_LAG`] after its deadline, within the
//!   slack: every due session is captured and written, or its batch failed, within the
//!   interval.
//! - **Death.** A dead actor is never captured. The in-session placement of its respawn upserts
//!   the respawn cell in the transaction that places the actor and consumes the respawn
//!   (DEATH-RESTART-SAFETY-1); a respawn kept for the next admission is written by that
//!   admission's consumption. No capture of the dead actor may follow either.
//! - **Final write (§3.2 "At logout").** The terminal release captures the fenced actor's cell
//!   and the store upserts it inside the release transaction.
//! - **Shutdown.** Before readiness is withdrawn, every tracked actor is written, whatever its
//!   interval, so a planned restart loses no movement. A failed write is retried; the flush is
//!   done only when every tracked session was written or refused (the node bounds the wait).
//! - **Vitals (CHAR-VITALS-1).** Every capture also reads the living actor's health and mana
//!   under the same runtime lock (`None` when both are at their maxima; the vitals last written
//!   when they cannot be read), so the row's cell and vitals are written by one upsert under one
//!   key and fence. A periodic write is due when the cell or the vitals changed. A respawn
//!   placement writes no vitals: the respawned actor is at its maxima (DEATH-2 §4.5). A newly
//!   created actor placed from a stored row takes that row's vitals, capped at its maxima, in the
//!   owner step that creates its spell state ([`admitted_vitals`]); a respawn admission, a first
//!   login or a row without vitals starts at the maxima (SPELL-D2).
//!
//! Q16 extends this same tracker/cadence to actual named-House residents. A fresh
//! admission with scoped House metadata is restored before the generic Channel
//! first-entry steps above. Its immutable native entry acknowledgement and origin
//! routing cell remain separate from this current position projection.
//!
//! Each capture takes its `write_sequence` under the runtime lock from one process-wide
//! generator that is strictly increasing and never below the wall clock in microseconds, so a
//! write captured later always orders after one captured earlier in the same lease, including
//! the final write after an in-flight periodic one.

use crate::map::boot::BundleCollisionIndexExt;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::atomic::Ordering;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use super::{ComposedFreshAdmission, operator_event, respawn_cell, respawn_cell_admissible};
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::CharacterRevision;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_death::ConsumedRespawn;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_last_position::LastPositionRecord;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_last_position::StoredLastPosition;
use crate::durability::character_last_position::{
    FinalLastPosition, HouseLastPosition, LAST_POSITION_WRITE_BATCH, LastPositionCell,
    LastPositionWrite, LastVitals, PeriodicLastPosition, ScopedPeriodicLastPosition,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use {
    crate::foundation::{
        ChannelRuntimeV1, ExactActorRef, FirstEntryPosition, GameSessionId, MovementLocalPosition,
        WorldId,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::MAX_TRACKED_SESSIONS;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::LAST_POSITION_WRITE_INTERVAL;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::LastPositions;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::NEXT_DUE;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::WRITE_PASS_SLACK;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{Saved, Track};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::cell_of;

use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::Capture;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::RETAINED_CAPTURE_PAUSE;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::RetainedCaptureBoundary;
#[cfg(test)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::retained_capture_pause;
use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::{
    Captured, FLUSH_ATTEMPTS, FLUSH_RETRY_PAUSE, RetainedPosition, VocationCapture,
    WRITER_MAX_SLEEP, WRITER_MIN_PAUSE, position_of,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::{
    MAX_BATCH_WORK, MAX_WRITE_BATCHES, MAX_WRITE_LAG, MAX_WRITE_PASS,
};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::admission_position;

/// The node's shutdown write of every tracked last position: requested by the node before it
/// withdraws readiness (which fences every session write), and marked done by the gameplay seam
/// once each tracked session was written or refused.
#[derive(Debug, Default)]
pub struct LastPositionFlush {
    requested: oteryn_foundation::CancellationToken,
    done: oteryn_foundation::CancellationToken,
}

impl LastPositionFlush {
    /// Ask the seam for the shutdown write.
    pub fn request(&self) {
        self.requested.cancel();
    }

    /// Resolves once the node asked for the shutdown write.
    pub(super) async fn requested(&self) {
        self.requested.cancelled().await;
    }

    /// Resolves once the shutdown write is done.
    pub async fn done(&self) {
        self.done.cancelled().await;
    }
    /// The seam's side: wait for the request, write every tracked session, retrying failed
    /// writes, and mark it done only once none failed. The node stops waiting at its budget.
    pub(super) async fn serve(&self, authority: &ComposedFreshAdmission<'_, '_, '_>) {
        self.requested.cancelled().await;
        // OPS-SAVE-2: admissions and player commands stop, and those in flight finish, before
        // the first snapshot, so no write below is overtaken. Server-driven work is not input.
        authority.states.input_gate.quiesce().await;
        let mut monks_settled = std::collections::HashSet::new();
        let mut training_settled = std::collections::HashSet::new();
        let mut wheel_gifts_settled = std::collections::HashSet::new();
        for _ in 0..FLUSH_ATTEMPTS {
            // OPS-SAVE-1: the monk values of the live actors go with the positions.
            // Input is already quiesced through the shared node gate. Keep a
            // participant from moving between two owner snapshots in this pass;
            // all checkpoints below remain the existing exact-scope writers.
            let transition = authority.activity_runtimes.transitions.lock().await;
            let mut failed = authority.settle_debts().await
                + authority.drain_paid_quest_callbacks().await
                + authority.write_due_last_positions(true).await
                + authority.flush_wheel_gifts(&mut wheel_gifts_settled).await
                + authority.flush_monk_states(&mut monks_settled).await
                + authority.flush_spell_training(&mut training_settled).await;
            match authority.activity_runtimes.activity_owners() {
                Ok(owners) => {
                    for owner in owners {
                        let view = authority.runtime_view(&owner);
                        failed += view.settle_debts().await
                            + view.drain_paid_quest_callbacks().await
                            + view.write_due_last_positions(true).await
                            + view.flush_monk_states(&mut monks_settled).await
                            + view.flush_spell_training(&mut training_settled).await;
                    }
                }
                Err(()) => failed += 1,
            }
            drop(transition);
            if failed == 0 {
                self.done.cancel();
                return;
            }
            tokio::time::sleep(FLUSH_RETRY_PAUSE).await;
        }
        // Never done: the node's budget ends its wait, and the shutdown is reported incomplete.
        operator_event("last_position_flush_incomplete");
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// OPS-SAVE-2: the training checkpoint of every tracked live actor, the forced
    /// actor-end save run while the session is still Active (a terminal session is fenced out).
    /// Returns the number of unproven saves, which the caller retries; settled sessions are
    /// skipped. Familiar state is not flushed: its save is a logout save, valid only after the
    /// grace deadline.
    pub(super) async fn flush_spell_training(
        &self,
        settled: &mut std::collections::HashSet<GameSessionId>,
    ) -> usize {
        let mut failed = 0;
        for (session, actor) in self.states.last_positions.tracked_actors() {
            if settled.contains(&session) {
                continue;
            }
            // In-memory pre-filter: an actor with nothing to checkpoint costs no store read.
            if !self.has_training_to_flush(session, actor).await {
                settled.insert(session);
                continue;
            }
            if self.save_spell_training(actor, session, true).await
                == super::actor_spell::TrainingSave::Unknown
            {
                failed += 1;
            } else {
                settled.insert(session);
            }
        }
        failed
    }
}

mod listed;

include!("last_position/admission.rs");

include!("last_position/capture.rs");

include!("last_position/periodic.rs");

include!("last_position/tests.rs");
