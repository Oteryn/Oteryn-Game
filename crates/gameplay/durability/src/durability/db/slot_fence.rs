//! The member lock and the epoch of a holder slot (stage 4b of the parallel durability design,
//! `docs/architecture/reviews/OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` 5.8).
//!
//! The holder's connection has the slot lock alone. Every other connection of this process holds
//! the member lock of the slot, shared, from its first statement until its server process ends. A
//! new owner needs that lock alone for a moment, so it starts only after all of them have ended,
//! and then raises the epoch. An old process that connects again reads an epoch above its own.
//!
//! No probe watches an idle holder. A lost one is found at its next use, and until then nothing
//! is unsafe: no new owner can start while a member of this process is connected.
//!
//! A process without the member lock, which one write connection may be, has only the slot lock.
//! It takes the member lock alone for a moment too when it starts, so it does not start beside
//! the members of another process, and raises the epoch that a member may have stored. A binary
//! from before the member lock knows neither, but it does not start either: it serves only its
//! own schema, and the one with the epochs is newer.
use super::holder_recovery::{KEEPALIVE_SETTINGS, configure_session};
use crate::durability::DurabilityError;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool, Postgres};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, Weak};

const MEMBER_NAMESPACE: i32 = 0x4f54_484d;
const CONNECTION_NAMESPACE: i32 = 0x4f54_4843;

pub(super) struct SlotFence {
    slot: i32,
    member_lock: bool,
    /// The epoch this process raised; zero before its first holder.
    epoch: AtomicI64,
    /// Another process has raised the epoch since, so every connection of the old one has ended.
    superseded: AtomicBool,
    /// The slot is not this process's now, so another owner may wait for its members to end.
    leaving: AtomicBool,
    /// The pools whose idle connections have to go before another owner can start.
    members: Mutex<Vec<PgPool>>,
}

impl SlotFence {
    pub(super) fn new(slot: i32, member_lock: bool) -> Self {
        Self {
            slot,
            member_lock,
            epoch: AtomicI64::new(0),
            superseded: AtomicBool::new(false),
            leaving: AtomicBool::new(false),
            members: Mutex::default(),
        }
    }

    pub(super) const fn slot(&self) -> i32 {
        self.slot
    }

    pub(super) fn superseded(&self) -> bool {
        self.superseded.load(Ordering::Acquire)
    }

    /// Make the slot this process's own, on the connection that has just got the slot lock.
    /// `false` while a connection of the process that had it before is still open.
    pub(super) async fn claim(&self, holder: &mut PgConnection) -> Result<bool, DurabilityError> {
        if !self.member_lock {
            if !self.alone(holder).await? {
                return Ok(false);
            }
            // The offline executor calls its own functions only and may write no table of the
            // nodes, so it raises nothing: its slot is no slot of a node.
            let raises: bool = sqlx::query_scalar(
                "SELECT pg_catalog.has_table_privilege('game_writer_slot_epochs', 'UPDATE')",
            )
            .fetch_one(&mut *holder)
            .await?;
            if raises {
                // Without a row no process with members has had the slot.
                sqlx::query("UPDATE game_writer_slot_epochs SET epoch = epoch + 1 WHERE slot = $1")
                    .bind(self.slot)
                    .execute(&mut *holder)
                    .await?;
            }
            self.not_alone(holder).await?;
            return Ok(true);
        }
        self.leaving.store(false, Ordering::Release);
        let known = self.epoch.load(Ordering::Acquire);
        if known != 0 {
            // Only the holder was lost: the members of this process may go on writing.
            if !self.share(holder).await? {
                return Err(DurabilityError::RootNotReady);
            }
            if self.stored(holder).await? == Some(known) {
                return Ok(true);
            }
            sqlx::query("SELECT pg_catalog.pg_advisory_unlock_shared($1, $2)")
                .bind(MEMBER_NAMESPACE)
                .bind(self.slot)
                .execute(&mut *holder)
                .await?;
        }
        if !self.alone(holder).await? {
            return Ok(false);
        }
        let epoch: i64 = sqlx::query_scalar(
            "INSERT INTO game_writer_slot_epochs AS slots (slot, epoch) VALUES ($1, 1) \
             ON CONFLICT (slot) DO UPDATE SET epoch = slots.epoch + 1 RETURNING epoch",
        )
        .bind(self.slot)
        .fetch_one(&mut *holder)
        .await?;
        if !self.share(holder).await? {
            return Err(DurabilityError::RootNotReady);
        }
        // Before the unlock: a member that can join reads the epoch that is stored now.
        self.epoch.store(epoch, Ordering::Release);
        self.superseded.store(false, Ordering::Release);
        self.not_alone(holder).await?;
        Ok(true)
    }

    async fn alone(&self, holder: &mut PgConnection) -> Result<bool, DurabilityError> {
        Ok(
            sqlx::query_scalar("SELECT pg_catalog.pg_try_advisory_lock($1, $2)")
                .bind(MEMBER_NAMESPACE)
                .bind(self.slot)
                .fetch_one(holder)
                .await?,
        )
    }

    async fn not_alone(&self, holder: &mut PgConnection) -> Result<(), DurabilityError> {
        sqlx::query("SELECT pg_catalog.pg_advisory_unlock($1, $2)")
            .bind(MEMBER_NAMESPACE)
            .bind(self.slot)
            .execute(holder)
            .await?;
        Ok(())
    }

    async fn share(&self, connection: &mut PgConnection) -> Result<bool, DurabilityError> {
        Ok(
            sqlx::query_scalar("SELECT pg_catalog.pg_try_advisory_lock_shared($1, $2)")
                .bind(MEMBER_NAMESPACE)
                .bind(self.slot)
                .fetch_one(connection)
                .await?,
        )
    }

    async fn stored(&self, connection: &mut PgConnection) -> Result<Option<i64>, DurabilityError> {
        Ok(
            sqlx::query_scalar("SELECT epoch FROM game_writer_slot_epochs WHERE slot = $1")
                .bind(self.slot)
                .fetch_optional(connection)
                .await?,
        )
    }

    /// The first statements of a new member connection. The epoch is read after the lock, in its
    /// own statement: from then on no new owner can raise it.
    async fn join(&self, connection: &mut PgConnection) -> Result<(), DurabilityError> {
        let known = self.epoch.load(Ordering::Acquire);
        if known == 0 || !self.share(connection).await? {
            return Err(DurabilityError::RootNotReady);
        }
        let stored = self.stored(connection).await?;
        if stored == Some(known) {
            return Ok(());
        }
        // The holder may have raised it for this process since the first line.
        if self.epoch.load(Ordering::Acquire) == known {
            self.superseded.store(true, Ordering::Release);
        }
        Err(DurabilityError::RootNotReady)
    }

    /// Close the idle members, so that the owner this process waits for can start. The busy ones
    /// end within the deadline of their pass and are idle at a later call.
    pub(super) fn retire_idle_members(&self) {
        self.leaving.store(true, Ordering::Release);
        let Ok(members) = self.members.lock() else {
            return;
        };
        for pool in members.iter() {
            while let Some(connection) = pool.try_acquire() {
                drop(connection.detach());
            }
        }
    }

    pub(super) fn register(&self, pool: &PgPool) {
        if self.member_lock
            && let Ok(mut members) = self.members.lock()
        {
            members.push(pool.clone());
        }
    }
}

/// The member lock for the connections that a node keeps beside its root and that write: the
/// chat relay, the analytics spool and the recovery locator. A root without the member lock,
/// which every root with one write connection may be, gives an empty one, and that does nothing.
#[derive(Clone, Default)]
pub struct SlotMember(Option<Weak<SlotFence>>);

impl SlotMember {
    pub(super) fn of(fence: &Arc<SlotFence>) -> Self {
        Self(fence.member_lock.then(|| Arc::downgrade(fence)))
    }

    /// The first statements of a new connection. Until they succeed it must write nothing.
    pub async fn join(&self, connection: &mut PgConnection) -> Result<(), sqlx::Error> {
        let Some(fence) = &self.0 else {
            return Ok(());
        };
        let fence = current(fence)?;
        if fence.leaving.load(Ordering::Acquire) {
            return Err(refused(&DurabilityError::RootNotReady));
        }
        sqlx::raw_sql(KEEPALIVE_SETTINGS)
            .execute(&mut *connection)
            .await?;
        fence
            .join(connection)
            .await
            .map_err(|error| refused(&error))
    }

    /// The idle connections of `pool` end when another owner may wait for the slot.
    pub fn register(&self, pool: &PgPool) {
        if let Some(fence) = self.0.as_ref().and_then(Weak::upgrade) {
            fence.register(pool);
        }
    }

    /// A connection that never becomes idle asks this from time to time and ends by itself.
    pub fn must_end(&self) -> bool {
        self.0.as_ref().is_some_and(|fence| {
            fence
                .upgrade()
                .is_none_or(|fence| fence.leaving.load(Ordering::Acquire) || fence.superseded())
        })
    }

    /// A pool whose connections all join first.
    pub fn pool(&self, settings: PgPoolOptions, connect: PgConnectOptions) -> PgPool {
        if self.0.is_none() {
            return settings.connect_lazy_with(connect);
        }
        let member = self.clone();
        let pool = settings
            .after_connect(move |connection, _| {
                let member = member.clone();
                Box::pin(async move { member.join(connection).await })
            })
            .connect_lazy_with(connect);
        self.register(&pool);
        pool
    }
}

type Connected<'c> = Pin<Box<dyn Future<Output = Result<(), sqlx::Error>> + Send + 'c>>;

/// The pool belongs to the fence, so its callback must not keep the fence alive.
fn current(fence: &Weak<SlotFence>) -> Result<Arc<SlotFence>, sqlx::Error> {
    fence
        .upgrade()
        .ok_or_else(|| refused(&DurabilityError::RootNotReady))
}

fn refused(error: &DurabilityError) -> sqlx::Error {
    sqlx::Error::Protocol(format!("member connection refused: {error}"))
}

/// What a read or publisher connection does first: the member lock, when this root uses it.
pub(super) fn member(
    fence: &Arc<SlotFence>,
) -> impl for<'c> Fn(&'c mut PgConnection, sqlx::pool::PoolConnectionMetadata) -> Connected<'c>
+ Send
+ Sync
+ 'static {
    let used = fence.member_lock;
    let fence = Arc::downgrade(fence);
    move |connection, _| {
        let fence = current(&fence);
        Box::pin(async move {
            if !used {
                return Ok(());
            }
            let fence = fence?;
            sqlx::raw_sql(KEEPALIVE_SETTINGS)
                .execute(&mut *connection)
                .await?;
            fence
                .join(connection)
                .await
                .map_err(|error| refused(&error))
        })
    }
}

/// What a write connection does first: the settings of the holder, the member lock, and the lock
/// of its own number, which it stores in `number`.
pub(super) fn writer(
    fence: &Arc<SlotFence>,
    number: &Arc<std::sync::atomic::AtomicI32>,
) -> impl for<'c> Fn(&'c mut PgConnection, sqlx::pool::PoolConnectionMetadata) -> Connected<'c>
+ Send
+ Sync
+ 'static {
    let fence = Arc::downgrade(fence);
    let number = Arc::clone(number);
    move |connection, _| {
        let fence = current(&fence);
        let number = Arc::clone(&number);
        Box::pin(async move {
            let fence = fence?;
            configure_session(connection)
                .await
                .map_err(|error| refused(&error))?;
            fence
                .join(connection)
                .await
                .map_err(|error| refused(&error))?;
            let own: i32 =
                sqlx::query_scalar("SELECT nextval('game_writer_connection_number')::integer")
                    .fetch_one(&mut *connection)
                    .await?;
            sqlx::query("SELECT pg_catalog.pg_advisory_lock($1, $2)")
                .bind(CONNECTION_NAMESPACE)
                .bind(own)
                .execute(&mut *connection)
                .await?;
            number.store(own, Ordering::Release);
            Ok(())
        })
    }
}

/// Whether the server process of write connection `number` has ended, and with it a transaction
/// whose COMMIT got no answer.
pub(super) async fn writer_ended<'e, E>(executor: E, number: i32) -> Result<bool, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    // The lock ends with this statement: a lost number is asked for once and never used again.
    sqlx::query_scalar("SELECT pg_catalog.pg_try_advisory_xact_lock($1, $2)")
        .bind(CONNECTION_NAMESPACE)
        .bind(number)
        .fetch_one(executor)
        .await
}
