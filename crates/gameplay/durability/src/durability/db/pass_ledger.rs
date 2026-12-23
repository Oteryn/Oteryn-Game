//! Records which durable passes one observed operation used, by call site.
//!
//! Work spawned through the durability root is followed: the root hands the ledger to the task
//! it starts. A bare `tokio::spawn` is not followed, and neither is a task supervisor's.
//! A nested [`observe_pass_ledger`] keeps its passes to itself; the outer one does not see them.
//!
//! Without an observer a pass costs one failed task-local lookup, and each future spawned through
//! the root is still wrapped in a task-local scope that holds `None`: no allocation, no lock.
//! A record holds a source location, times and counts, never SQL text, ids or account data.
use super::Site;
use super::holder_metrics::Hold;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const MAX_PASSES: usize = 512;
const MAX_REFUSED_SITES: usize = 64;

tokio::task_local! {
    static LEDGER: Option<Arc<Ledger>>;
}

/// One pass that gave the holder back.
#[derive(Clone, Copy, Debug)]
pub struct PassRecord {
    pub site: Site,
    pub held: Duration,
    pub statements: u64,
    pub sql: Duration,
    /// False when the caller was cancelled or never ran the pass.
    pub finished: bool,
}

/// Everything recorded while the observed operation ran.
#[derive(Debug, Default)]
pub struct PassLedger {
    /// In the order the passes ended.
    pub passes: Vec<PassRecord>,
    /// Refused holder checkouts per call site. A refused checkout is not a pass.
    pub refused: Vec<(Site, u64)>,
    /// Records that did not fit the fixed capacity.
    pub overflow: u64,
    /// Passes issued under the operation that had not ended when it returned.
    pub open: u64,
}

struct Ledger(Mutex<Option<PassLedger>>);

impl Ledger {
    fn new() -> Self {
        Self(Mutex::new(Some(PassLedger {
            passes: Vec::with_capacity(MAX_PASSES),
            refused: Vec::with_capacity(MAX_REFUSED_SITES),
            ..PassLedger::default()
        })))
    }

    /// Runs inside `Drop`, also during unwind, so a poisoned lock is still usable.
    fn lock(&self) -> MutexGuard<'_, Option<PassLedger>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs `future` and returns the durable passes it used.
pub async fn observe_pass_ledger<F: Future>(future: F) -> (F::Output, PassLedger) {
    let ledger = Arc::new(Ledger::new());
    let output = LEDGER.scope(Some(Arc::clone(&ledger)), future).await;
    // Taking the ledger closes it: a task that outlives the operation records nothing more.
    let recorded = ledger.lock().take().unwrap_or_default();
    (output, recorded)
}

fn current() -> Option<Arc<Ledger>> {
    LEDGER.try_with(Clone::clone).ok().flatten()
}

/// Keeps the caller's ledger for work the durability root spawns on its behalf.
pub(super) fn inherit<F: Future>(future: F) -> impl Future<Output = F::Output> {
    LEDGER.scope(current(), future)
}

/// The ledger entry of one issued pass.
pub(super) struct Entry(Arc<Ledger>);

/// Opens an entry when the issuing task is observed.
pub(super) fn issued() -> Option<Entry> {
    let ledger = current()?;
    if let Some(open) = ledger.lock().as_mut() {
        open.open = open.open.saturating_add(1);
    }
    Some(Entry(ledger))
}

impl Entry {
    /// Closes the entry. Never allocates or panics: the capacity was reserved up front.
    pub(super) fn released(
        &self,
        site: Site,
        held: Duration,
        measurement: Option<&Hold>,
        finished: bool,
    ) {
        let (statements, sql) = measurement.map_or((0, Duration::ZERO), Hold::sql_totals);
        let mut guard = self.0.lock();
        let Some(ledger) = guard.as_mut() else {
            return;
        };
        ledger.open = ledger.open.saturating_sub(1);
        if ledger.passes.len() >= MAX_PASSES {
            ledger.overflow = ledger.overflow.saturating_add(1);
            return;
        }
        ledger.passes.push(PassRecord {
            site,
            held,
            statements,
            sql,
            finished,
        });
    }
}

/// Counts a refused holder checkout of the observed operation.
pub(super) fn refused(site: Site) {
    let Some(shared) = current() else {
        return;
    };
    let mut guard = shared.lock();
    let Some(ledger) = guard.as_mut() else {
        return;
    };
    if let Some((_, count)) = ledger.refused.iter_mut().find(|(known, _)| *known == site) {
        *count = count.saturating_add(1);
    } else if ledger.refused.len() < MAX_REFUSED_SITES {
        ledger.refused.push((site, 1));
    } else {
        ledger.overflow = ledger.overflow.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::PassOwner;
    use super::*;
    use std::panic::{AssertUnwindSafe, Location, catch_unwind};
    use std::time::Instant;

    #[track_caller]
    fn pass() -> PassOwner {
        PassOwner::new(Location::caller(), Instant::now())
    }

    fn finish(mut pass: PassOwner) {
        pass.finished = true;
    }

    #[tokio::test]
    async fn finished_and_dropped_passes_are_told_apart_by_site() {
        let ((), ledger) = observe_pass_ledger(async {
            finish(pass());
            drop(pass());
        })
        .await;
        let finished: Vec<_> = ledger.passes.iter().map(|pass| pass.finished).collect();
        assert_eq!(finished, [true, false]);
        assert_ne!(ledger.passes[0].site.line(), ledger.passes[1].site.line());
        assert_eq!(ledger.passes[0].site.file(), file!());
        assert_eq!((ledger.open, ledger.overflow), (0, 0));
    }

    #[tokio::test]
    async fn refused_checkouts_are_counted_per_site_and_are_not_passes() {
        let (first, second) = (Location::caller(), pass_site());
        let ((), ledger) = observe_pass_ledger(async {
            refused(first);
            refused(second);
            refused(first);
        })
        .await;
        assert!(ledger.passes.is_empty());
        assert_eq!(ledger.refused, [(first, 2), (second, 1)]);
    }

    #[track_caller]
    fn pass_site() -> Site {
        Location::caller()
    }

    #[tokio::test]
    async fn records_beyond_the_reserved_capacity_are_counted() {
        let ((), ledger) = observe_pass_ledger(async {
            for _ in 0..MAX_PASSES + 3 {
                finish(pass());
            }
        })
        .await;
        assert_eq!(ledger.passes.len(), MAX_PASSES);
        assert_eq!(ledger.passes.capacity(), MAX_PASSES);
        assert_eq!((ledger.overflow, ledger.open), (3, 0));
    }

    #[tokio::test]
    async fn a_pass_dropped_by_an_unwind_is_recorded_even_with_a_poisoned_lock() {
        let ((), ledger) = observe_pass_ledger(async {
            let shared = current();
            let unwound = catch_unwind(AssertUnwindSafe(|| {
                let _pass = pass();
                let _poison = shared.as_ref().map(|ledger| ledger.lock());
                std::panic::resume_unwind(Box::new("unwind"));
            }));
            assert!(unwound.is_err());
            assert!(shared.is_some_and(|ledger| ledger.0.is_poisoned()));
        })
        .await;
        assert_eq!(ledger.passes.len(), 1);
        assert!(!ledger.passes[0].finished);
    }

    #[tokio::test]
    async fn nothing_is_measured_without_an_observer() {
        let pass = pass();
        assert!(pass.ledger.is_none());
        assert!(pass.measurement.is_none());
        finish(pass);
        refused(pass_site());
        let ((), ledger) = observe_pass_ledger(async {}).await;
        assert!(ledger.passes.is_empty() && ledger.refused.is_empty());
    }

    #[tokio::test]
    async fn a_nested_observer_keeps_its_passes() {
        let (inner, outer) = observe_pass_ledger(async {
            finish(pass());
            let ((), inner) = observe_pass_ledger(async { finish(pass()) }).await;
            inner
        })
        .await;
        assert_eq!((inner.passes.len(), outer.passes.len()), (1, 1));
        assert_ne!(inner.passes[0].site.line(), outer.passes[0].site.line());
    }

    #[tokio::test]
    async fn an_inheriting_task_is_followed_and_a_late_pass_is_reported_open() {
        let (late, ledger) = observe_pass_ledger(async {
            let followed = tokio::spawn(inherit(async { finish(pass()) }));
            assert!(followed.await.is_ok());
            let bare = tokio::spawn(async { finish(pass()) });
            assert!(bare.await.is_ok());
            pass()
        })
        .await;
        assert_eq!((ledger.passes.len(), ledger.open), (1, 1));
        finish(late);
    }
}
