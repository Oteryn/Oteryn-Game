use super::{HolderOwner, HolderPriority, HolderQueue, ROOT_RECOVERY_WINDOW, Turn, holder_queue};
use crate::durability::{DurabilityError, SchemaCompatibility, schema};
use sqlx::PgPool;
use sqlx::pool::PoolConnectionReturnDisposition;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::time::Instant as TokioInstant;

// Reserved namespace in PostgreSQL’s two-integer advisory key space.
const FENCE_NAMESPACE: i32 = 0x4f54_4852;
const PROBE_INTERVAL: Duration = Duration::from_secs(5);
const PROBE_BUDGET: Duration = Duration::from_millis(250);

pub(super) struct HolderRecovery {
    pub(super) started: AtomicBool,
    pub(super) requested: AtomicBool,
    pub(super) validated: AtomicU64,
    pub(super) readiness: Arc<Notify>,
    pub(super) wake: Arc<Notify>,
    pub(super) incompatible: StdMutex<Option<SchemaCompatibility>>,
    slot: i32,
}

impl HolderRecovery {
    pub(super) fn new(slot: i32) -> Self {
        Self {
            started: AtomicBool::new(false),
            requested: AtomicBool::new(false),
            validated: AtomicU64::new(0),
            readiness: Arc::default(),
            wake: Arc::default(),
            incompatible: StdMutex::new(None),
            slot,
        }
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
            priority,
            owner,
        }) = worker
        else {
            return;
        };
        let mut generation = 0_u64;
        let mut delay = Duration::from_millis(25);
        let mut probe_at = TokioInstant::now() + PROBE_INTERVAL;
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
                let result = Self::establish(&pool, state.slot).await;
                if let Ok(mut incompatible) = state.incompatible.lock() {
                    *incompatible = match &result {
                        Err(DurabilityError::SchemaIncompatible(schema)) => Some(*schema),
                        _ => None,
                    };
                }
                if result.is_ok() {
                    generation = generation.wrapping_add(1).max(1);
                    state.requested.store(false, Ordering::Release);
                    state.validated.store(generation, Ordering::Release);
                    state.readiness.notify_waiters();
                    if let Ok(queue) = queue.lock() {
                        queue.wake_oldest(TokioInstant::now());
                    }
                    eprintln!("DURABILITY_ROOT_REESTABLISHED");
                    probe_at = TokioInstant::now() + PROBE_INTERVAL;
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

            if TokioInstant::now() >= probe_at {
                // Respect FIFO reservations and foreground/background priority.
                // Take only an already-idle holder, without queueing in SQLx.
                let probe = queue.lock().ok().and_then(|queue| {
                    if queue.turn(holder_queue::current_owner(), TokioInstant::now()) != Turn::Free
                    {
                        return None;
                    }
                    priority.idle_probe(Instant::now(), || {
                        let current = owner.lock().ok()?;
                        current.is_none().then(|| pool.try_acquire()).flatten()
                    })
                });
                if let Some(mut probe) = probe {
                    let disposition = probe
                        .return_to_pool_observed_until(Instant::now() + PROBE_BUDGET)
                        .await;
                    state.returned(generation, disposition, &pool);
                    if let Ok(queue) = queue.lock() {
                        queue.wake_oldest(TokioInstant::now());
                    }
                    if disposition != PoolConnectionReturnDisposition::ReturnedToIdle {
                        continue;
                    }
                }
                probe_at = TokioInstant::now() + PROBE_INTERVAL;
            }
            drop(state);
            tokio::select! {
                () = pool.close_event() => break,
                () = wake.notified() => {},
                () = tokio::time::sleep_until(probe_at) => {},
            }
        }
    }

    async fn establish(pool: &PgPool, slot: i32) -> Result<(), DurabilityError> {
        let deadline = TokioInstant::now() + ROOT_RECOVERY_WINDOW;
        let mut holder = pool.acquire().await?;
        holder.close_on_drop();
        let configured = tokio::time::timeout_at(deadline, async {
            configure_session(&mut holder).await?;
            let fenced: bool = sqlx::query_scalar("SELECT pg_catalog.pg_try_advisory_lock($1, $2)")
                .bind(FENCE_NAMESPACE)
                .bind(slot)
                .fetch_one(&mut *holder)
                .await?;
            if !fenced {
                return Err(DurabilityError::RootNotReady);
            }
            let compatibility = schema::inspect_connection(&mut holder).await?;
            if compatibility != SchemaCompatibility::Compatible {
                return Err(DurabilityError::SchemaIncompatible(compatibility));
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

impl Drop for HolderRecovery {
    fn drop(&mut self) {
        self.wake.notify_one();
    }
}

pub(super) struct RecoveryWorker {
    pub(super) recovery: Weak<HolderRecovery>,
    pub(super) pool: PgPool,
    pub(super) queue: Arc<StdMutex<HolderQueue>>,
    pub(super) priority: Arc<HolderPriority>,
    pub(super) owner: Arc<StdMutex<Option<HolderOwner>>>,
}

async fn configure_session(connection: &mut sqlx::PgConnection) -> Result<(), DurabilityError> {
    // A lost client releases the fence within about 30 s by TCP keepalive while idle and by
    // tcp_user_timeout while sent data is unacknowledged, not by an idle-session limit: a busy
    // runtime can leave the holder idle without the node being gone. An inherited
    // idle_session_timeout is cleared for the same reason.
    sqlx::raw_sql(
        "SET client_connection_check_interval = 0;
         SET lock_timeout = '2s';
         SET statement_timeout = '2s';
         SET transaction_timeout = '2s';
         SET idle_in_transaction_session_timeout = '2s';
         SET tcp_keepalives_idle = 10;
         SET tcp_keepalives_interval = 5;
         SET tcp_keepalives_count = 4;
         SET tcp_user_timeout = '30s';
         SET idle_session_timeout = 0;",
    )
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
