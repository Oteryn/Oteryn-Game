//! Read connections beside the one write holder (stage 2 of the parallel durability design,
//! `docs/architecture/reviews/OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` chapter 4).
//!
//! A pooled read takes no lock and never decides a write: a writer proves its own facts again
//! under its own locks. With zero read connections every read runs on the write holder.

use super::{
    DB_PASS_DEADLINE, DurabilityRoot, HOLDER_IDLE_TIMEOUT, HOLDER_MAX_LIFETIME,
    ROOT_TOTAL_RESIDENT_BYTES, RootResidentLedger, Site, begin_observation_transaction,
    commit_semantic_read, holder_deadline, holder_wait_forbidden, note_checkout_refusal,
    note_holder_use, pass_issuance_deadline, slot_fence,
};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::character_authority::observe_recovery_fence;
use crate::durability::character_progression::observe_runtime_scope_fence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use sqlx::pool::PoolConnection;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Postgres, Transaction};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::Instant as TokioInstant;

/// The most read connections one root may be configured with.
pub const MAX_READ_CONNECTIONS: u32 = 32;

/// Upper bound per read connection. It equals the whole budget the accepted decision gives a
/// root with one connection, so it holds without a measurement of its own.
const READ_CONNECTION_RESIDENT_BYTES: usize = ROOT_TOTAL_RESIDENT_BYTES;

/// How long a caller with a lane or another guard waits for a read connection. A connection goes
/// back to its pool in a task of its own, and the pool opens one only when somebody asks, so the
/// next read of the same caller would otherwise find nothing. A read keeps no guard, so this
/// wait cannot block the read that it waits for.
const GUARDED_CHECKOUT_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

/// How a look waits for the write holder on a root without read connections.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HolderTurn {
    Ready,
    Short,
    Once,
}

/// The resident budget of the read connections, separate from the write holder's.
struct ReadBudget(RootResidentLedger);

impl sqlx::postgres::ResourceBudget for ReadBudget {
    fn try_reserve(&self, bytes: usize) -> Result<(), sqlx::postgres::BudgetError> {
        self.0
            .try_reserve(bytes)
            .map_err(|_| sqlx::postgres::BudgetError::Unavailable)
    }

    fn release(&self, bytes: usize) {
        self.0.release(bytes);
    }
}

/// A resident budget of its own for one pool beside the holder's.
pub(super) fn budget(limit: usize) -> Arc<dyn sqlx::postgres::ResourceBudget> {
    Arc::new(ReadBudget(RootResidentLedger::new(limit)))
}

pub(super) struct ReadPool {
    connections: u32,
    pool: OnceLock<Option<PgPool>>,
    /// The connections that monster fact reads may hold at once: all but one.
    monster_places: Semaphore,
}

impl ReadPool {
    pub(super) fn new(connections: u32) -> Self {
        let connections = connections.min(MAX_READ_CONNECTIONS);
        let monster_places = usize::try_from(connections.saturating_sub(1)).unwrap_or(0);
        Self {
            connections,
            pool: OnceLock::new(),
            monster_places: Semaphore::new(monster_places),
        }
    }

    /// Close the pool and keep a late reader from opening one that teardown missed.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) async fn close(&self) {
        if let Some(pool) = self.pool.get_or_init(|| None) {
            pool.close().await;
        }
    }
}

impl DurabilityRoot {
    /// Whether pooled reads leave the write holder free on this root.
    pub fn has_read_connections(&self) -> bool {
        self.read_pool.connections > 0
    }

    /// The pool of read connections, or `None` when this root is configured without one.
    pub(super) fn read_pool(&self) -> Result<Option<&PgPool>, DurabilityError> {
        let connections = self.read_pool.connections;
        if connections == 0 {
            return Ok(None);
        }
        let runtime = match self.runtime.handle() {
            Some(handle) => handle.clone(),
            None => {
                tokio::runtime::Handle::try_current().map_err(|_| DurabilityError::RootNotReady)?
            }
        };
        self.read_pool
            .pool
            .get_or_init(|| {
                let limit = usize::try_from(connections)
                    .ok()?
                    .checked_mul(READ_CONNECTION_RESIDENT_BYTES)?;
                let options = self
                    .pool
                    .connect_options()
                    .as_ref()
                    .clone()
                    .oteryn_wp3_resource_budget(budget(limit))
                    // A transaction opened here without a mode of its own cannot write either.
                    .options([("default_transaction_read_only", "on")]);
                let (pool, maintenance) = PgPoolOptions::new()
                    .max_connections(connections)
                    .min_connections(0)
                    .acquire_timeout(DB_PASS_DEADLINE)
                    .idle_timeout(HOLDER_IDLE_TIMEOUT)
                    .max_lifetime(HOLDER_MAX_LIFETIME)
                    .after_connect(slot_fence::member(&self.recovery.fence))
                    .connect_lazy_with_oteryn_wp3_runtime(options, &runtime);
                (maintenance
                    == sqlx::pool::oteryn_wp3_root_maintenance_task_allocation_profile::<Postgres>(
                    ))
                .then(|| {
                    self.recovery.fence.register(&pool);
                    pool
                })
            })
            .as_ref()
            .map(Some)
            .ok_or(DurabilityError::RootNotReady)
    }

    /// Whether monster fact reads have read connections beside one that stays free of them.
    fn has_monster_places(&self) -> bool {
        self.read_pool.connections > 1
    }

    /// The connections for the monster facts of every Channel: the read connections, or the
    /// receipt publisher when there are fewer than two of them. Never the write holder. A
    /// transaction on a read connection is read-only, so the facts must take no row lock. The
    /// caller first takes a [`Self::monster_facts_place`] and keeps it while it has a
    /// connection.
    pub(in crate::durability) fn monster_facts_pool(&self) -> Result<&PgPool, DurabilityError> {
        if !self.has_monster_places() {
            return self.retained_receipt_publisher_pool();
        }
        self.read_pool()?.ok_or(DurabilityError::RootNotReady)
    }

    /// Wait in arrival order for the right to one connection of [`Self::monster_facts_pool`].
    /// One read connection fewer than the pool has is given out, so a login or a player's read
    /// never waits for monsters alone. `None` on the publisher, whose one connection is its
    /// own bound.
    pub(in crate::durability) async fn monster_facts_place(
        &self,
        deadline: TokioInstant,
    ) -> Result<Option<SemaphorePermit<'_>>, DurabilityError> {
        if !self.has_monster_places() {
            return Ok(None);
        }
        tokio::time::timeout_at(deadline, self.read_pool.monster_places.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?
            .map(Some)
            .map_err(|_| DurabilityError::RootNotReady)
    }

    /// Run one advisory read on a read connection, or on the write holder when the root has no
    /// read connections. `operation` opens its own `begin_observation_transaction`; `context`
    /// is the caller's, so a failed read can still name its step.
    #[track_caller]
    pub(in crate::durability) fn run_pooled_read<'r, T, C, F>(
        &'r self,
        context: &'r mut C,
        operation: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + 'r
    where
        T: Send + 'r,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'r,
    {
        self.run_read(true, context, operation)
    }

    /// [`Self::run_pooled_read`], or the same read on the write holder when `pooled` is false:
    /// for an operation that takes row locks or writes in some of its cases.
    #[track_caller]
    pub(in crate::durability) fn run_read<'r, T, C, F>(
        &'r self,
        pooled: bool,
        context: &'r mut C,
        operation: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + 'r
    where
        T: Send + 'r,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'r,
    {
        self.run_read_at(std::panic::Location::caller(), pooled, context, operation)
    }

    /// [`Self::run_pooled_read`] for a player's look that borrows its context, so
    /// [`Self::run_look_in_turn`] cannot take it. Without read connections it gives the write
    /// holder the same short turn.
    #[track_caller]
    pub(in crate::durability) fn run_pooled_read_in_turn<'r, T, C, F>(
        &'r self,
        context: &'r mut C,
        operation: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + 'r
    where
        T: Send + 'r,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'r,
    {
        self.run_read_in_turn(true, context, operation)
    }

    /// [`Self::run_pooled_read_in_turn`], or the same read in turn on the write holder when
    /// `pooled` is false: for one statement that both a writer and a look read.
    #[track_caller]
    pub(in crate::durability) fn run_read_in_turn<'r, T, C, F>(
        &'r self,
        pooled: bool,
        context: &'r mut C,
        operation: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + 'r
    where
        T: Send + 'r,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'r,
    {
        let caller = std::panic::Location::caller();
        async move {
            if pooled && self.has_read_connections() {
                return self.run_read_at(caller, true, context, operation).await;
            }
            self.issue_in_turn_at(caller, None)
                .await?
                .run_with_context(context, operation)
                .await
        }
    }

    // It names `Send` itself: the operation is generic over the lifetime of its connection, and a
    // caller that is spawned could not prove it.
    #[allow(clippy::manual_async_fn)]
    fn run_read_at<'r, T, C, F>(
        &'r self,
        caller: Site,
        pooled: bool,
        context: &'r mut C,
        operation: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + 'r
    where
        T: Send + 'r,
        C: Send,
        F: for<'a> FnOnce(
                &'a mut PoolConnection<Postgres>,
                TokioInstant,
                &'a mut C,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>>
            + Send
            + 'r,
    {
        async move {
            let pool = if pooled { self.read_pool()? } else { None };
            let Some(pool) = pool else {
                return self
                    .try_issue_semantic_pass_at(caller)?
                    .run_with_context(context, operation)
                    .await;
            };
            let mut connection = self.checkout_read_connection(pool).await?;
            // The answer of an earlier COMMIT may have been lost while this read waited.
            self.require_settled_writes()?;
            // Its read commit is counted too, so it must not pass for an unfinished holder pass.
            note_holder_use(Some(caller));
            let deadline = self.semantic_deadline()?;
            let result =
                tokio::time::timeout_at(deadline, operation(&mut connection, deadline, context))
                    .await
                    .unwrap_or(Err(DurabilityError::RootPassDeadlineExceeded));
            if matches!(
                result,
                Err(DurabilityError::RootPassDeadlineExceeded
                    | DurabilityError::CommitOutcomeUnknown)
            ) {
                connection.close_on_drop();
            }
            result
        }
    }

    /// Answer a player's look from one snapshot under the caller's recovery fence: on a read
    /// connection, or in turn on the write holder when the root has none. `look` takes no row
    /// lock and decides no value; the write that may follow it proves its own facts again.
    #[track_caller]
    pub(in crate::durability) fn run_look<T, F>(
        &self,
        recovery: CharacterRecoveryFenceV1,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        self.run_look_at(
            std::panic::Location::caller(),
            HolderTurn::Ready,
            Some(recovery),
            look,
        )
    }

    /// [`Self::run_look`] for a caller that keeps the Channel waiting or repeats the look
    /// itself: without read connections it makes one attempt at the write holder.
    #[track_caller]
    pub(in crate::durability) fn run_look_once<T, F>(
        &self,
        recovery: CharacterRecoveryFenceV1,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        self.run_look_at(
            std::panic::Location::caller(),
            HolderTurn::Once,
            Some(recovery),
            look,
        )
    }

    /// A look for `caller`: in turn when it is `waiting`, else like [`Self::run_look_once`].
    pub(in crate::durability) fn run_picture<T, F>(
        &self,
        caller: Site,
        recovery: CharacterRecoveryFenceV1,
        waiting: bool,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        let turn = if waiting {
            HolderTurn::Ready
        } else {
            HolderTurn::Once
        };
        self.run_look_at(caller, turn, Some(recovery), look)
    }

    /// [`Self::run_look`] for a caller with its own repetitions, which gives the write holder one
    /// short turn (see [`Self::issue_semantic_pass_in_turn`]).
    #[track_caller]
    pub(in crate::durability) fn run_look_in_turn<T, F>(
        &self,
        recovery: CharacterRecoveryFenceV1,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        self.run_look_at(
            std::panic::Location::caller(),
            HolderTurn::Short,
            Some(recovery),
            look,
        )
    }

    /// [`Self::run_look_in_turn`] at rows that no Character's fence protects: public World rows, or
    /// rows of an account that the caller has authenticated.
    #[track_caller]
    pub(in crate::durability) fn run_unfenced_look<T, F>(
        &self,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        self.run_look_at(
            std::panic::Location::caller(),
            HolderTurn::Short,
            None,
            look,
        )
    }

    /// [`Self::run_unfenced_look`] for a poll that repeats itself: without read connections it
    /// makes one attempt at the write holder.
    #[track_caller]
    pub(in crate::durability) fn run_unfenced_look_once<T, F>(
        &self,
        look: F,
    ) -> impl Future<Output = Result<T, DurabilityError>> + Send + '_
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        self.run_look_at(std::panic::Location::caller(), HolderTurn::Once, None, look)
    }

    /// Whether a periodic job has something to write: `question` is one row with one BOOLEAN,
    /// asked where a look reads. A tick without work leaves the write connection alone, and the
    /// write that follows a yes proves its own facts again.
    #[track_caller]
    pub(in crate::durability) fn finds_work(
        &self,
        recovery: CharacterRecoveryFenceV1,
        question: &'static str,
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send + '_ {
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move { Ok(sqlx::query_scalar(question).fetch_one(&mut **tx).await?) })
        })
    }

    /// [`Self::finds_work`] for a job of one Channel or Instance scope, whose World is `$1` of the
    /// question. A holder that lost the scope is refused, as the write itself refuses it.
    #[track_caller]
    pub(in crate::durability) fn finds_scope_work(
        &self,
        recovery: CharacterRecoveryFenceV1,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
        question: &'static str,
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send + '_ {
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                let generation = ScopeOwnershipGeneration::new(generation)
                    .map_err(|_| DurabilityError::Unavailable)?;
                if !observe_runtime_scope_fence(tx, scope, generation, &node).await? {
                    return Err(DurabilityError::Unavailable);
                }
                Ok(sqlx::query_scalar(question)
                    .bind(scope.world_id().as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?)
            })
        })
    }

    async fn run_look_at<T, F>(
        &self,
        caller: Site,
        turn: HolderTurn,
        recovery: Option<CharacterRecoveryFenceV1>,
        look: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send + 'static,
        F: for<'t> FnOnce(
                &'t mut Transaction<'_, Postgres>,
            )
                -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
            + Send
            + 'static,
    {
        if turn != HolderTurn::Once && !self.has_read_connections() {
            let pass = if turn == HolderTurn::Short {
                self.issue_in_turn_at(caller, None).await
            } else {
                self.issue_ready_semantic_pass_at(caller, None, None, None)
                    .await
            };
            return pass?
                .run(move |connection, deadline| {
                    Box::pin(answer_look(connection, deadline, recovery, look))
                })
                .await;
        }
        let mut nothing = ();
        self.run_read_at(
            caller,
            true,
            &mut nothing,
            move |connection, deadline, ()| {
                Box::pin(answer_look(connection, deadline, recovery, look))
            },
        )
        .await
    }

    /// A read taken while the outcome of a write is unknown could show the state before a
    /// write that did commit, so it is refused until the holder is idle or replaced.
    fn require_settled_writes(&self) -> Result<(), DurabilityError> {
        if self.recovery.writes_settled() && self.write_lanes.settled() {
            return Ok(());
        }
        self.request_ready();
        note_checkout_refusal();
        Err(DurabilityError::HolderBusy(HolderBusy(())))
    }

    /// Waits in arrival order for a read connection. A caller that must not wait while it holds
    /// a lane or another guard waits [`GUARDED_CHECKOUT_WAIT`] at most.
    async fn checkout_read_connection(
        &self,
        pool: &PgPool,
    ) -> Result<PoolConnection<Postgres>, DurabilityError> {
        self.require_settled_writes()?;
        let now = TokioInstant::now();
        let deadline = [holder_deadline(), pass_issuance_deadline()]
            .into_iter()
            .flatten()
            .fold(now + DB_PASS_DEADLINE, TokioInstant::min);
        let wait_until = if holder_wait_forbidden() {
            deadline.min(now + GUARDED_CHECKOUT_WAIT)
        } else {
            deadline
        };
        let connection = if let Some(idle) = pool.try_acquire() {
            Some(idle)
        } else if wait_until <= now {
            None
        } else {
            let opened = async {
                if wait_until < deadline && pool.size() < pool.options().get_max_connections() {
                    open_read_connection(pool.clone()).await
                } else {
                    Some(pool.acquire().await)
                }
            };
            match tokio::time::timeout_at(wait_until, opened).await {
                Ok(Some(Ok(connection))) => Some(connection),
                Ok(Some(Err(sqlx::Error::PoolTimedOut)) | None) | Err(_) => None,
                Ok(Some(Err(error))) => return Err(error.into()),
            }
        };
        connection.ok_or_else(|| {
            note_checkout_refusal();
            DurabilityError::HolderBusy(HolderBusy(()))
        })
    }
}

/// Opens a connection in a task of its own: a caller that stops waiting leaves the connection
/// idle in the pool for its next read, instead of a half-open one that is thrown away.
async fn open_read_connection(
    pool: PgPool,
) -> Option<Result<PoolConnection<Postgres>, sqlx::Error>> {
    let (give, take) = tokio::sync::oneshot::channel();
    let _detached = oteryn_task_supervisor::spawn_lifecycle_supervised(
        "durability-read-open",
        None,
        async move {
            let _ = give.send(pool.acquire().await);
        },
    );
    take.await.ok()
}

pub(super) async fn answer_look<T, F>(
    connection: &mut PoolConnection<Postgres>,
    deadline: TokioInstant,
    recovery: Option<CharacterRecoveryFenceV1>,
    look: F,
) -> Result<T, DurabilityError>
where
    T: Send + 'static,
    F: for<'t> FnOnce(
            &'t mut Transaction<'_, Postgres>,
        )
            -> Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>
        + Send
        + 'static,
{
    let mut tx = begin_observation_transaction(connection, deadline).await?;
    if let Some(recovery) = &recovery {
        observe_recovery_fence(&mut tx, recovery).await?;
    }
    let answer = look(&mut tx).await?;
    commit_semantic_read(tx, deadline).await?;
    Ok(answer)
}
