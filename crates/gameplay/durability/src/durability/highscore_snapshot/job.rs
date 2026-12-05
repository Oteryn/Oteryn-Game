//! One World's HIGHSCORES0 job. The composition root owns its dedicated projection-role Root
//! and the actual planned-reset notifications. No client command can start or force this job.

use super::{CutLimits, DurabilityError, DurabilityRoot, SnapshotCatalogues, SnapshotError, SnapshotInfo, SnapshotRefresh};
use crate::foundation::WorldId;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

/// Retry promptly after holder contention or a transient failure while checking or publishing
/// a pending reset.
const CONTENDED_RETRY: Duration = Duration::from_secs(5);

pub struct HighscoreWorldJob {
    root: Arc<DurabilityRoot>,
    world: WorldId,
    catalogues: SnapshotCatalogues,
    #[cfg(any(test, feature = "test-support"))]
    completed_passes: std::sync::atomic::AtomicU64,
}

impl HighscoreWorldJob {
    pub fn new(root: Arc<DurabilityRoot>, world: WorldId, catalogues: SnapshotCatalogues) -> Self {
        Self {
            root,
            world,
            catalogues,
            #[cfg(any(test, feature = "test-support"))]
            completed_passes: std::sync::atomic::AtomicU64::new(0),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        dead_code,
        reason = "the PostgreSQL job cases in character_authority_postgres read it"
    )]
    pub fn completed_passes(&self) -> u64 {
        self.completed_passes
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// First check is immediate. Every successful check schedules from durable database time,
    /// including a recent snapshot skipped after restart. A scheduled pass retries
    /// failures promptly while a reset may still need publication.
    /// An ordinary periodic publication failure backs off one interval. A failed forced reset
    /// preserves the pending periodic deadline, and a contended forced reset retries as a reset.
    /// A message on `planned_resets` forces one complete cut. Closing the channel stops the job.
    pub async fn run(&self, planned_resets: mpsc::Receiver<()>) {
        Self::holder_scope(self.run_scheduled(planned_resets)).await;
    }

    /// Gives the job its own holder owner. Polled inline beside other node families, it would
    /// otherwise share their task or thread owner, and a sibling's spell-lane `NoHolderWait`
    /// would forbid this job's holder waits. The owner stays in the FIFO, so a live ticket
    /// (the World-reset watcher's) keeps the idle holder ahead of the job.
    pub(crate) fn holder_scope<F: Future>(future: F) -> impl Future<Output = F::Output> {
        // Boxed before the scope: a task-local future stores its argument in its own layout.
        DurabilityRoot::with_holder_owner(Box::pin(future))
    }

    async fn run_scheduled(&self, mut planned_resets: mpsc::Receiver<()>) {
        let interval = Duration::from_secs(30 * 60);
        let mut due = Instant::now();
        let mut retry_reset = false;
        loop {
            let reset = match timeout_at(due, planned_resets.recv()).await {
                Ok(Some(())) => true,
                Ok(None) => break,
                Err(_) => retry_reset,
            };
            retry_reset = false;
            // Anchor before the database pass. Subtracting its elapsed time is conservative:
            // connection/lock delay can cause an early recheck, never postpone durable expiry.
            let started = Instant::now();
            // A scheduled check can owe a reset until the locked heads establish its epoch.
            let mut retry_schedule = !reset;
            let result = self
                .root
                .publish_highscore_cut(
                    self.world,
                    self.catalogues.clone(),
                    !reset,
                    CutLimits::REGISTERED,
                    &mut retry_schedule,
                )
                .await;
            let retry_soon = retry_soon_after_pass(&result, retry_schedule);
            match result {
                Ok(refresh) => {
                    for snapshot in &refresh.snapshots {
                        published(self.world, snapshot);
                    }
                    due = started + refresh.next_check_after;
                }
                Err(error) => {
                    retry_reset = reset && contended(&error);
                    due = next_due_after_failure(retry_soon, reset, Instant::now(), due, interval);
                    let reason = match &error {
                        SnapshotError::Unavailable(source) => format!("unavailable {source:?}"),
                        other => format!("{other:?}"),
                    };
                    eprintln!(
                        "event=highscore_snapshot state=failed world={:?} reset={reset} reason=\"{reason}\"",
                        self.world
                    );
                }
            }
            #[cfg(any(test, feature = "test-support"))]
            self.completed_passes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// Retry until the pass confirms publication or observes an already published epoch.
fn retry_soon_after_pass(
    outcome: &Result<SnapshotRefresh, SnapshotError>,
    reset_may_be_pending: bool,
) -> bool {
    match outcome {
        Ok(_) => false,
        Err(error) if contended(error) => true,
        _ => reset_may_be_pending,
    }
}

/// Whether a failed pass only found the shared Root's single holder busy.
fn contended(error: &SnapshotError) -> bool {
    matches!(
        error,
        SnapshotError::Unavailable(DurabilityError::RootNotReady | DurabilityError::HolderBusy(_))
    )
}

/// The next pass after one failed at `now`. Any failure of a periodic pass, or of a reset whose
/// periodic deadline has already passed, backs off one `interval`; a failed reset keeps the
/// pending periodic `due`. A prompt retry runs again after at most [`CONTENDED_RETRY`].
fn next_due_after_failure(
    retry_soon: bool,
    reset: bool,
    now: Instant,
    due: Instant,
    interval: Duration,
) -> Instant {
    let pending = if reset && due > now {
        due
    } else {
        now + interval
    };
    if retry_soon {
        pending.min(now + CONTENDED_RETRY)
    } else {
        pending
    }
}

/// One operator event per published (World, category) snapshot.
fn published(world: WorldId, snapshot: &SnapshotInfo) {
    eprintln!(
        "event=highscore_snapshot state=published world={world:?} category={} snapshot_id={} computed_at_ms={} source_cut={}",
        snapshot.category, snapshot.snapshot_id, snapshot.computed_at_ms, snapshot.source_cut
    );
}

#[cfg(test)]
mod tests;
