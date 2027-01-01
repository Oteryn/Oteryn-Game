//! First-come hand-off of the single ready durability holder to refused owners.
//!
//! Every checkout of the holder is non-blocking. Without an order, the owners that a busy
//! holder refused all wake at its return and the fastest retry takes it: a slower owner, such
//! as a fresh admission, can lose every return until its recovery window runs out. An owner
//! that retries a refused checkout takes a ticket ([`HolderWaiter`]). While a ticket older than
//! a checkout's own is waiting, the checkout is refused, so a returned holder goes to the
//! owner refused first. A served owner keeps its place across related passes until its operation
//! ends or reaches its absolute deadline. A dependency wait can temporarily yield the reservation.
//! The place is an order, not a claim on an idle connection: once the holder has been idle for
//! [`IDLE_RESERVATION`], an owner between its passes no longer keeps it, and after twice that
//! time nobody does: whoever asks first takes it, and the older owner stays ahead of every later
//! one at the next return. The first interval lets an operation of several passes reach its next
//! checkout; the second lets the oldest refused owner, which looks once per interval, go first.
//! Tickets are keyed by the owning task, or by an explicit scope for independent futures polled
//! in one task. Root tasks spawned on an owner's behalf inherit its key. A future driven outside
//! any task by its thread's `block_on` is keyed by that thread.
use std::collections::HashMap;
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::{sync::Notify, time::Instant};

mod metrics;

/// An independent future scope, its owning task, or the thread driving it outside any task.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum OwnerKey {
    Background(u64),
    /// A [`HolderPlace`], kept by a job that takes its turns in separate operations.
    Place(u64),
    Scoped(u64),
    Task(tokio::task::Id),
    Thread(std::thread::ThreadId),
}

pub(super) fn is_background() -> bool {
    matches!(current_owner(), OwnerKey::Background(_))
}

tokio::task_local! {
    /// An explicit future owner, also inherited by root tasks spawned on its behalf.
    static SPAWNED_FOR: OwnerKey;
}

/// The current owner: an explicit future scope or inherited owner, else the current task,
/// else the current thread.
pub(super) fn current_owner() -> OwnerKey {
    SPAWNED_FOR.try_with(|owner| *owner).unwrap_or_else(|_| {
        tokio::task::try_id().map_or_else(
            || OwnerKey::Thread(std::thread::current().id()),
            OwnerKey::Task,
        )
    })
}

static NO_HOLDER_WAIT: LazyLock<Mutex<HashMap<OwnerKey, usize>>> = LazyLock::new(Mutex::default);

pub(in crate::durability) struct NoHolderWait(OwnerKey);

impl NoHolderWait {
    pub(in crate::durability) fn enter() -> Self {
        let owner = current_owner();
        *NO_HOLDER_WAIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(owner)
            .or_default() += 1;
        Self(owner)
    }
}

impl Drop for NoHolderWait {
    fn drop(&mut self) {
        let mut owners = NO_HOLDER_WAIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let std::collections::hash_map::Entry::Occupied(mut entry) = owners.entry(self.0) {
            *entry.get_mut() -= 1;
            if *entry.get() == 0 {
                entry.remove();
            }
        }
    }
}

pub(super) fn holder_wait_forbidden() -> bool {
    NO_HOLDER_WAIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(&current_owner())
}

/// Runs `future` as work of `owner`, so its checkouts keep the owner's place.
pub(super) fn spawned_for<F: Future>(
    owner: OwnerKey,
    future: F,
) -> tokio::task::futures::TaskLocalFuture<OwnerKey, F> {
    SPAWNED_FOR.scope(owner, future)
}

struct Waiter {
    owner: OwnerKey,
    ticket: u64,
    ready: Arc<Notify>,
    deadline: Instant,
    suspended: usize,
    /// Set by a refused checkout while the owner waits for the holder; cleared by a served one.
    refused_at: Option<Instant>,
    /// The owner's last refusal, kept across its served passes: its place in the queue.
    last_refused: Option<Instant>,
    /// The refused pass can run beside others, so it does not end a running group of them.
    shared: bool,
    /// Returned holders offered to this owner since it last looked at the holder.
    unanswered: u8,
    /// Where the owner last asked for the holder, for the wait report of a later owner.
    site: Option<&'static std::panic::Location<'static>>,
}

impl Waiter {
    fn refused(&self, now: Instant) -> bool {
        self.waiting(now) && self.refused_at.is_some()
    }

    fn waiting(&self, now: Instant) -> bool {
        self.suspended == 0
            && self.unanswered < LAPSED_OFFERS
            && now < self.deadline
            && self.last_refused.is_some()
    }
}

/// The current owner's position for an idle holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// The owner was refused the holder and no owner ahead of it still waits.
    Mine,
    /// An older owner still waits: the holder is kept for it.
    Kept,
    /// Nobody waits ahead, and the owner was not refused the holder: a failed step of its own
    /// failed for another reason.
    Free,
}

/// How long a returned holder stays idle for an older owner that does not take it.
pub(super) const IDLE_RESERVATION: Duration = Duration::from_millis(10);

/// Returned holders that an owner may leave unanswered before it stops holding later owners
/// back. An owner that waits for the holder looks at every return; one that waits for something
/// else, such as a lock of the owner behind it, would keep every return idle until its deadline.
/// It keeps its number and is first again as soon as it asks.
const LAPSED_OFFERS: u8 = 4;

/// Maximum retry tickets retained by one root; excess owners keep using plain backoff.
const MAX_HOLDER_WAITERS: usize = 1024;

pub(super) const HOLDER_QUEUE_ALLOCATION_BYTES: usize = MAX_HOLDER_WAITERS
    * (std::mem::size_of::<Waiter>()
        + std::mem::size_of::<Notify>()
        + 2 * std::mem::size_of::<usize>());

pub(super) struct HolderQueue {
    next_ticket: u64,
    waiters: Vec<Waiter>,
    /// When the holder was last returned to idle; `None` while it is checked out.
    idle_since: Option<Instant>,
}

impl Default for HolderQueue {
    fn default() -> Self {
        Self {
            next_ticket: 0,
            waiters: Vec::with_capacity(MAX_HOLDER_WAITERS),
            idle_since: None,
        }
    }
}

impl HolderQueue {
    fn find(&self, owner: OwnerKey) -> Option<&Waiter> {
        self.waiters.iter().find(|waiter| waiter.owner == owner)
    }

    pub(super) fn wake_oldest(&self, now: Instant) {
        if let Some(waiter) = self
            .waiters
            .iter()
            .find(|waiter| waiter.waiting(now))
            .filter(|waiter| waiter.refused(now))
        {
            waiter.ready.notify_one();
        }
    }

    /// The holder is idle again: its oldest owner has [`IDLE_RESERVATION`] to take it.
    pub(super) fn returned(&mut self, now: Instant) {
        self.idle_since = Some(now);
        self.wake_oldest(now);
        if let Some(waiter) = self
            .waiters
            .iter_mut()
            .find(|waiter| waiter.waiting(now))
            .filter(|waiter| waiter.refused(now))
        {
            waiter.unanswered = waiter.unanswered.saturating_add(1);
        }
    }

    /// The holder is checked out, by an owner with or without a ticket.
    pub(super) fn taken(&mut self) {
        self.idle_since = None;
    }

    pub(super) fn reservation(&self, owner: OwnerKey, now: Instant) -> Option<(OwnerKey, Instant)> {
        let idle = self
            .idle_since
            .map_or(Duration::ZERO, |since| now.duration_since(since));
        let keeps = |waiter: &Waiter| {
            waiter.waiting(now)
                && (idle < IDLE_RESERVATION || (idle < IDLE_RESERVATION * 2 && waiter.refused(now)))
        };
        let mine = self.find(owner);
        self.waiters.iter().find_map(|waiter| {
            let older = mine.is_none_or(|mine| waiter.ticket < mine.ticket);
            (older && keeps(waiter)).then_some((waiter.owner, waiter.last_refused?))
        })
    }

    /// The oldest owner ahead of `owner` that still waits: its last checkout site, and whether
    /// that checkout was refused.
    pub(super) fn older_owner(
        &self,
        owner: OwnerKey,
    ) -> Option<(Option<&'static std::panic::Location<'static>>, bool)> {
        let now = Instant::now();
        let mine = self.find(owner).map(|waiter| waiter.ticket);
        self.waiters
            .iter()
            .find(|waiter| waiter.waiting(now) && mine.is_none_or(|mine| waiter.ticket < mine))
            .map(|waiter| (waiter.site, waiter.refused(now)))
    }

    /// `owner` asked for the holder at `site`.
    pub(super) fn seen_at(
        &mut self,
        owner: OwnerKey,
        site: &'static std::panic::Location<'static>,
    ) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.site = Some(site);
        }
    }

    pub(super) fn notification(&self, owner: OwnerKey) -> Option<Arc<Notify>> {
        self.find(owner).map(|waiter| Arc::clone(&waiter.ready))
    }

    /// The turn of `owner` for an idle holder. An owner without a ticket comes after every
    /// ticket.
    pub(super) fn turn(&self, owner: OwnerKey, now: Instant) -> Turn {
        let mine = self.find(owner);
        if self.reservation(owner, now).is_some() {
            Turn::Kept
        } else if mine.is_some_and(|mine| mine.refused(now)) {
            Turn::Mine
        } else {
            Turn::Free
        }
    }

    /// A refused checkout keeps the owner's ticket waiting.
    pub(super) fn refused(&mut self, owner: OwnerKey, now: Instant) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.refused_at.get_or_insert(now);
            waiter.last_refused = Some(now);
            waiter.shared = false;
            waiter.unanswered = 0;
        }
    }

    /// The owner looks for its turn, so it answers the holders offered to it.
    pub(super) fn attending(&mut self, owner: OwnerKey) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.unanswered = 0;
        }
    }

    /// The pass for which the owner was refused last can run beside others.
    pub(super) fn mark_shared(&mut self, owner: OwnerKey) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.shared = true;
        }
    }

    /// Whether an older owner waits for a pass that has to run alone.
    pub(super) fn alone_ahead(&self, owner: OwnerKey, now: Instant) -> bool {
        let mine = self.find(owner).map(|waiter| waiter.ticket);
        self.waiters.iter().any(|waiter| {
            waiter.refused(now) && !waiter.shared && mine.is_none_or(|mine| waiter.ticket < mine)
        })
    }

    /// A served checkout: the owner keeps its place for the rest of its step, but a later
    /// failure of that step is no refusal of the holder.
    pub(super) fn served(&mut self, owner: OwnerKey) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.refused_at = None;
            waiter.unanswered = 0;
        }
    }

    /// The owner holds no later owner back, as when it gave up its retries.
    fn stop_waiting(&mut self, owner: OwnerKey) {
        if let Some(waiter) = self.waiter_mut(owner) {
            waiter.refused_at = None;
            waiter.last_refused = None;
        }
    }

    fn waiter_mut(&mut self, owner: OwnerKey) -> Option<&mut Waiter> {
        self.waiters.iter_mut().find(|waiter| waiter.owner == owner)
    }

    /// Enqueues `owner` as refused now. `false` when full or it already holds a ticket. A held
    /// ticket that ends before this wait keeps its number and lasts as long as the wait: an
    /// expired one would leave the owner waiting behind every later owner.
    fn enqueue(&mut self, owner: OwnerKey, now: Instant, deadline: Instant) -> bool {
        if now >= deadline {
            return false;
        }
        if let Some(waiter) = self.waiter_mut(owner) {
            if waiter.deadline < deadline {
                waiter.deadline = deadline;
                waiter.refused_at.get_or_insert(now);
                waiter.last_refused = Some(now);
                waiter.unanswered = 0;
            }
            return false;
        }
        if self.waiters.len() >= MAX_HOLDER_WAITERS {
            return false;
        }
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.waiters.push(Waiter {
            owner,
            ticket,
            ready: Arc::new(Notify::new()),
            deadline,
            suspended: 0,
            refused_at: Some(now),
            last_refused: Some(now),
            shared: false,
            unanswered: 0,
            site: None,
        });
        true
    }

    fn remove(&mut self, owner: OwnerKey) {
        self.waiters.retain(|waiter| waiter.owner != owner);
    }
}

/// Yield the head reservation while acquiring another owner. Keep the ticket
/// and its original deadline so immediate reacquisition keeps its ordering.
pub(super) async fn without_reservation<F: Future>(
    queue: &Mutex<HolderQueue>,
    future: F,
) -> F::Output {
    let owner = current_owner();
    let ticket = queue.lock().ok().and_then(|mut queue| {
        let waiter = queue.waiter_mut(owner)?;
        waiter.suspended += 1;
        let ticket = waiter.ticket;
        queue.wake_oldest(Instant::now());
        Some(ticket)
    });
    let _suspended = ticket.map(|ticket| ReservationSuspension {
        queue,
        owner,
        ticket,
    });
    future.await
}

struct ReservationSuspension<'a> {
    queue: &'a Mutex<HolderQueue>,
    owner: OwnerKey,
    ticket: u64,
}

impl Drop for ReservationSuspension<'_> {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.queue.lock()
            && let Some(waiter) = queue
                .waiter_mut(self.owner)
                .filter(|waiter| waiter.ticket == self.ticket)
        {
            waiter.suspended -= 1;
            queue.wake_oldest(Instant::now());
        }
    }
}

/// An owner's place in the holder queue, from its first retried refusal until it finishes.
/// Dropping it, also by cancellation, leaves the queue and wakes the owners behind it.
#[must_use = "the queue place ends when the waiter is dropped"]
pub struct HolderWaiter {
    queue: Arc<Mutex<HolderQueue>>,
    returned: Arc<Notify>,
    owner: OwnerKey,
}

impl HolderWaiter {
    pub(super) fn owner(&self) -> OwnerKey {
        self.owner
    }

    /// Takes a place for the current owner, refused now. `None` when an outer retry of the
    /// same owner already holds its place, or the queue is full.
    pub(super) fn enqueue(
        queue: &Arc<Mutex<HolderQueue>>,
        returned: &Arc<Notify>,
        deadline: Instant,
    ) -> Option<Self> {
        Self::enqueue_as(queue, returned, current_owner(), deadline)
    }

    fn enqueue_as(
        queue: &Arc<Mutex<HolderQueue>>,
        returned: &Arc<Notify>,
        owner: OwnerKey,
        deadline: Instant,
    ) -> Option<Self> {
        let mut locked = queue.lock().ok()?;
        locked
            .enqueue(owner, Instant::now(), deadline)
            .then(|| Self {
                queue: Arc::clone(queue),
                returned: Arc::clone(returned),
                owner,
            })
    }

    /// The owner gave up its retries: its place stops holding later owners.
    pub fn stop_waiting(&self) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.stop_waiting(self.owner);
            queue.wake_oldest(Instant::now());
        }
        self.returned.notify_waiters();
    }
}

impl Drop for HolderWaiter {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.remove(self.owner);
            queue.wake_oldest(Instant::now());
        }
        self.returned.notify_waiters();
    }
}

/// A place that outlives one operation, for a recurring job whose turn may be longer away than
/// one of its attempts lasts. A ticket dropped at the end of every attempt starts each time
/// behind all owners that came in between, so on a busy holder the job may never be served.
/// The place reserves the holder only while it is attended; between two attempts it keeps
/// nothing but its number.
#[must_use = "the queue place ends when it is dropped"]
pub struct HolderPlace(HolderWaiter);

impl HolderPlace {
    /// `None` when the queue is full.
    pub(super) fn take(queue: &Arc<Mutex<HolderQueue>>, returned: &Arc<Notify>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let owner = OwnerKey::Place(NEXT.fetch_add(1, Ordering::Relaxed));
        HolderWaiter::enqueue_as(queue, returned, owner, Instant::now() + IDLE_RESERVATION)
            .map(Self)
    }

    pub(super) fn owner(&self) -> OwnerKey {
        self.0.owner()
    }

    /// The place waits for the holder, as refused now, until `until` or the guard's drop.
    pub(super) fn attend(&self, until: Instant) -> AttendedPlace<'_> {
        if let Ok(mut queue) = self.0.queue.lock()
            && let Some(waiter) = queue.waiter_mut(self.0.owner)
        {
            let now = Instant::now();
            waiter.deadline = until;
            waiter.refused_at = Some(now);
            waiter.last_refused = Some(now);
            waiter.unanswered = 0;
        }
        AttendedPlace(&self.0)
    }
}

pub(super) struct AttendedPlace<'a>(&'a HolderWaiter);

impl Drop for AttendedPlace<'_> {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.0.queue.lock() {
            let now = Instant::now();
            if let Some(waiter) = queue.waiter_mut(self.0.owner) {
                waiter.deadline = now;
                waiter.refused_at = None;
            }
            queue.wake_oldest(now);
        }
        self.0.returned.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    const OPERATION_WINDOW: Duration = Duration::from_secs(4);

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn run(test: impl AsyncFnOnce() -> TestResult) -> TestResult {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?
            .block_on(test())
    }

    async fn owners() -> Result<(OwnerKey, OwnerKey, OwnerKey), tokio::task::JoinError> {
        let first = tokio::spawn(async { current_owner() }).await?;
        let second = tokio::spawn(async { current_owner() }).await?;
        // Outside any task: the thread driving `block_on`.
        Ok((first, second, current_owner()))
    }

    #[test]
    fn only_an_older_pass_that_runs_alone_stops_a_shared_one() {
        let mut queue = HolderQueue::default();
        let now = Instant::now();
        let [first, alone, last] = [1, 2, 3].map(OwnerKey::Scoped);
        for owner in [first, alone, last] {
            assert!(queue.enqueue(owner, now, now + OPERATION_WINDOW));
        }
        queue.mark_shared(first);
        queue.mark_shared(last);
        assert!(!queue.alone_ahead(first, now));
        assert!(queue.alone_ahead(last, now));
        assert!(
            queue.alone_ahead(OwnerKey::Scoped(9), now),
            "an owner without a ticket comes last"
        );
        // The next pass of an owner can be of the other kind.
        queue.refused(first, now);
        queue.served(alone);
        assert!(queue.alone_ahead(last, now));
        queue.mark_shared(first);
        assert!(!queue.alone_ahead(last, now));
    }

    #[test]
    fn an_owner_that_answers_no_offer_stops_holding_the_queue_and_keeps_its_number() {
        let mut queue = HolderQueue::default();
        let now = Instant::now();
        let [absent, waiting] = [1, 2].map(OwnerKey::Scoped);
        for owner in [absent, waiting] {
            assert!(queue.enqueue(owner, now, now + OPERATION_WINDOW));
        }
        for _ in 0..LAPSED_OFFERS {
            assert_eq!(queue.turn(waiting, now), Turn::Kept);
            queue.returned(now);
            queue.attending(waiting);
        }
        assert_eq!(queue.turn(waiting, now), Turn::Mine);
        // It asks again: its older number puts it first.
        queue.attending(absent);
        assert_eq!(queue.turn(absent, now), Turn::Mine);
        assert_eq!(queue.turn(waiting, now), Turn::Kept);
        // An owner that looks at every return never lapses.
        for _ in 0..=LAPSED_OFFERS {
            queue.returned(now);
            queue.refused(absent, now);
        }
        assert_eq!(queue.turn(waiting, now), Turn::Kept);
    }

    #[test]
    fn a_later_wait_of_the_same_owner_extends_its_expired_ticket() {
        let mut queue = HolderQueue::default();
        let now = Instant::now();
        let [first, second] = [1, 2].map(OwnerKey::Scoped);
        assert!(queue.enqueue(first, now, now + IDLE_RESERVATION));
        assert!(queue.enqueue(second, now, now + OPERATION_WINDOW));
        let later = now + IDLE_RESERVATION * 2;
        assert_eq!(queue.turn(second, later), Turn::Mine);
        assert!(
            !queue.enqueue(first, later, now + OPERATION_WINDOW),
            "the owner keeps its one ticket"
        );
        assert_eq!(queue.turn(first, later), Turn::Mine);
        assert_eq!(queue.turn(second, later), Turn::Kept);
        assert_eq!(queue.waiters.len(), 2);
    }

    #[test]
    fn a_full_holder_queue_refuses_new_tickets_without_growing() -> TestResult {
        let mut queue = HolderQueue::default();
        let allocated = queue.waiters.capacity();
        let now = Instant::now();
        for index in 0..MAX_HOLDER_WAITERS {
            assert!(queue.enqueue(
                OwnerKey::Scoped(u64::try_from(index)?),
                now,
                now + OPERATION_WINDOW
            ));
        }
        let overflow = OwnerKey::Scoped(u64::MAX);
        assert!(
            !queue.enqueue(overflow, now, now + OPERATION_WINDOW),
            "a full queue must refuse a new ticket"
        );
        assert_eq!(queue.waiters.len(), MAX_HOLDER_WAITERS);
        assert_eq!(queue.waiters.capacity(), allocated);
        assert_eq!(queue.turn(overflow, now), Turn::Kept);
        queue.remove(OwnerKey::Scoped(0));
        assert!(queue.enqueue(overflow, now, now + OPERATION_WINDOW));
        assert_eq!(queue.turn(overflow, now), Turn::Kept);
        assert_eq!(queue.waiters.capacity(), allocated);
        Ok(())
    }

    #[test]
    fn a_place_keeps_its_number_between_its_turns_and_reserves_only_while_attended() -> TestResult {
        run(async || {
            let (first, second, _) = owners().await?;
            let queue = Arc::new(Mutex::new(HolderQueue::default()));
            let returned = Arc::new(Notify::new());
            let turn = |owner| -> Result<Turn, Box<dyn std::error::Error>> {
                let queue = queue.lock().map_err(|_| "queue")?;
                Ok(queue.turn(owner, Instant::now()))
            };
            let until = Instant::now() + OPERATION_WINDOW;
            let ahead = HolderWaiter::enqueue_as(&queue, &returned, first, until).ok_or("first")?;
            let place = HolderPlace::take(&queue, &returned).ok_or("place")?;
            let attended = place.attend(until);
            let _later =
                HolderWaiter::enqueue_as(&queue, &returned, second, until).ok_or("second")?;
            assert_eq!(turn(first)?, Turn::Mine);
            assert_eq!(turn(place.owner())?, Turn::Kept);
            // The attempt ends unserved, and the owner ahead of it is served meanwhile.
            drop(attended);
            drop(ahead);
            assert_eq!(
                turn(second)?,
                Turn::Mine,
                "an unattended place holds nobody"
            );
            // The next attempt comes before the owner that came after the first one.
            let _attended = place.attend(until);
            assert_eq!(turn(place.owner())?, Turn::Mine);
            assert_eq!(turn(second)?, Turn::Kept);
            Ok(())
        })
    }

    #[test]
    fn scoped_futures_in_one_task_keep_independent_fifo_tickets() -> TestResult {
        run(async || {
            tokio::spawn(async {
                let queue = Arc::new(Mutex::new(HolderQueue::default()));
                let returned = Arc::new(Notify::new());
                let take_ticket = || async {
                    let owner = current_owner();
                    let ticket =
                        HolderWaiter::enqueue(&queue, &returned, Instant::now() + OPERATION_WINDOW);
                    tokio::task::yield_now().await;
                    assert_eq!(current_owner(), owner, "scope survives a pending poll");
                    (owner, ticket)
                };
                let mut first = std::pin::pin!(
                    crate::durability::DurabilityRoot::with_holder_owner(take_ticket())
                );
                let mut second = std::pin::pin!(
                    crate::durability::DurabilityRoot::with_holder_owner(take_ticket())
                );
                let (mut first_result, mut second_result) = (None, None);
                let ((first_owner, first_ticket), (second_owner, second_ticket)) =
                    std::future::poll_fn(|cx| {
                        if first_result.is_none()
                            && let std::task::Poll::Ready(result) = first.as_mut().poll(cx)
                        {
                            first_result = Some(result);
                        }
                        if second_result.is_none()
                            && let std::task::Poll::Ready(result) = second.as_mut().poll(cx)
                        {
                            second_result = Some(result);
                        }
                        match (first_result.take(), second_result.take()) {
                            (Some(first), Some(second)) => std::task::Poll::Ready((first, second)),
                            (first, second) => {
                                first_result = first;
                                second_result = second;
                                std::task::Poll::Pending
                            }
                        }
                    })
                    .await;
                assert_ne!(first_owner, second_owner);
                assert!(first_ticket.is_some() && second_ticket.is_some());
                {
                    let mut locked = queue.lock().map_err(|_| "queue poisoned")?;
                    let now = Instant::now();
                    assert_eq!(locked.turn(first_owner, now), Turn::Mine);
                    assert_eq!(locked.turn(second_owner, now), Turn::Kept);
                    locked.served(first_owner);
                    assert!(
                        locked
                            .find(second_owner)
                            .is_some_and(|waiter| waiter.refused(now))
                    );
                }
                drop(first_ticket);
                assert_eq!(
                    queue
                        .lock()
                        .map_err(|_| "queue poisoned")?
                        .turn(second_owner, Instant::now()),
                    Turn::Mine
                );
                drop(second_ticket);
                assert!(
                    queue
                        .lock()
                        .map_err(|_| "queue poisoned")?
                        .waiters
                        .is_empty()
                );
                Ok::<(), &'static str>(())
            })
            .await??;
            Ok(())
        })
    }

    #[test]
    fn the_oldest_waiting_owner_takes_the_idle_holder_before_later_ones() -> TestResult {
        run(async || {
            let (first, second, later) = owners().await?;
            let mut queue = HolderQueue::default();
            let now = Instant::now();
            assert!(queue.enqueue(first, now, now + OPERATION_WINDOW));
            assert!(queue.enqueue(second, now, now + OPERATION_WINDOW));
            assert_eq!(queue.turn(first, now), Turn::Mine);
            assert_eq!(queue.turn(second, now), Turn::Kept);
            // An owner without a ticket, such as a background pass, comes after every ticket.
            assert_eq!(queue.turn(later, now), Turn::Kept);

            // Refused again, the first owner keeps its old place.
            queue.refused(first, now);
            assert_eq!(queue.turn(first, now), Turn::Mine);
            assert_eq!(queue.turn(second, now), Turn::Kept);

            // A re-enqueue of the same owner keeps its ticket.
            assert!(!queue.enqueue(first, now, now + OPERATION_WINDOW));
            queue.remove(first);
            assert_eq!(queue.turn(second, now), Turn::Mine);
            queue.remove(second);
            assert_eq!(queue.turn(later, now), Turn::Free);
            Ok(())
        })
    }

    #[test]
    fn a_served_owner_keeps_its_place_until_its_step_ends() -> TestResult {
        run(async || {
            let (first, second, _) = owners().await?;
            let mut queue = HolderQueue::default();
            let now = Instant::now();
            assert!(queue.enqueue(first, now, now + OPERATION_WINDOW));
            assert!(queue.enqueue(second, now, now + OPERATION_WINDOW * 2));
            queue.served(first);
            // While the holder has not been returned, later owners wait for its next pass,
            // however far away it is.
            let later = now + OPERATION_WINDOW / 2;
            assert_eq!(queue.turn(second, later), Turn::Kept);
            // Its own retry keeps the backoff of a step that failed for another reason.
            assert_eq!(queue.turn(first, later), Turn::Free);
            // The original operation deadline ends its place, even after a pass was served.
            tokio::time::advance(Duration::from_secs(2)).await;
            let between_passes = Instant::now();
            assert_eq!(queue.turn(second, between_passes), Turn::Kept);
            queue.refused(first, between_passes);
            tokio::time::advance(Duration::from_secs(2)).await;
            assert_eq!(queue.turn(second, Instant::now()), Turn::Mine);
            queue.remove(first);
            assert_eq!(queue.turn(second, later), Turn::Mine);
            Ok(())
        })
    }

    #[test]
    fn an_idle_holder_is_kept_for_an_absent_owner_only_briefly() -> TestResult {
        run(async || {
            let (first, second, later) = owners().await?;
            let mut queue = HolderQueue::default();
            let now = Instant::now();
            assert!(queue.enqueue(first, now, now + OPERATION_WINDOW));
            assert!(queue.enqueue(second, now, now + OPERATION_WINDOW));
            queue.taken();
            queue.served(first);
            queue.returned(now);
            // The next pass of the same operation comes at once: it keeps its place.
            let next_pass = now + IDLE_RESERVATION / 2;
            assert_eq!(queue.turn(second, next_pass), Turn::Kept);
            assert_eq!(queue.turn(later, next_pass), Turn::Kept);
            // It does other work instead: the holder does not idle until its deadline.
            let elsewhere = now + IDLE_RESERVATION;
            assert_eq!(queue.turn(second, elsewhere), Turn::Mine);
            // The refused owner is next in line; a later one waits until it had time to look.
            assert_eq!(queue.turn(later, elsewhere), Turn::Kept);
            assert_eq!(queue.turn(later, now + IDLE_RESERVATION * 2), Turn::Free);
            queue.taken();
            queue.served(second);
            // Back and refused, it is ahead of every later owner at the next return.
            queue.refused(first, elsewhere);
            queue.refused(later, elsewhere);
            queue.returned(elsewhere);
            assert_eq!(queue.turn(first, elsewhere), Turn::Mine);
            assert_eq!(queue.turn(second, elsewhere), Turn::Kept);
            assert_eq!(queue.turn(later, elsewhere), Turn::Kept);
            Ok(())
        })
    }

    #[test]
    fn a_stale_refusal_no_longer_keeps_the_holder() -> TestResult {
        run(async || {
            let (first, second, later) = owners().await?;
            let mut queue = HolderQueue::default();
            let now = Instant::now();
            assert!(queue.enqueue(first, now, now + OPERATION_WINDOW));
            assert!(queue.enqueue(
                second,
                now + OPERATION_WINDOW / 2,
                now + OPERATION_WINDOW * 2
            ));
            let stale = now + OPERATION_WINDOW;
            assert_eq!(queue.turn(first, stale), Turn::Free);
            assert_eq!(queue.turn(second, stale), Turn::Mine);
            assert_eq!(queue.turn(later, stale), Turn::Kept);
            assert_eq!(queue.turn(later, now + OPERATION_WINDOW * 2), Turn::Free);
            Ok(())
        })
    }

    #[test]
    fn movement_and_trade_inspection_finish_without_lane_holder_cycle() -> TestResult {
        run(async || {
            use crate::durability::{DurabilityRoot, spell_owner_commit::SpellLane};
            let world = crate::foundation::WorldId::decode(&[
                0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
            ])?;
            let channel = crate::foundation::ChannelId::decode(&[
                0, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2,
            ])?;
            let lane = SpellLane::new(world, channel);
            let queue = Arc::new(Mutex::new(HolderQueue::default()));
            let returned = Arc::new(Notify::new());
            let inspection_has_lane = Notify::new();
            let movement_registered = Notify::new();

            let movement = DurabilityRoot::with_holder_owner(async {
                inspection_has_lane.notified().await;
                let _ticket =
                    HolderWaiter::enqueue(&queue, &returned, Instant::now() + OPERATION_WINDOW)
                        .ok_or("movement ticket")?;
                movement_registered.notify_one();
                let permit = without_reservation(&queue, lane.acquire())
                    .await
                    .map_err(|_| "movement lane")?;
                assert!(
                    queue
                        .lock()
                        .map_err(|_| "queue poisoned")?
                        .turn(current_owner(), Instant::now())
                        == Turn::Mine
                );
                drop(permit);
                Ok::<_, &'static str>(())
            });
            let inspection = DurabilityRoot::with_holder_owner(async {
                // Model the strongest legacy ordering: inspection owns the lane
                // when it asks for the same holder movement is queued to acquire.
                let permit = lane.acquire().await.map_err(|_| "inspection lane")?;
                inspection_has_lane.notify_one();
                movement_registered.notified().await;
                let ticket =
                    HolderWaiter::enqueue(&queue, &returned, Instant::now() + OPERATION_WINDOW)
                        .ok_or("inspection ticket")?;
                let notification = queue
                    .lock()
                    .map_err(|_| "queue poisoned")?
                    .notification(current_owner())
                    .ok_or("inspection notification")?;
                loop {
                    let moved = notification.notified();
                    {
                        let mut queue = queue.lock().map_err(|_| "queue poisoned")?;
                        if queue.turn(current_owner(), Instant::now()) == Turn::Mine {
                            queue.served(current_owner());
                            break;
                        }
                    }
                    moved.await;
                }
                drop((ticket, permit));
                Ok::<_, &'static str>(())
            });
            // The deadline is shorter than either ticket. Waiting for a ticket
            // to expire cannot rescue the two leaked dependencies in this test.
            let (movement, inspection) = tokio::time::timeout(Duration::from_millis(100), async {
                tokio::join!(movement, inspection)
            })
            .await?;
            movement?;
            inspection?;
            Ok(())
        })
    }

    #[test]
    fn dropping_a_waiter_leaves_the_queue_and_spawned_work_keeps_its_owner() -> TestResult {
        run(async || {
            let queue = Arc::new(Mutex::new(HolderQueue::default()));
            let returned = Arc::new(Notify::new());
            let (queue_in, returned_in) = (Arc::clone(&queue), Arc::clone(&returned));
            let checked = tokio::spawn(async move {
                let waiter = HolderWaiter::enqueue(
                    &queue_in,
                    &returned_in,
                    Instant::now() + OPERATION_WINDOW,
                );
                let nested = HolderWaiter::enqueue(
                    &queue_in,
                    &returned_in,
                    Instant::now() + OPERATION_WINDOW,
                );
                let owner = OwnerKey::Task(tokio::task::id());
                let spawned = tokio::spawn(spawned_for(owner, async { current_owner() })).await;
                (
                    waiter.is_some(),
                    nested.is_none(),
                    spawned.is_ok_and(|spawned| spawned == owner),
                )
            })
            .await?;
            assert_eq!(checked, (true, true, true));
            let empty = queue.lock().is_ok_and(|queue| queue.waiters.is_empty());
            assert!(empty);
            Ok(())
        })
    }
}
