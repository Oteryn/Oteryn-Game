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

pub mod admission;
pub mod capture;
pub mod listed;
pub mod periodic;

use crate::durability::DB_PASS_DEADLINE;
use crate::durability::character_last_position::{LAST_POSITION_WRITE_BATCH, LastPositionCell};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{
    Capture, MAX_TRACKED_SESSIONS, WRITE_PASS_SLACK,
};
use std::time::Duration;

/// The batches of a pass in which every tracked session of a Channel is due.
pub const MAX_WRITE_BATCHES: usize = MAX_TRACKED_SESSIONS.div_ceil(LAST_POSITION_WRITE_BATCH);

/// The most durability work of one batch: one root pass reading the sessions' fences and one
/// write transaction, each bounded by [`DB_PASS_DEADLINE`] (a pass whose holder is busy fails at
/// once rather than waits).
pub const MAX_BATCH_WORK: Duration = DB_PASS_DEADLINE.saturating_mul(2);

/// The most durability work of one write pass, every tracked session due in it.
pub const MAX_WRITE_PASS: Duration = MAX_BATCH_WORK.saturating_mul(MAX_WRITE_BATCHES as u32);

/// The latest a due session's batch completes after its deadline: the rest of the pass running
/// at that deadline, [`WRITER_MIN_PAUSE`], then the pass that takes the session, up to its own
/// batch. A deadline recurs only [`NEXT_DUE`] after a capture, so no session is in both passes:
/// together they hold at most [`MAX_TRACKED_SESSIONS`] sessions, in at most
/// `MAX_WRITE_BATCHES + 1` batches. It must fit in [`WRITE_PASS_SLACK`], so every due session
/// is captured and written (or its batch failed) within [`LAST_POSITION_WRITE_INTERVAL`].
pub const MAX_WRITE_LAG: Duration = MAX_BATCH_WORK
    .saturating_mul(MAX_WRITE_BATCHES as u32 + 1)
    .saturating_add(WRITER_MIN_PAUSE);

// `CHARPOS0-RL-01` under load, at compile time: a pass of every tracked session, and the lag of
// any due session behind its deadline, fit in the slack the deadline leaves.
const _: () = assert!(MAX_WRITE_PASS.as_millis() <= WRITE_PASS_SLACK.as_millis());

const _: () = assert!(MAX_WRITE_LAG.as_millis() <= WRITE_PASS_SLACK.as_millis());

// A track outlives its socket, so the tracked sessions may exceed the open connections.
const _: () = assert!(
    MAX_TRACKED_SESSIONS > oteryn_gameplay_dispatch_core::gameplay_transport::MAX_CONNECTIONS
);

// The spawns leave a slot free for every player the Channel may be configured for.
const _: () = assert!(
    MAX_TRACKED_SESSIONS <= oteryn_gameplay_entities::carrier::SPAWN_ACTIVATION_PLAYER_HEADROOM
);

/// The longest the writer sleeps, so a newly tracked session is seen without a wake-up.
pub const WRITER_MAX_SLEEP: Duration =
    oteryn_gameplay_dispatch_core::gameplay_transport::QUEST_RETRY_CADENCE;

/// The shortest pause between passes, so a failing store is not retried in a tight loop.
pub const WRITER_MIN_PAUSE: Duration = Duration::from_secs(1);

/// The shutdown flush's passes and the pause between them; the node's own flush budget
/// (3 s) normally ends the wait first.
pub const FLUSH_ATTEMPTS: usize = 8;

pub const FLUSH_RETRY_PAUSE: Duration = Duration::from_millis(250);

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RetainedCaptureBoundary {
    BeforeSlot,
    AfterCapture,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RETAINED_CAPTURE_PAUSE: (RetainedCaptureBoundary, std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>);
}

#[cfg(any(test, feature = "test-support"))]
pub async fn retained_capture_pause(at: RetainedCaptureBoundary) {
    if RETAINED_CAPTURE_PAUSE.try_with(|pause| pause.0 == at) == Ok(true) {
        RETAINED_CAPTURE_PAUSE.with(|pause| pause.1.notify_one());
        let proceed = RETAINED_CAPTURE_PAUSE.with(|pause| pause.2.clone());
        proceed.notified().await;
    }
}

#[derive(Clone, Copy)]
pub enum VocationCapture {
    Hold,
    Recheck(crate::durability::character_build::BuildOccurrence),
    Final,
}

#[derive(Clone, Copy)]
pub struct RetainedPosition {
    pub character: crate::domain::CharacterId,
    pub occurrence: crate::durability::character_build::BuildOccurrence,
}

/// One capture attempt under the runtime lock.
pub enum Captured {
    At(Box<Capture>),
    /// The actor is dead: the placement of its respawn writes the respawn cell.
    Dead,
    /// A retained vocation commit awaits live installation.
    Vocation(RetainedPosition),
    /// Another gameplay owner is still settling this actor: the fixed log token of that owner.
    Held(&'static str),
    /// The actor has no current position in the pinned context.
    Gone,
}

pub const fn position_of(cell: LastPositionCell) -> MovementLocalPosition {
    MovementLocalPosition {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    }
}
