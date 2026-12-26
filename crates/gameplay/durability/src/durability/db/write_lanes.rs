//! Several write connections beside the holder (stage 5 of the parallel durability design,
//! `docs/architecture/reviews/OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` chapter 5).
//!
//! A pass that names its owners runs beside the others of its kind; every other pass runs alone.
//! The gate between them is the holder itself. The first shared pass takes it in turn, like any
//! pass, and the last one gives it back. While the group has it an ordinary pass finds the holder
//! busy, as always, and the order of the holder queue decides who is next. A shared pass joins a
//! running group only while no ordinary pass waits in front of it.
//!
//! Lane 0 takes only passes whose player waits for the commit. Background saves have the other
//! lanes, one lane per stream of save numbers, so the saves of one stream run in the order in
//! which they were issued. With one write connection there are no lanes and every pass runs on
//! the holder. A pass with owners is a shared one there too, for the sake of the other processes
//! on this database (see [`super::pass_locks`]).
use super::pass_locks::{PassKey, PassKeys};
use super::slot_fence;
use super::{
    DB_PASS_DEADLINE, DurabilityRoot, HOLDER_IDLE_TIMEOUT, HOLDER_MAX_LIFETIME,
    HOLDER_RELEASE_FLOOR, HOLDER_RETURN_POLL, IssuedSemanticPass, PassBudget, PassOwner,
    ROOT_RECOVERY_WINDOW, ROOT_TOTAL_RESIDENT_BYTES, RootRuntime, Site, holder_deadline,
    holder_queue, holder_recovery, holder_wait_forbidden, note_checkout_refusal, note_holder_use,
    note_undone_pass, pass_issuance_deadline, read_pool, write_figures,
};
use crate::durability::{
    CheckoutOutcome, CheckoutResult, DurabilityError, HolderBusy, SqlxFailureClass,
};
use sqlx::pool::{PoolConnection, PoolConnectionReturnDisposition};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Postgres};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// The most write connections one root may be configured with.
pub const MAX_WRITE_CONNECTIONS: u32 = 64;

/// Who waits for the commit of a shared pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::durability) enum LaneUse {
    /// A player's action that is answered only after its commit.
    CommitFirst,
    /// A save of what memory already holds. It selects the connection only, never the order:
    /// the save waits for the group in arrival order like every other foreground owner. All saves
    /// with the same `home` use one lane, whoever is in them.
    Background { home: u64 },
}

struct Lane {
    /// One permit: the pass that has or gets the one connection of this lane, in arrival order.
    turn: Arc<Semaphore>,
    pool: OnceLock<Option<PgPool>>,
    /// The number of the connection that is open now (see [`slot_fence::writer`]).
    number: Arc<AtomicI32>,
}

#[derive(Default)]
struct Group {
    /// The passes that run now, and the lost ones whose server process has not ended yet.
    passes: usize,
    lost: usize,
    /// The holder, while the group has it.
    holder: Option<PoolConnection<Postgres>>,
    /// The owners of the lost passes.
    blocked: Vec<PassKey>,
}

pub(super) struct WriteLanes {
    lanes: Vec<Lane>,
    group: Mutex<Group>,
    /// An ordinary pass was refused since the group started, so nobody joins it any more.
    closed: AtomicBool,
    /// The group has the holder, readable without its lock.
    has_holder: AtomicBool,
    changed: Notify,
}

impl WriteLanes {
    /// `connections` counts the write connections of the root; one means the holder alone.
    pub(super) fn new(connections: u32) -> Self {
        let lanes = if connections > 1 {
            connections.min(MAX_WRITE_CONNECTIONS)
        } else {
            0
        };
        Self {
            lanes: (0..lanes)
                .map(|_| Lane {
                    turn: Arc::new(Semaphore::new(1)),
                    pool: OnceLock::new(),
                    number: Arc::default(),
                })
                .collect(),
            group: Mutex::default(),
            closed: AtomicBool::new(false),
            has_holder: AtomicBool::new(false),
            changed: Notify::new(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    pub(super) fn has_holder(&self) -> bool {
        self.has_holder.load(Ordering::Acquire)
    }

    /// An ordinary pass found the holder busy: the running group ends without a new pass.
    pub(super) fn alone_refused(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// No shared pass has an unknown outcome.
    pub(super) fn settled(&self) -> bool {
        self.group.lock().is_ok_and(|group| group.lost == 0)
    }

    fn blocks(&self, keys: &PassKeys) -> bool {
        self.group.lock().map_or(true, |group| {
            group.blocked.iter().any(|blocked| keys.contains(blocked))
        })
    }

    /// The lane that the passes of these owners share. Lane 0 is never the answer.
    fn home(&self, keys: &PassKeys, usage: LaneUse) -> usize {
        let owner = match usage {
            LaneUse::Background { home } => home,
            LaneUse::CommitFirst => keys.home(),
        };
        let lanes = self.lanes.len().saturating_sub(1).max(1);
        let lanes = u64::try_from(lanes).unwrap_or(1);
        1 + usize::try_from(owner % lanes).unwrap_or(0)
    }

    fn block(&self, keys: &PassKeys) {
        if let Ok(mut group) = self.group.lock() {
            group.lost += 1;
            group.blocked.extend(keys.iter().copied());
        }
        self.changed.notify_waiters();
    }

    fn unblock(&self, keys: &PassKeys) {
        if let Ok(mut group) = self.group.lock() {
            group.lost = group.lost.saturating_sub(1);
            for key in keys.iter() {
                if let Some(at) = group.blocked.iter().position(|blocked| blocked == key) {
                    group.blocked.swap_remove(at);
                }
            }
        }
        self.changed.notify_waiters();
    }

    /// The pools that are open.
    pub(super) fn pools(&self) -> impl Iterator<Item = &PgPool> {
        self.lanes
            .iter()
            .filter_map(|lane| lane.pool.get().and_then(Option::as_ref))
    }

    /// Close the pools and keep a late pass from opening one that teardown missed.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) async fn close(&self) {
        for lane in &self.lanes {
            if let Some(pool) = lane.pool.get_or_init(|| None) {
                pool.close().await;
            }
        }
    }
}

fn runtime_of(runtime: &RootRuntime) -> Option<tokio::runtime::Handle> {
    runtime
        .handle()
        .cloned()
        .or_else(|| tokio::runtime::Handle::try_current().ok())
}

/// The place of one pass in the running group. The last one gives the holder back.
struct GroupPlace {
    lanes: Arc<WriteLanes>,
    runtime: RootRuntime,
}

impl Drop for GroupPlace {
    fn drop(&mut self) {
        let holder = self.lanes.group.lock().ok().and_then(|mut group| {
            group.passes = group.passes.saturating_sub(1);
            (group.passes == 0).then(|| group.holder.take()).flatten()
        });
        if holder.is_some() {
            self.lanes.has_holder.store(false, Ordering::Release);
        }
        self.lanes.changed.notify_waiters();
        if let Some(mut holder) = holder
            && let Some(runtime) = runtime_of(&self.runtime)
        {
            let _entered = runtime.enter();
            let returned = holder
                .return_to_pool_observed_until(std::time::Instant::now() + HOLDER_RELEASE_FLOOR);
            drop(oteryn_task_supervisor::spawn_lifecycle_supervised(
                "durability-shared-group-return",
                None,
                returned,
            ));
        }
    }
}

/// What a shared pass has beside its connection.
pub(super) struct LanePass {
    lanes: Arc<WriteLanes>,
    keys: PassKeys,
    lost: AtomicBool,
}

impl LanePass {
    /// The pass ended without the answer of the server: its owners wait from now on.
    pub(super) fn unsettled(&self) {
        if !self.lost.swap(true, Ordering::AcqRel) {
            self.lanes.block(&self.keys);
        }
    }

    fn resolved(&self) {
        if self.lost.swap(false, Ordering::AcqRel) {
            self.lanes.unblock(&self.keys);
        }
    }
}

/// Kept until the connection is really back in its pool or closed, also when the pass is dropped.
struct LaneCheckout {
    pass: Arc<LanePass>,
    pool: PgPool,
    number: i32,
    fence: Arc<slot_fence::SlotFence>,
    place: GroupPlace,
    turn: OwnedSemaphorePermit,
}

impl LaneCheckout {
    fn returned(self, disposition: PoolConnectionReturnDisposition) {
        // An idle connection has answered, so its transaction has ended.
        if disposition == PoolConnectionReturnDisposition::ReturnedToIdle
            || !self.pass.lost.load(Ordering::Acquire)
        {
            self.pass.resolved();
            return;
        }
        let Some(runtime) = runtime_of(&self.place.runtime) else {
            // The runtime is gone and with it every later pass: the owners stay blocked.
            return;
        };
        let _entered = runtime.enter();
        drop(oteryn_task_supervisor::spawn_lifecycle_supervised(
            "durability-lost-commit",
            None,
            self.until_ended(),
        ));
    }

    /// Wait until the server process of the lost connection has ended. The group keeps its
    /// holder meanwhile, because an ordinary pass names no owners and could meet the
    /// transaction. Shared passes of other owners go on.
    async fn until_ended(self) {
        let mut delay = Duration::from_millis(25);
        while !self.pool.is_closed() && !self.fence.superseded() {
            if self.server_process_ended().await.unwrap_or(false) {
                break;
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_millis(250));
        }
        self.pass.resolved();
        drop((self.place, self.turn));
    }

    async fn server_process_ended(&self) -> Result<bool, sqlx::Error> {
        let mut connection = self.pool.acquire().await?;
        slot_fence::writer_ended(&mut *connection, self.number).await
    }
}

impl DurabilityRoot {
    pub(in crate::durability) fn has_write_lanes(&self) -> bool {
        !self.write_lanes.is_empty()
    }

    /// How many background saves of one scope may run at once: one for each lane that is not
    /// kept for waiting players.
    pub(in crate::durability) fn save_streams(&self) -> usize {
        self.write_lanes.lanes.len().saturating_sub(1).max(1)
    }

    /// PostgreSQL ended this shared pass to break a deadlock with another connection, of this
    /// process or of another one. It changed nothing, so its owner repeats it as if no connection
    /// had been free.
    pub(in crate::durability) fn busy_after_deadlock<T>(
        &self,
        result: Result<T, DurabilityError>,
    ) -> Result<T, DurabilityError> {
        if !matches!(
            result,
            Err(DurabilityError::Database(SqlxFailureClass::Deadlock))
        ) {
            return result;
        }
        note_undone_pass();
        Err(lane_busy())
    }

    /// Issue the pass of `keys`. With one write connection it takes the holder like an ordinary
    /// pass, refused at once when that is busy. With several, it waits for its owners, a lane and
    /// the group, except where the caller holds a lock that forbids a wait.
    ///
    /// The pass has to name the account and the character of every row that it locks or writes
    /// and that another shared pass can write too.
    #[track_caller]
    pub(in crate::durability) fn issue_owned_pass(
        &self,
        keys: PassKeys,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> + Send + '_ {
        let caller = std::panic::Location::caller();
        async move {
            if self.write_lanes.is_empty() {
                let pass = self.try_issue_semantic_pass_at(caller)?;
                return Ok(pass.of_owners(keys));
            }
            Box::pin(self.issue_lane_pass(keys, LaneUse::CommitFirst, None, caller)).await
        }
    }

    /// A pass of `keys` beside others that waits for its place until `turn` at the most. The
    /// turn bounds the wait only; the pass keeps its ordinary budget.
    pub(super) async fn issue_lane_pass_in_turn(
        &self,
        keys: PassKeys,
        turn: Instant,
        caller: Site,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let issued = self.issue_lane_pass(keys, LaneUse::CommitFirst, None, caller);
        // A pass that is not issued yet has nothing in the database: its lane and its place in
        // the group go back when it is dropped.
        tokio::time::timeout_at(turn, issued)
            .await
            .unwrap_or_else(|_| Err(lane_busy()))
    }

    /// [`Self::issue_owned_pass`] under a caller's own deadline. It waits for the holder too.
    #[track_caller]
    pub(in crate::durability) fn issue_owned_pass_by(
        &self,
        keys: PassKeys,
        usage: LaneUse,
        deadline: Instant,
    ) -> impl Future<Output = Result<IssuedSemanticPass, DurabilityError>> + Send + '_ {
        let caller = std::panic::Location::caller();
        async move {
            if self.write_lanes.is_empty() {
                let pass = self
                    .issue_ready_semantic_pass_at(caller, Some(deadline), None, None)
                    .await?;
                return Ok(pass.of_owners(keys));
            }
            Box::pin(self.issue_lane_pass(keys, usage, Some(deadline), caller)).await
        }
    }

    /// [`Self::issue_owned_pass_by`] for a caller that has the spell lane. It never waits: neither
    /// for a pass of others nor for a connection that is not open yet.
    pub(in crate::durability) async fn try_issue_owned_pass_by(
        &self,
        keys: PassKeys,
        usage: LaneUse,
        deadline: Instant,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        if self.write_lanes.is_empty() {
            return Ok(self.try_issue_semantic_pass_by(deadline)?.of_owners(keys));
        }
        let caller = std::panic::Location::caller();
        Box::pin(self.issue_lane_pass(keys, usage, Some(deadline), caller)).await
    }

    /// The pass of an action between `players`, for a caller that has the spell lane: refused at
    /// once when it cannot start, like [`Self::checkout_semantic_pass`].
    ///
    /// It has the locks of all its players before it reads a row, taken in one order. So it can
    /// lock their Character roots, equipment and PvP rows in any order: the pass that would take
    /// them the other way round, in this process or in another one, names one of them too and
    /// waits before its first row.
    #[track_caller]
    pub fn checkout_players_pass(
        &self,
        players: &[[u8; 16]],
    ) -> impl Future<Output = CheckoutResult<IssuedSemanticPass>> {
        let caller = std::panic::Location::caller();
        let keys = PassKeys::new(players.iter().copied().map(PassKey::Character));
        async move {
            if self.write_lanes.is_empty() {
                let pass = self.checkout_semantic_pass_at(caller).checkout_outcome();
                return CheckoutResult::from_outcome(match pass {
                    CheckoutOutcome::Acquired(pass) => {
                        CheckoutOutcome::Acquired(pass.of_owners(keys))
                    }
                    refused => refused,
                });
            }
            let _no_wait = holder_queue::NoHolderWait::enter();
            let pass = self.issue_lane_pass(keys, LaneUse::CommitFirst, None, caller);
            CheckoutResult::classify(Box::pin(pass).await)
        }
    }

    /// Wait until the lane that these saves use is free, and open its connection if it is closed.
    /// A save that has the spell lane waits for neither. Its place in the queue is that of a pass
    /// that runs beside others.
    pub(in crate::durability) async fn open_save_lane(
        &self,
        keys: &PassKeys,
        usage: LaneUse,
        deadline: Instant,
    ) {
        if self.write_lanes.is_empty() {
            return;
        }
        if let Ok(mut queue) = self.holder_queue.lock() {
            queue.mark_shared(holder_queue::current_owner());
        }
        let Ok((lane, _turn)) = self.take_lane(keys, usage, deadline).await else {
            return;
        };
        if let Ok(pool) = self.lane_pool(lane) {
            let _ = tokio::time::timeout_at(deadline, pool.acquire()).await;
        }
    }

    async fn issue_lane_pass(
        &self,
        keys: PassKeys,
        usage: LaneUse,
        budget: Option<Instant>,
        caller: Site,
    ) -> Result<IssuedSemanticPass, DurabilityError> {
        let _foreground = self.foreground_demand()?;
        let now = Instant::now();
        let deadline = [holder_deadline(), pass_issuance_deadline(), budget]
            .into_iter()
            .flatten()
            .fold(now + ROOT_RECOVERY_WINDOW, Instant::min);
        if budget.is_some_and(|budget| budget <= now) {
            return Err(DurabilityError::RootPassDeadlineExceeded);
        }
        let waiting = write_figures::Waiting::begin();
        loop {
            self.wait_unblocked(&keys, deadline).await?;
            let (lane, turn) = self.take_lane(&keys, usage, deadline).await?;
            let place = self.join_group(caller, deadline).await?;
            // Another pass of these owners may have been lost while this one waited.
            if self.write_lanes.blocks(&keys) {
                continue;
            }
            let pool = self.lane_pool(lane)?;
            let opened = async {
                // A save under the spell lane comes back when `open_save_lane` has opened it.
                if holder_wait_forbidden() && matches!(usage, LaneUse::Background { .. }) {
                    return pool.try_acquire().ok_or(sqlx::Error::PoolTimedOut);
                }
                pool.acquire().await
            };
            let mut holder = match tokio::time::timeout_at(deadline, opened).await {
                Ok(Ok(connection)) => connection,
                Ok(Err(sqlx::Error::PoolTimedOut)) | Err(_) => return Err(lane_busy()),
                Ok(Err(error)) => return Err(error.into()),
            };
            let pass = Arc::new(LanePass {
                lanes: Arc::clone(&self.write_lanes),
                keys: keys.clone(),
                lost: AtomicBool::new(false),
            });
            let checkout = LaneCheckout {
                pass: Arc::clone(&pass),
                pool: pool.clone(),
                number: lane.number.load(Ordering::Acquire),
                fence: Arc::clone(&self.recovery.fence),
                place,
                turn,
            };
            holder.oteryn_track_checkout(move |disposition| checkout.returned(disposition));
            let budget = PassBudget {
                pass: self.pass_deadline(),
                end: budget,
            };
            waiting.served();
            return Ok(IssuedSemanticPass {
                runtime: self.runtime.clone(),
                recovery: Arc::clone(&self.recovery),
                holder,
                deadline: budget.deadline(),
                budget,
                owner: PassOwner::new(caller, std::time::Instant::now()),
                keys: Some(keys),
                lane: Some(pass),
            });
        }
    }

    async fn wait_unblocked(
        &self,
        keys: &PassKeys,
        deadline: Instant,
    ) -> Result<(), DurabilityError> {
        loop {
            let mut changed = std::pin::pin!(self.write_lanes.changed.notified());
            changed.as_mut().enable();
            if !self.write_lanes.blocks(keys) {
                return Ok(());
            }
            if holder_wait_forbidden() || tokio::time::timeout_at(deadline, changed).await.is_err()
            {
                return Err(lane_busy());
            }
        }
    }

    /// A background save has only its home lane. A commit-first pass takes the lane of its
    /// character when that is idle, and else waits for lane 0, where no background save is.
    async fn take_lane(
        &self,
        keys: &PassKeys,
        usage: LaneUse,
        deadline: Instant,
    ) -> Result<(&Lane, OwnedSemaphorePermit), DurabilityError> {
        let lanes = &self.write_lanes.lanes;
        let home = lanes
            .get(self.write_lanes.home(keys, usage))
            .ok_or(DurabilityError::RootNotReady)?;
        if let Ok(turn) = Arc::clone(&home.turn).try_acquire_owned() {
            return Ok((home, turn));
        }
        let lane = match usage {
            LaneUse::Background { .. } => home,
            LaneUse::CommitFirst => lanes.first().ok_or(DurabilityError::RootNotReady)?,
        };
        let turn = Arc::clone(&lane.turn);
        let turn = if holder_wait_forbidden() {
            turn.try_acquire_owned().ok()
        } else {
            tokio::time::timeout_at(deadline, turn.acquire_owned())
                .await
                .ok()
                .and_then(Result::ok)
        };
        turn.map(|turn| (lane, turn)).ok_or_else(lane_busy)
    }

    async fn join_group(
        &self,
        caller: Site,
        deadline: Instant,
    ) -> Result<GroupPlace, DurabilityError> {
        let mut waiter = None;
        loop {
            let mut changed = std::pin::pin!(self.write_lanes.changed.notified());
            changed.as_mut().enable();
            match self.try_join_group(caller) {
                Ok(place) => return Ok(place),
                Err(error) if error.is_holder_unavailable() && !holder_wait_forbidden() => {}
                Err(error) => return Err(error),
            }
            let now = Instant::now();
            if now >= deadline {
                self.request_ready();
                return Err(lane_busy());
            }
            let _ = waiter.get_or_insert_with(|| self.holder_waiter_by(deadline));
            if let Ok(mut queue) = self.holder_queue.lock() {
                queue.mark_shared(holder_queue::current_owner());
            }
            let turn = self.wait_holder_turn(now, (now + HOLDER_RETURN_POLL).min(deadline));
            let live = tokio::select! {
                () = changed => true,
                live = turn => live,
            };
            if live {
                continue;
            }
            match tokio::time::timeout_at(deadline, self.await_ready()).await {
                Ok(Ok(())) | Ok(Err(DurabilityError::Database(SqlxFailureClass::Pool))) => {}
                Ok(Err(error)) if error.is_holder_unavailable() => {}
                Ok(Err(error)) => return Err(error),
                Err(_) => {
                    self.request_ready();
                    return Err(lane_busy());
                }
            }
            tokio::task::yield_now().await;
        }
    }

    fn try_join_group(&self, caller: Site) -> Result<GroupPlace, DurabilityError> {
        let lanes = &self.write_lanes;
        let place = || GroupPlace {
            lanes: Arc::clone(lanes),
            runtime: self.runtime.clone(),
        };
        let mut group = lanes
            .group
            .lock()
            .map_err(|_| DurabilityError::RootTaskFailed)?;
        let owner = holder_queue::current_owner();
        if group.passes == 0 {
            let holder = Self::legacy_checkout(self.checkout_ready_at(caller))?;
            lanes.closed.store(false, Ordering::Release);
            lanes.has_holder.store(true, Ordering::Release);
            group.holder = Some(holder);
            group.passes = 1;
            drop(group);
            lanes.changed.notify_waiters();
            return Ok(place());
        }
        // While a lost commit keeps the group open an ordinary pass cannot run anyway.
        let open =
            group.lost > 0 || (!lanes.closed.load(Ordering::Acquire) && self.group_turn(owner));
        let in_time = pass_issuance_deadline().is_none_or(|deadline| Instant::now() < deadline);
        if !open || !in_time || self.recovery.validated.load(Ordering::Acquire) == 0 {
            note_checkout_refusal();
            return Err(lane_refusal());
        }
        group.passes += 1;
        drop(group);
        if let Ok(mut queue) = self.holder_queue.lock() {
            queue.served(owner);
        }
        super::note_issued_pass();
        note_holder_use(Some(caller));
        Ok(place())
    }

    /// Whether the holder would go to this owner before every waiting ordinary pass.
    fn group_turn(&self, owner: holder_queue::OwnerKey) -> bool {
        let now = std::time::Instant::now();
        if holder_queue::is_background() {
            return self.holder_priority.background_can_attempt(now);
        }
        self.holder_priority.foreground_can_attempt(now)
            && self
                .holder_queue
                .lock()
                .is_ok_and(|queue| !queue.alone_ahead(owner, Instant::now()))
    }

    fn lane_pool(&self, lane: &Lane) -> Result<PgPool, DurabilityError> {
        let runtime = runtime_of(&self.runtime).ok_or(DurabilityError::RootNotReady)?;
        lane.pool
            .get_or_init(|| {
                let options = self
                    .pool
                    .connect_options()
                    .as_ref()
                    .clone()
                    .oteryn_wp3_resource_budget(read_pool::budget(ROOT_TOTAL_RESIDENT_BYTES));
                let (pool, maintenance) = PgPoolOptions::new()
                    .max_connections(1)
                    .min_connections(0)
                    .acquire_timeout(DB_PASS_DEADLINE)
                    .idle_timeout(HOLDER_IDLE_TIMEOUT)
                    .max_lifetime(HOLDER_MAX_LIFETIME)
                    .after_connect(slot_fence::writer(&self.recovery.fence, &lane.number))
                    .after_release(holder_recovery::idle_on_return)
                    .connect_lazy_with_oteryn_wp3_runtime(options, &runtime);
                (maintenance
                    == sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>(
                    ))
                .then(|| {
                    self.recovery.fence.register(&pool);
                    pool
                })
            })
            .clone()
            .ok_or(DurabilityError::RootNotReady)
    }
}

fn lane_refusal() -> DurabilityError {
    DurabilityError::HolderBusy(HolderBusy(()))
}

fn lane_busy() -> DurabilityError {
    note_checkout_refusal();
    lane_refusal()
}

#[cfg(test)]
mod tests {
    use super::super::WriteSettings;
    use super::*;

    fn keys(character: u8) -> PassKeys {
        PassKeys::new([PassKey::Character([character; 16])])
    }

    fn scoped(world: u8, character: u8) -> PassKeys {
        let scope = PassKey::Scope {
            kind: 1,
            world: [world; 16],
            id: [1; 16],
        };
        PassKeys::new([scope, PassKey::Character([character; 16])])
    }

    #[test]
    fn one_connection_has_no_lanes_and_several_need_the_member_lock() {
        assert!(WriteLanes::new(1).is_empty());
        assert_eq!(WriteLanes::new(3).lanes.len(), 3);
        let settings = |connections, member_lock| WriteSettings {
            connections,
            member_lock,
            ..WriteSettings::default()
        };
        assert!(WriteSettings::default().check().is_ok());
        assert!(settings(1, true).check().is_ok());
        assert!(settings(2, true).check().is_ok());
        for refused in [
            settings(0, true),
            settings(2, false),
            settings(MAX_WRITE_CONNECTIONS + 1, true),
            WriteSettings {
                runtime_threads: super::super::MAX_RUNTIME_THREADS + 1,
                ..WriteSettings::default()
            },
        ] {
            assert!(refused.check().is_err(), "{refused:?}");
        }
    }

    #[test]
    fn the_database_tasks_have_one_thread_for_each_core_up_to_four_unless_told() {
        let workers = super::super::runtime_workers;
        assert_eq!(
            [0, 1, 2, 4, 32].map(|cores| workers(0, cores)),
            [1, 1, 2, 4, 4]
        );
        assert_eq!([1, 6, 64].map(|threads| workers(threads, 2)), [1, 6, 64]);
    }

    /// A scope has a stream of save numbers for each lane that saves may use.
    #[test]
    fn every_background_lane_has_a_stream() {
        let lanes = WriteLanes::new(MAX_WRITE_CONNECTIONS).lanes.len();
        assert_eq!(crate::durability::channel_batch::SAVE_STREAMS, lanes - 1);
    }

    #[test]
    fn saves_of_a_stream_have_one_lane_and_never_the_one_of_waiting_players() {
        for connections in 2..=MAX_WRITE_CONNECTIONS {
            let lanes = WriteLanes::new(connections);
            let streams = u64::from(connections - 1);
            for world in 0..50 {
                let mut used = std::collections::BTreeSet::new();
                for stream in 0..streams {
                    let save = LaneUse::Background {
                        home: 1_000 * u64::from(world) + stream,
                    };
                    let home = lanes.home(&keys(1), save);
                    assert_ne!(home, 0);
                    assert!(home < lanes.lanes.len());
                    // Whoever is in the save, the lane is the one of its stream.
                    assert_eq!(home, lanes.home(&keys(2), save));
                    used.insert(home);
                }
                assert_eq!(
                    used.len(),
                    lanes.lanes.len() - 1,
                    "no two streams share one"
                );
                let player = lanes.home(&scoped(world, 7), LaneUse::CommitFirst);
                assert_eq!(player, lanes.home(&keys(7), LaneUse::CommitFirst));
            }
        }
    }

    #[test]
    fn a_lost_commit_blocks_only_its_owners_until_it_is_resolved() {
        let lanes = Arc::new(WriteLanes::new(2));
        let lost = |character| LanePass {
            lanes: Arc::clone(&lanes),
            keys: scoped(1, character),
            lost: AtomicBool::new(false),
        };
        let (first, second) = (lost(1), lost(2));
        assert!(lanes.settled());
        first.unsettled();
        first.unsettled();
        second.unsettled();
        assert!(!lanes.settled());
        assert!(!lanes.blocks(&keys(3)));
        assert!(lanes.blocks(&keys(1)));
        first.resolved();
        assert!(!lanes.blocks(&keys(1)));
        assert!(
            lanes.blocks(&scoped(1, 3)),
            "the other pass has the scope too"
        );
        assert!(!lanes.settled());
        second.resolved();
        second.resolved();
        assert!(!lanes.blocks(&scoped(1, 3)));
        assert!(lanes.settled());
    }
}
