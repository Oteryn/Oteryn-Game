use super::slot_fence::SlotFence;
use super::write_lanes::LanePass;
use super::{HolderOwner, HolderQueue, ROOT_RECOVERY_WINDOW};
use crate::durability::{DurabilityError, SchemaCompatibility, schema};
use sqlx::PgPool;
use sqlx::pool::PoolConnectionReturnDisposition;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant as TokioInstant;

// Reserved namespace in PostgreSQL’s two-integer advisory key space.
const FENCE_NAMESPACE: i32 = 0x4f54_4852;

pub(super) struct HolderRecovery {
    pub(super) started: AtomicBool,
    pub(super) requested: AtomicBool,
    pub(super) validated: AtomicU64,
    /// The checkout that has the holder, and the one whose write outcome is not known yet.
    checkout: AtomicU64,
    unsettled: AtomicU64,
    pub(super) readiness: Arc<Notify>,
    pub(super) wake: Arc<Notify>,
    pub(super) incompatible: StdMutex<Option<SchemaCompatibility>>,
    pub(super) fence: Arc<SlotFence>,
    /// What the worker did last to get a new holder, an index of [`RECOVERY_STEPS`].
    step: AtomicUsize,
}

/// How far the worker got with a new holder, for the line of a pass that waits for it.
const RECOVERY_STEPS: [&str; 4] = [
    "recovering_connect",
    // The lost holder's server process, or another node, still has the slot lock.
    "recovering_slot_taken",
    "recovering_check",
    // The slot lock is free, but another connection of the process that had it is still open.
    "recovering_slot_members",
];

impl HolderRecovery {
    pub(super) fn new(fence: SlotFence) -> Self {
        Self {
            started: AtomicBool::new(false),
            requested: AtomicBool::new(false),
            validated: AtomicU64::new(0),
            checkout: AtomicU64::new(0),
            unsettled: AtomicU64::new(0),
            readiness: Arc::default(),
            wake: Arc::default(),
            incompatible: StdMutex::new(None),
            fence: Arc::new(fence),
            step: AtomicUsize::new(0),
        }
    }

    pub(super) fn step(&self) -> &'static str {
        RECOVERY_STEPS
            .get(self.step.load(Ordering::Relaxed))
            .copied()
            .unwrap_or("recovering")
    }

    /// Zero means "none" in both fields, so a checkout id is stored one higher.
    pub(super) fn checked_out(&self, id: u64) {
        self.checkout.store(id.wrapping_add(1), Ordering::Release);
    }

    /// The holder of checkout `id` came back idle, so its transaction has ended.
    pub(super) fn settle_writes(&self, id: u64) {
        let _ = self.unsettled.compare_exchange(
            id.wrapping_add(1),
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// No write of this node has an unknown outcome: the holder is established and no pass
    /// ended without the answer of the server.
    pub(super) fn writes_settled(&self) -> bool {
        self.validated.load(Ordering::Acquire) != 0 && self.unsettled.load(Ordering::Acquire) == 0
    }

    pub(super) fn returned(
        &self,
        generation: u64,
        disposition: PoolConnectionReturnDisposition,
        pool: &PgPool,
    ) {
        if disposition == PoolConnectionReturnDisposition::RetiredClosed || pool.size() == 0 {
            // A later generation may already have won the fence and returned.
            let _ =
                self.validated
                    .compare_exchange(generation, 0, Ordering::AcqRel, Ordering::Acquire);
            self.wake.notify_one();
        } else if disposition == PoolConnectionReturnDisposition::ReturnedToIdle
            && pool.num_idle() > 0
        {
            self.requested.store(false, Ordering::Release);
        }
        self.readiness.notify_waiters();
    }

    pub(super) fn allocation_profile() -> tokio::runtime::OterynWp3TaskAllocationProfile {
        tokio::runtime::oteryn_wp3_multithread_task_allocation_profile(&Self::run(None))
    }

    pub(super) async fn run(worker: Option<RecoveryWorker>) {
        let Some(RecoveryWorker {
            recovery,
            pool,
            queue,
            owner,
        }) = worker
        else {
            return;
        };
        let mut generation = 0_u64;
        let mut delay = Duration::from_millis(25);
        while let Some(state) = recovery.upgrade() {
            if pool.is_closed() {
                break;
            }
            let wake = Arc::clone(&state.wake);
            if pool.size() == 0 {
                // Serialize invalidation with the generation read and try_acquire
                // on foreground checkout. No owner lock spans the connection attempt.
                if let Ok(_checkout) = owner.lock() {
                    state.validated.store(0, Ordering::Release);
                } else {
                    break;
                }
                let result = state.establish(&pool).await;
                if let Ok(mut incompatible) = state.incompatible.lock() {
                    *incompatible = match &result {
                        Err(DurabilityError::SchemaIncompatible(schema)) => Some(*schema),
                        _ => None,
                    };
                }
                if result.is_ok() {
                    generation = generation.wrapping_add(1).max(1);
                    state.requested.store(false, Ordering::Release);
                    // The slot fence was free, so the old server process and its transaction
                    // have ended.
                    state.unsettled.store(0, Ordering::Release);
                    state.validated.store(generation, Ordering::Release);
                    state.step.store(0, Ordering::Relaxed);
                    state.readiness.notify_waiters();
                    if let Ok(mut queue) = queue.lock() {
                        queue.returned(TokioInstant::now());
                    }
                    eprintln!("DURABILITY_ROOT_REESTABLISHED");
                    delay = Duration::from_millis(25);
                    continue;
                }
                state.readiness.notify_waiters();
                // A failed or fenced candidate never consumes empty-pool demand.
                drop(state);
                tokio::select! {
                    () = pool.close_event() => break,
                    () = tokio::time::sleep(delay) => {}
                }
                delay = (delay * 2).min(Duration::from_millis(250));
                continue;
            }

            // An idle holder is not probed: a probe takes the holder out of the pool and
            // refuses a no-wait pass that resumes with it. A lost holder is retired on its
            // next use or return, which wakes this worker.
            drop(state);
            tokio::select! {
                () = pool.close_event() => break,
                () = wake.notified() => {},
            }
        }
    }

    async fn establish(&self, pool: &PgPool) -> Result<(), DurabilityError> {
        let fence = &self.fence;
        let deadline = TokioInstant::now() + ROOT_RECOVERY_WINDOW;
        let mut holder = pool.acquire().await?;
        holder.close_on_drop();
        let configured = tokio::time::timeout_at(deadline, async {
            configure_session(&mut holder).await?;
            let fenced: bool = sqlx::query_scalar("SELECT pg_catalog.pg_try_advisory_lock($1, $2)")
                .bind(FENCE_NAMESPACE)
                .bind(fence.slot())
                .fetch_one(&mut *holder)
                .await?;
            if !fenced {
                // Another process has the slot, or the lost holder still ends. Neither may wait
                // for the members of this process.
                self.step.store(1, Ordering::Relaxed);
                fence.retire_idle_members();
                return Err(DurabilityError::RootNotReady);
            }
            // Keep what stopped the last attempt: a start that gives up now says it.
            self.step.fetch_max(2, Ordering::Relaxed);
            let compatibility = schema::inspect_connection(&mut holder).await?;
            if compatibility != SchemaCompatibility::Compatible {
                return Err(DurabilityError::SchemaIncompatible(compatibility));
            }
            if !fence.claim(&mut holder).await? {
                self.step.store(3, Ordering::Relaxed);
                return Err(DurabilityError::RootNotReady);
            }
            Ok(())
        })
        .await
        .unwrap_or(Err(DurabilityError::RootNotReady));
        if let Err(error) = configured {
            drop(holder.detach());
            return Err(error);
        }
        match holder
            .return_to_pool_observed_until(deadline.into_std())
            .await
        {
            PoolConnectionReturnDisposition::ReturnedToIdle => Ok(()),
            _ => Err(DurabilityError::RootNotReady),
        }
    }
}

/// Marks the running pass's writes as unsettled unless its outcome is known.
pub(super) struct UnsettledWrites {
    recovery: Option<Arc<HolderRecovery>>,
    lane: Option<Arc<LanePass>>,
}

impl UnsettledWrites {
    pub(super) fn new(recovery: &Arc<HolderRecovery>) -> Self {
        Self {
            recovery: Some(Arc::clone(recovery)),
            lane: None,
        }
    }

    /// The pass of a write lane: only its own owners wait for the outcome.
    pub(super) fn lane(pass: &Arc<LanePass>) -> Self {
        Self {
            recovery: None,
            lane: Some(Arc::clone(pass)),
        }
    }

    pub(super) fn settled(mut self) {
        self.recovery = None;
        self.lane = None;
    }
}

impl Drop for UnsettledWrites {
    fn drop(&mut self) {
        if let Some(pass) = &self.lane {
            pass.unsettled();
        }
        if let Some(recovery) = &self.recovery {
            recovery
                .unsettled
                .store(recovery.checkout.load(Ordering::Acquire), Ordering::Release);
        }
    }
}

impl Drop for HolderRecovery {
    fn drop(&mut self) {
        self.wake.notify_one();
    }
}

pub(super) struct RecoveryWorker {
    pub(super) recovery: Weak<HolderRecovery>,
    pub(super) pool: PgPool,
    pub(super) queue: Arc<StdMutex<HolderQueue>>,
    pub(super) owner: Arc<StdMutex<Option<HolderOwner>>>,
}

/// How the server notices a lost client. Every connection that writes or holds a lock of the slot
/// needs them, or a new owner waits for it much longer.
macro_rules! keepalive_settings {
    () => {
        "SET tcp_keepalives_idle = 10;
         SET tcp_keepalives_interval = 5;
         SET tcp_keepalives_count = 4;
         SET tcp_user_timeout = '30s';"
    };
}
pub(super) const KEEPALIVE_SETTINGS: &str = keepalive_settings!();

pub(super) async fn configure_session(
    connection: &mut sqlx::PgConnection,
) -> Result<(), DurabilityError> {
    // A lost client releases the fence within about 30 s by TCP keepalive while idle and by
    // tcp_user_timeout while sent data is unacknowledged, not by an idle-session limit: a busy
    // runtime can leave the holder idle without the node being gone. An inherited
    // idle_session_timeout is cleared for the same reason. No session transaction_timeout:
    // begin_transaction would keep it as a caller bound and end a longer boot pass early.
    sqlx::raw_sql(concat!(
        "SET client_connection_check_interval = 0;
         SET lock_timeout = '2s';
         SET statement_timeout = '2s';
         SET transaction_timeout = 0;
         SET idle_in_transaction_session_timeout = '2s';
         SET idle_session_timeout = 0;",
        keepalive_settings!()
    ))
    .execute(&mut *connection)
    .await?;
    // A prepared transaction could retain durability locks after the session fence clears.
    let prepared: i32 =
        sqlx::query_scalar("SELECT pg_catalog.current_setting('max_prepared_transactions')::int")
            .fetch_one(connection)
            .await?;
    if prepared != 0 {
        return Err(DurabilityError::InvalidConfiguration);
    }
    Ok(())
}

pub(super) fn idle_on_return(
    connection: &mut sqlx::PgConnection,
    _: sqlx::pool::PoolConnectionMetadata,
) -> Pin<Box<dyn Future<Output = Result<bool, sqlx::Error>> + Send + '_>> {
    Box::pin(async move {
        sqlx::Connection::ping(connection).await?;
        Ok(connection.oteryn_is_idle())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stop_from_an_unknown_write_until_its_checkout_ends() {
        let recovery = Arc::new(HolderRecovery::new(SlotFence::new(0, false)));
        assert!(!recovery.writes_settled(), "no holder yet");
        recovery.validated.store(1, Ordering::Release);
        assert!(recovery.writes_settled());

        // Checkout zero is a real one: the first pass of a root has it.
        recovery.checked_out(0);
        UnsettledWrites::new(&recovery).settled();
        assert!(recovery.writes_settled(), "a known outcome blocks nothing");

        drop(UnsettledWrites::new(&recovery));
        assert!(!recovery.writes_settled());
        recovery.settle_writes(1);
        assert!(
            !recovery.writes_settled(),
            "another checkout settles nothing"
        );
        recovery.settle_writes(0);
        assert!(recovery.writes_settled());
    }
}
