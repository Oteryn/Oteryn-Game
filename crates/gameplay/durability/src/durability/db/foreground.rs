//! Bounded foreground preference for the single ready durability holder.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    foreground: usize,
    until: Option<Instant>,
    /// The last sign that a foreground owner is about to use the holder: it asked, or a pass
    /// ended whose owner may bring the next one.
    active: Option<Instant>,
    background_turn_until: Option<Instant>,
    active_background: Option<Weak<OnceLock<Instant>>>,
    /// When each scheduled job that waits for a turn was first refused since its last pass.
    refused: HashMap<super::Site, Instant>,
}

pub(super) const BACKGROUND_HANDOFF: Duration = Duration::from_millis(100);

/// How long an idle holder is kept for foreground owners that only have demand. Such an owner
/// may hold its demand over long waits that need no holder; without this limit the scheduled
/// work of a World with players shared one pass per window while the holder stood idle.
const FOREGROUND_QUIET: Duration = Duration::from_millis(100);

/// How long one scheduled job may be refused before its next attempt waits for a turn. All
/// scheduled jobs share one turn per foreground window, so without this limit a job that asks
/// less often than the others never got one while the World was busy.
const BACKGROUND_PATIENCE: Duration = Duration::from_secs(10);

/// How long such an attempt waits for the holder's return; foreground owners wait behind it.
pub(super) const OVERDUE_WAIT: Duration = Duration::from_secs(1);

impl State {
    fn prefers_foreground(&self, now: Instant) -> bool {
        self.foreground > 0
            && self.until.is_some_and(|until| now < until)
            && self
                .active
                .is_none_or(|active| now <= active + FOREGROUND_QUIET)
    }

    fn touch(&mut self, now: Instant) {
        self.active = Some(self.active.map_or(now, |active| active.max(now)));
    }

    fn background_has_turn(&self, now: Instant) -> bool {
        self.background_turn_until.is_some_and(|until| now < until)
            || self
                .active_background
                .as_ref()
                .and_then(Weak::upgrade)
                .and_then(|grant| grant.get().copied())
                .is_some_and(|until| now < until)
    }
}

/// One fixed-size arbitration state shared by all clones of a root.
#[derive(Default)]
pub(super) struct HolderPriority {
    state: Mutex<State>,
    pub(in crate::durability) house_cursor: std::sync::atomic::AtomicUsize,
}

tokio::task_local! {
    static BACKGROUND_PROGRESS: Vec<(Arc<HolderPriority>, Arc<AtomicBool>)>;
    static BACKGROUND_OPERATION: Option<(Arc<HolderPriority>, Weak<OnceLock<Instant>>)>;
}

pub(super) async fn operation<F: Future>(priority: &Arc<HolderPriority>, future: F) -> F::Output {
    // Nested helpers in one bounded owner turn share its grant; a different
    // root must still arbitrate independently.
    if BACKGROUND_OPERATION
        .try_with(|operation| {
            operation.as_ref().is_some_and(|(current, grant)| {
                Arc::ptr_eq(current, priority) && grant.strong_count() > 0
            })
        })
        .unwrap_or(false)
    {
        return future.await;
    }
    let grant = Arc::new(OnceLock::new());
    BACKGROUND_OPERATION
        .scope(Some((Arc::clone(priority), Arc::downgrade(&grant))), future)
        .await
}

/// Gives one step that must finish a turn of its own instead of what is left of its caller's
/// turn. While a foreground owner is preferred a new turn has to wait for the next window, so
/// the step then keeps a caller's turn that still runs.
pub(super) async fn own_operation<F: Future>(
    priority: &Arc<HolderPriority>,
    future: F,
) -> F::Output {
    let now = Instant::now();
    let preferred = priority
        .state
        .lock()
        .is_ok_and(|state| state.prefers_foreground(now));
    if preferred && priority.background_can_attempt(now) {
        return future.await;
    }
    BACKGROUND_OPERATION
        .scope(None, operation(priority, future))
        .await
}

/// Observe a scheduler branch without extending any of its unit grants.
pub(super) async fn sweep_progress<F: Future>(
    priority: &Arc<HolderPriority>,
    future: F,
) -> (F::Output, bool) {
    let progress = Arc::new(AtomicBool::new(false));
    let mut observers = BACKGROUND_PROGRESS
        .try_with(Clone::clone)
        .unwrap_or_default();
    observers.push((Arc::clone(priority), Arc::clone(&progress)));
    // A shared sweep may be reached from an admitted actor's granted cadence.
    // Its population must arbitrate afresh; restore the caller's grant on exit.
    let output = BACKGROUND_PROGRESS
        .scope(observers, BACKGROUND_OPERATION.scope(None, future))
        .await;
    (output, progress.load(Ordering::Relaxed))
}

/// Observe acquisition, rather than a helper's result: even an empty successful
/// discovery consumed its turn and must advance the scheduler's cursor. A step in a turn of
/// its own ([`own_operation`]) counts too, because its unit reached the holder.
pub(super) async fn operation_progress<F: Future>(
    priority: &Arc<HolderPriority>,
    future: F,
) -> (F::Output, bool) {
    let progress = Arc::new(AtomicBool::new(false));
    let mut observers = BACKGROUND_PROGRESS
        .try_with(Clone::clone)
        .unwrap_or_default();
    observers.push((Arc::clone(priority), Arc::clone(&progress)));
    let future = BACKGROUND_PROGRESS.scope(observers, future);
    if let Some(granted) = BACKGROUND_OPERATION
        .try_with(|operation| {
            operation.as_ref().and_then(|(current, granted)| {
                (Arc::ptr_eq(current, priority) && granted.strong_count() > 0)
                    .then(|| granted.clone())
            })
        })
        .ok()
        .flatten()
    {
        let output = future.await;
        let acquired = granted.upgrade().is_some_and(|grant| grant.get().is_some());
        return (output, acquired || progress.load(Ordering::Relaxed));
    }
    let granted = Arc::new(OnceLock::new());
    let output = BACKGROUND_OPERATION
        .scope(
            Some((Arc::clone(priority), Arc::downgrade(&granted))),
            future,
        )
        .await;
    (
        output,
        granted.get().is_some() || progress.load(Ordering::Relaxed),
    )
}

pub(super) fn inherit_operation<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let operation = BACKGROUND_OPERATION.try_with(Clone::clone).ok().flatten();
    let progress = BACKGROUND_PROGRESS
        .try_with(Clone::clone)
        .unwrap_or_default();
    BACKGROUND_PROGRESS.scope(progress, BACKGROUND_OPERATION.scope(operation, future))
}

/// Keeps a foreground owner's demand visible across waits and separate passes.
/// Dropping the owner future also drops its demand; no holder is reserved.
#[must_use = "foreground preference ends when the guard is dropped"]
pub(super) struct ForegroundDemand {
    priority: Option<Arc<HolderPriority>>,
}

impl Drop for ForegroundDemand {
    fn drop(&mut self) {
        if let Some(priority) = &self.priority
            && let Ok(mut state) = priority.state.lock()
        {
            state.foreground -= 1;
        }
    }
}

impl HolderPriority {
    pub(super) fn foreground(
        self: &Arc<Self>,
        now: Instant,
        window: Duration,
    ) -> Option<ForegroundDemand> {
        // Shared observation helpers may request foreground preference, but a
        // scheduled caller must neither promote itself nor block its own passes.
        if super::holder_queue::is_background() {
            return Some(ForegroundDemand { priority: None });
        }
        let mut state = self.state.lock().ok()?;
        state.foreground = state.foreground.checked_add(1)?;
        // Arrivals never extend a window, even if the previous demand just ended.
        // Only a successful background checkout can renew or clear it.
        state.until.get_or_insert(now + window);
        state.touch(now);
        Some(ForegroundDemand {
            priority: Some(Arc::clone(self)),
        })
    }

    pub(super) fn background_can_attempt(&self, now: Instant) -> bool {
        self.current_grant()
            .and_then(|grant| grant.get().copied())
            .is_some_and(|until| now < until)
            || self
                .state
                .lock()
                .is_ok_and(|state| !state.prefers_foreground(now))
    }

    pub(super) fn foreground_can_attempt(&self, now: Instant) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| !state.background_has_turn(now))
    }

    pub(super) fn foreground_checkout<T>(
        &self,
        now: Instant,
        acquire: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let mut state = self.state.lock().ok()?;
        state.touch(now);
        if state.background_has_turn(now) {
            return None;
        }
        acquire()
    }

    /// The holder came back: whoever waits for it, or has its next pass ready, goes first.
    pub(super) fn returned(&self, now: Instant) {
        if let Ok(mut state) = self.state.lock() {
            state.touch(now);
        }
    }

    // A scheduled owner that actually encounters a busy holder can wait for one
    // return. Foreground cannot repeatedly win that return after its window.
    pub(super) fn reserve_background_turn(&self, now: Instant, until: Instant) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.prefers_foreground(now) {
            return false;
        }
        if state.foreground > 0 && state.background_turn_until.is_none_or(|prior| now >= prior) {
            state.background_turn_until = Some(until);
        }
        true
    }

    /// Records a refusal of the scheduled job at `site`; whether it has waited too long.
    pub(super) fn refused_too_long(&self, site: super::Site, now: Instant) -> bool {
        self.state.lock().is_ok_and(|mut state| {
            let since = *state.refused.entry(site).or_insert(now);
            now.saturating_duration_since(since) >= BACKGROUND_PATIENCE
        })
    }

    pub(super) fn had_turn(&self, site: super::Site) {
        if let Ok(mut state) = self.state.lock() {
            state.refused.remove(&site);
        }
    }

    /// Ends the foreground window and keeps the next return of the holder for scheduled work.
    /// The background checkout that takes it starts a new foreground window.
    pub(super) fn claim_background_turn(&self, now: Instant, until: Instant) {
        if let Ok(mut state) = self.state.lock() {
            state.until = Some(now);
            state.background_turn_until = Some(until);
        }
    }

    fn current_grant(&self) -> Option<Arc<OnceLock<Instant>>> {
        BACKGROUND_OPERATION
            .try_with(|operation| {
                let (priority, grant) = operation.as_ref()?;
                std::ptr::eq(self, Arc::as_ptr(priority))
                    .then(|| grant.upgrade())
                    .flatten()
            })
            .ok()
            .flatten()
    }

    /// Check priority and take an already-idle holder in one short critical section.
    /// An operation whose grant ended has no priority left, but it may still take a holder that
    /// no foreground owner is preferred for, like any new operation. Refused then, an operation
    /// of several passes would never finish on a store where the first pass takes the grant.
    /// A continuous foreground stream still permits one background operation per window.
    pub(super) fn background<T>(
        &self,
        now: Instant,
        window: Duration,
        acquire: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let mut state = self.state.lock().ok()?;
        let grant = self.current_grant();
        let granted = match grant.as_ref().and_then(|grant| grant.get()) {
            Some(until) if now < *until => true,
            _ if state.prefers_foreground(now) => return None,
            _ => false,
        };
        let holder = acquire()?;
        state.background_turn_until = None;
        if !granted {
            let _ = BACKGROUND_PROGRESS.try_with(|observers| {
                for (priority, observer) in observers {
                    if std::ptr::eq(self, Arc::as_ptr(priority)) {
                        observer.store(true, Ordering::Relaxed);
                    }
                }
            });
            state.until = (state.foreground > 0).then_some(now + window);
            state.touch(now);
            if let Some(grant) = grant {
                // Set once: a later pass outside the grant brings no new one.
                // Both sides observe the same cutoff. An expired operation
                // cannot reacquire with priority over the queued foreground head.
                let _ = grant.set(now + BACKGROUND_HANDOFF);
                state.active_background = Some(Arc::downgrade(&grant));
            }
        }
        Some(holder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(5);

    #[test]
    fn a_job_refused_for_too_long_gets_the_next_turn() {
        let priority = Arc::new(HolderPriority::default());
        let site = std::panic::Location::caller();
        let start = Instant::now();
        let demand = priority.foreground(start, WINDOW);
        assert!(demand.is_some());
        assert!(!priority.refused_too_long(site, start));
        assert!(!priority.refused_too_long(site, start + BACKGROUND_PATIENCE / 2));
        let now = start + BACKGROUND_PATIENCE;
        // Another scheduled job took the turn of this window.
        assert_eq!(priority.background(now, WINDOW, || Some(())), Some(()));
        assert_eq!(priority.background(now, WINDOW, || Some(())), None);
        assert!(priority.refused_too_long(site, now));
        priority.claim_background_turn(now, now + WINDOW);
        assert!(!priority.foreground_can_attempt(now));
        assert_eq!(priority.background(now, WINDOW, || Some(())), Some(()));
        priority.had_turn(site);
        assert!(priority.foreground_can_attempt(now));
        assert_eq!(priority.background(now, WINDOW, || Some(())), None);
        assert!(!priority.refused_too_long(site, now));
    }

    #[test]
    fn expired_background_operation_cannot_reuse_its_grant()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let start = Instant::now();
            operation(&priority, async {
                assert_eq!(priority.background(start, WINDOW, || Some(())), Some(()));
                let _demand = priority.foreground(start, WINDOW);
                let expired = start + BACKGROUND_HANDOFF;
                assert!(priority.foreground_can_attempt(expired));
                assert!(!priority.background_can_attempt(expired));
                assert_eq!(priority.background(expired, WINDOW, || Some(())), None);
            })
            .await;
        });
        Ok(())
    }

    /// On a slow store the first pass alone takes the whole grant.
    #[test]
    fn an_expired_operation_still_takes_a_holder_nobody_else_wants()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let start = Instant::now();
            let expired = start + BACKGROUND_HANDOFF;
            operation(&priority, async {
                assert_eq!(priority.background(start, WINDOW, || Some(())), Some(()));
                assert!(priority.background_can_attempt(expired));
                assert!(priority.reserve_background_turn(expired, expired + BACKGROUND_HANDOFF));
                assert_eq!(priority.background(expired, WINDOW, || Some(())), Some(()));
                // It takes no priority with it: a foreground owner that asks now goes first.
                let demand = priority.foreground(expired, WINDOW);
                assert!(demand.is_some());
                assert!(priority.foreground_can_attempt(expired));
                assert!(!priority.background_can_attempt(expired));
                assert!(!priority.reserve_background_turn(expired, expired + BACKGROUND_HANDOFF));
                assert_eq!(priority.background(expired, WINDOW, || Some(())), None);
                // One pass for each window, as for a new operation.
                let later = expired + WINDOW;
                assert_eq!(priority.background(later, WINDOW, || Some(())), Some(()));
                assert_eq!(priority.background(later, WINDOW, || Some(())), None);
            })
            .await;
        });
        Ok(())
    }

    #[test]
    fn an_idle_holder_is_kept_for_a_foreground_owner_only_while_it_is_active() {
        let priority = Arc::new(HolderPriority::default());
        let start = Instant::now();
        let demand = priority.foreground(start, WINDOW);
        assert!(demand.is_some());
        let quiet = Duration::from_millis(1);
        assert_eq!(
            priority.background(start + FOREGROUND_QUIET, WINDOW, || Some(())),
            None
        );
        // The foreground owner asks, and its pass ends later: each keeps the holder for it.
        let asked = start + FOREGROUND_QUIET;
        assert_eq!(priority.foreground_checkout(asked, || Some(())), Some(()));
        assert_eq!(
            priority.background(asked + FOREGROUND_QUIET, WINDOW, || Some(())),
            None
        );
        let ended = asked + FOREGROUND_QUIET;
        priority.returned(ended);
        assert_eq!(
            priority.background(ended + FOREGROUND_QUIET, WINDOW, || Some(())),
            None
        );
        // It waits for something else now, and the holder stands idle.
        let idle = ended + FOREGROUND_QUIET + quiet;
        assert!(priority.background_can_attempt(idle));
        assert_eq!(priority.background(idle, WINDOW, || Some(())), Some(()));
        // The end of that pass is the next chance of the foreground owner.
        priority.returned(idle);
        assert_eq!(priority.background(idle + quiet, WINDOW, || Some(())), None);
        drop(demand);
        assert_eq!(
            priority.background(idle + quiet, WINDOW, || Some(())),
            Some(())
        );
    }

    #[test]
    fn own_operation_starts_a_new_turn_but_waits_behind_foreground()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            // Ahead of the real clock, so the turns below cannot end during the test.
            let start = Instant::now() + Duration::from_secs(60);
            let spent = start + BACKGROUND_HANDOFF;
            operation(&priority, async {
                assert_eq!(priority.background(start, WINDOW, || Some(())), Some(()));
                own_operation(&priority, async {
                    assert_eq!(priority.background(spent, WINDOW, || Some(())), Some(()));
                    // The turn of the step, not the spent one of its caller.
                    assert!(!priority.foreground_can_attempt(spent));
                })
                .await;
                assert!(priority.foreground_can_attempt(spent));
                let demand = priority.foreground(start, WINDOW);
                assert!(demand.is_some());
                own_operation(&priority, async {
                    assert_eq!(priority.background(start, WINDOW, || Some(())), Some(()));
                    assert_eq!(priority.background(spent, WINDOW, || Some(())), None);
                })
                .await;
            })
            .await;
            // Without a turn of its caller, the step waits for the foreground window.
            let demand = priority.foreground(start, WINDOW);
            assert!(demand.is_some());
            own_operation(&priority, async {
                assert_eq!(priority.background(start, WINDOW, || Some(())), None);
            })
            .await;
        });
        Ok(())
    }

    #[test]
    fn nbhold_background_observation_does_not_create_foreground_demand()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let now = Instant::now();
            super::super::DurabilityRoot::with_background_holder(async {
                let demand = priority.foreground(now, WINDOW);
                assert!(demand.is_some());
                assert_eq!(priority.background(now, WINDOW, || Some(())), Some(()));
                let owner = super::super::holder_queue::current_owner();
                super::super::DurabilityRoot::with_background_holder(async {
                    assert_ne!(super::super::holder_queue::current_owner(), owner);
                })
                .await;
                assert_eq!(super::super::holder_queue::current_owner(), owner);
            })
            .await;
            let demand = priority.foreground(now, WINDOW);
            assert!(demand.is_some());
            assert_eq!(priority.background(now, WINDOW, || Some(())), None);
        });
        Ok(())
    }

    #[test]
    fn nbhold_background_scope_inherits_root_tasks_and_cancels_without_a_ticket()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            use super::super::{DurabilityRoot, holder_queue};
            let root =
                DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/oteryn")?;
            let owner = holder_queue::current_owner();
            let ready = std::cell::Cell::new(false);
            let mut background = Box::pin(DurabilityRoot::with_background_holder(async {
                let background_owner = holder_queue::current_owner();
                assert_ne!(background_owner, owner);
                assert!(root.holder_waiter().is_none());
                let spawned = root.clone();
                let inherited = root
                    .spawn_task(async move {
                        assert!(spawned.holder_waiter().is_none());
                        holder_queue::current_owner()
                    })
                    .await?;
                assert_eq!(inherited, background_owner);
                ready.set(true);
                std::future::pending::<()>().await;
                Ok::<(), Box<dyn std::error::Error>>(())
            }));
            // Poll until the spawned task has completed and the scope is parked.
            tokio::time::timeout(
                Duration::from_secs(1),
                std::future::poll_fn(|cx| {
                    if let std::task::Poll::Ready(result) = background.as_mut().poll(cx) {
                        return std::task::Poll::Ready(
                            result.and(Err("background scope ended instead of parking".into())),
                        );
                    }
                    if ready.get() {
                        std::task::Poll::Ready(Ok(()))
                    } else {
                        std::task::Poll::Pending
                    }
                }),
            )
            .await??;
            drop(background);
            assert_eq!(holder_queue::current_owner(), owner);
            let ticket = root.holder_waiter();
            assert!(
                ticket.is_some(),
                "cancellation restores ordinary FIFO ownership"
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        })
    }

    #[test]
    fn background_operation_keeps_one_grant_across_passes() -> Result<(), Box<dyn std::error::Error>>
    {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let other = Arc::new(HolderPriority::default());
            let now = Instant::now();
            let demand = priority.foreground(now, WINDOW);
            assert!(demand.is_some());
            operation(&priority, async {
                assert_eq!(priority.background(now, WINDOW, || Some(())), None);
                assert_eq!(
                    priority.background::<()>(now + WINDOW, WINDOW, || None),
                    None
                );
                assert_eq!(
                    priority.background(now + WINDOW, WINDOW, || Some(())),
                    Some(())
                );
                let other_demand = other.foreground(now + WINDOW, WINDOW);
                assert!(other_demand.is_some());
                assert_eq!(other.background(now + WINDOW, WINDOW, || Some(())), None);
                operation(&priority, async {
                    assert_eq!(
                        priority.background(now + WINDOW, WINDOW, || Some(())),
                        Some(())
                    );
                })
                .await;
                operation(&other, async {
                    assert_eq!(other.background(now + WINDOW, WINDOW, || Some(())), None);
                })
                .await;
                assert_eq!(
                    priority.background(now + WINDOW, WINDOW, || Some(())),
                    Some(())
                );
                let inherited = Arc::clone(&priority);
                tokio::spawn(inherit_operation(async move {
                    assert_eq!(
                        inherited.background(now + WINDOW, WINDOW, || Some(())),
                        Some(())
                    );
                }))
                .await?;
                Ok::<(), Box<dyn std::error::Error>>(())
            })
            .await?;
            operation(&priority, async {
                assert_eq!(priority.background(now + WINDOW, WINDOW, || Some(())), None);
            })
            .await;
            Ok::<(), Box<dyn std::error::Error>>(())
        })
    }

    #[test]
    fn background_sweep_releases_grant_between_units() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let now = Instant::now();
            let demand = priority.foreground(now, WINDOW);
            assert!(demand.is_some());
            let holder = std::cell::Cell::new(Some(()));
            for unit in 0..16 {
                operation(&priority, async {
                    let acquired = priority.background(now + WINDOW, WINDOW, || holder.take());
                    assert_eq!(acquired.is_some(), unit == 0);
                    if acquired.is_some() {
                        holder.set(acquired);
                        // Another pass in this same unit still has the grant.
                        let second = priority.background(now + WINDOW, WINDOW, || holder.take());
                        assert_eq!(second, Some(()));
                        holder.set(second);
                    }
                })
                .await;
                // A queued foreground owner can take the returned holder between units.
                let foreground_holder = holder.take();
                assert_eq!(foreground_holder, Some(()));
                holder.set(foreground_holder);
            }
            drop(demand);
        });
        Ok(())
    }

    #[test]
    fn background_sweep_observation_never_grants_the_sweep()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let other = Arc::new(HolderPriority::default());
            let now = Instant::now();
            let _demand = priority.foreground(now, WINDOW);
            let (result, observed) = sweep_progress(&priority, async {
                let (result, unrelated) = sweep_progress(&other, async {
                    let inherited = Arc::clone(&priority);
                    tokio::spawn(inherit_operation(async move {
                        operation(&inherited, async {
                            assert_eq!(
                                inherited.background(now + WINDOW, WINDOW, || Some(())),
                                Some(())
                            );
                            assert_eq!(
                                inherited.background(now + WINDOW, WINDOW, || Some(())),
                                Some(())
                            );
                        })
                        .await;
                    }))
                    .await?;
                    operation(&priority, async {
                        assert_eq!(priority.background(now + WINDOW, WINDOW, || Some(())), None);
                    })
                    .await;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .await;
                result?;
                assert!(!unrelated, "progress belongs to the observed root");
                Ok::<(), Box<dyn std::error::Error>>(())
            })
            .await;
            result?;
            assert!(observed);
            Ok::<(), Box<dyn std::error::Error>>(())
        })
    }

    #[test]
    fn background_progress_advances_only_on_acquisition() -> Result<(), Box<dyn std::error::Error>>
    {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let priority = Arc::new(HolderPriority::default());
            let now = Instant::now();
            let _demand = priority.foreground(now, WINDOW);
            let (_, acquired) = operation_progress(&priority, async {
                assert_eq!(priority.background(now, WINDOW, || Some(())), None);
            })
            .await;
            assert!(!acquired);
            let (_, acquired) = operation_progress(&priority, async {
                assert_eq!(
                    priority.background(now + WINDOW, WINDOW, || Some(())),
                    Some(())
                );
                let (_, nested) = operation_progress(&priority, async {
                    assert_eq!(
                        priority.background(now + WINDOW, WINDOW, || Some(())),
                        Some(())
                    );
                })
                .await;
                assert!(nested);
            })
            .await;
            assert!(acquired);
            let (_, acquired) = operation_progress(&priority, async {
                assert_eq!(priority.background(now + WINDOW, WINDOW, || Some(())), None);
            })
            .await;
            assert!(!acquired);
            // A unit whose step takes a turn of its own has reached the holder as well.
            let now = Instant::now() + Duration::from_secs(60);
            let (_, acquired) = operation_progress(&priority, async {
                own_operation(&priority, async {
                    assert_eq!(priority.background(now, WINDOW, || Some(())), Some(()));
                })
                .await;
            })
            .await;
            assert!(acquired);
        });
        Ok(())
    }

    #[test]
    fn returned_holder_cannot_be_retaken_by_background_before_foreground() {
        let priority = Arc::new(HolderPriority::default());
        let now = Instant::now();
        assert_eq!(priority.background(now, WINDOW, || Some(1)), Some(1));
        let demand = priority.foreground(now, WINDOW);
        assert!(demand.is_some());
        // The prior pass just returned. Reacquisition is attempted immediately,
        // without any sleep or scheduler opportunity for the foreground owner.
        for _ in 0..16 {
            let mut checked_out = false;
            assert_eq!(
                priority.background(now, WINDOW, || {
                    checked_out = true;
                    Some(2)
                }),
                None
            );
            assert!(!checked_out);
        }
        drop(demand);
        assert_eq!(priority.background(now, WINDOW, || Some(3)), Some(3));
    }

    #[test]
    fn cancellation_and_nested_demands_release_only_their_own_preference() {
        let priority = Arc::new(HolderPriority::default());
        let now = Instant::now();
        let outer = priority.foreground(now, WINDOW);
        let inner = priority.foreground(now, WINDOW);
        assert!(outer.is_some() && inner.is_some());
        drop(inner);
        assert_eq!(priority.background(now, WINDOW, || Some(())), None);
        drop(outer);
        assert_eq!(priority.background(now, WINDOW, || Some(())), Some(()));
    }

    #[test]
    fn new_demands_do_not_renew_the_window() {
        let priority = Arc::new(HolderPriority::default());
        let now = Instant::now();
        let first = priority.foreground(now, WINDOW);
        assert!(first.is_some());
        drop(first);
        let later = priority.foreground(now + WINDOW / 2, WINDOW);
        assert!(later.is_some());
        assert_eq!(
            priority.background(now + WINDOW, WINDOW, || Some(())),
            Some(())
        );
    }

    #[test]
    fn expired_window_allows_background_before_renewing_preference() {
        let priority = Arc::new(HolderPriority::default());
        let now = Instant::now();
        let demand = priority.foreground(now, WINDOW);
        assert!(demand.is_some());
        assert_eq!(
            priority.background(now + WINDOW, WINDOW, || Some(1)),
            Some(1)
        );
        assert_eq!(priority.background(now + WINDOW, WINDOW, || Some(2)), None);
        assert_eq!(
            priority.background(now + WINDOW * 2, WINDOW, || Some(3)),
            Some(3)
        );
    }

    #[test]
    fn unavailable_background_holder_does_not_renew_the_window() {
        let priority = Arc::new(HolderPriority::default());
        let now = Instant::now();
        let demand = priority.foreground(now, WINDOW);
        assert!(demand.is_some());
        assert_eq!(
            priority.background::<()>(now + WINDOW, WINDOW, || None),
            None
        );
        assert_eq!(
            priority.background(now + WINDOW, WINDOW, || Some(())),
            Some(())
        );
    }

    #[test]
    fn clones_share_demand_but_distinct_roots_do_not() {
        let priority = Arc::new(HolderPriority::default());
        let clone = Arc::clone(&priority);
        let other = HolderPriority::default();
        let now = Instant::now();
        let demand = priority.foreground(now, WINDOW);
        assert!(demand.is_some());
        assert_eq!(clone.background(now, WINDOW, || Some(())), None);
        assert_eq!(other.background(now, WINDOW, || Some(())), Some(()));
    }
}
