use std::fmt::{self, Debug, Formatter};
use std::future::{self, Future};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::sync::AsyncSemaphoreReleaser;

use crate::connection::Connection;
use crate::database::Database;
use crate::error::Error;

use super::inner::{DecrementSizeGuard, PoolInner, is_beyond_max_lifetime};
use crate::pool::options::PoolConnectionMetadata;

const CLOSE_ON_DROP_TIMEOUT: Duration = Duration::from_secs(5);

fn redacted_release_failure_class(error: &Error) -> &'static str {
    match error {
        Error::Database(_) => "database",
        Error::Io(_) => "transport",
        Error::Tls(_) => "tls",
        Error::Protocol(_) => "protocol",
        Error::PoolTimedOut | Error::PoolClosed => "pool",
        _ => "other",
    }
}

type CheckoutReport = Box<dyn FnOnce(PoolConnectionReturnDisposition) + Send + Sync>;

/// A connection managed by a [`Pool`][crate::pool::Pool].
///
/// Will be returned to the pool on-drop.
pub struct PoolConnection<DB: Database> {
    live: Option<Live<DB>>,
    close_on_drop: bool,
    checkout_guard: Option<CheckoutReport>,
    pub(crate) pool: Arc<PoolInner<DB>>,
}

/// Terminal evidence observed while explicitly returning a checked-out connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolConnectionReturnDisposition {
    /// The exact checked-out connection passed the release checks and became idle.
    ReturnedToIdle,
    /// The exact checked-out connection was closed or hard-closed instead of being reused.
    RetiredClosed,
    /// This handle no longer owned a live connection, so no terminal evidence was produced.
    NoEvidence,
}

pub(super) struct Live<DB: Database> {
    pub(super) raw: DB::Connection,
    pub(super) created_at: Instant,
}

pub(super) struct Idle<DB: Database> {
    pub(super) live: Live<DB>,
    pub(super) idle_since: Instant,
}

/// RAII wrapper for connections being handled by functions that may drop them
pub(super) struct Floating<DB: Database, C> {
    pub(super) inner: C,
    pub(super) guard: DecrementSizeGuard<DB>,
}

const EXPECT_MSG: &str = "BUG: inner connection already taken!";

impl<DB: Database> Debug for PoolConnection<DB> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        // TODO: Show the type name of the connection ?
        f.debug_struct("PoolConnection").finish()
    }
}

impl<DB: Database> Deref for PoolConnection<DB> {
    type Target = DB::Connection;

    fn deref(&self) -> &Self::Target {
        &self.live.as_ref().expect(EXPECT_MSG).raw
    }
}

impl<DB: Database> DerefMut for PoolConnection<DB> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.live.as_mut().expect(EXPECT_MSG).raw
    }
}

impl<DB: Database> AsRef<DB::Connection> for PoolConnection<DB> {
    fn as_ref(&self) -> &DB::Connection {
        self
    }
}

impl<DB: Database> AsMut<DB::Connection> for PoolConnection<DB> {
    fn as_mut(&mut self) -> &mut DB::Connection {
        self
    }
}

impl<DB: Database> PoolConnection<DB> {
    /// Keep application checkout ownership alive through pool cleanup, including
    /// cleanup executed by a cancelled caller's drop path.
    ///
    /// Upstream SQLx 0.9 has no per-connection attachment that lives through the
    /// return-to-pool or close-on-drop cleanup future. Pool hooks have no caller
    /// identity and cannot observe cancellation of the caller that drops a checkout.
    /// Propose a generic PoolConnection attachment API upstream, then remove this
    /// hook when that API is available.
    #[doc(hidden)]
    pub fn oteryn_track_checkout(
        &mut self,
        report: impl FnOnce(PoolConnectionReturnDisposition) + Send + Sync + 'static,
    ) {
        self.checkout_guard = Some(Box::new(report));
    }

    /// Close this connection, allowing the pool to open a replacement.
    ///
    /// Equivalent to calling [`.detach()`] then [`.close()`], but the connection permit is retained
    /// for the duration so that the pool may not exceed `max_connections`.
    ///
    /// [`.detach()`]: PoolConnection::detach
    /// [`.close()`]: Connection::close
    pub async fn close(mut self) -> Result<(), Error> {
        let checkout = self.checkout_guard.take();
        let floating = self.take_live().float(self.pool.clone());
        let result = floating.inner.raw.close().await;
        drop(floating.guard);
        if let Some(report) = checkout {
            report(PoolConnectionReturnDisposition::RetiredClosed);
        }
        result
    }

    /// Close this connection on-drop, instead of returning it to the pool.
    ///
    /// May be used in cases where waiting for the [`.close()`][Self::close] call
    /// to complete is unacceptable, but you still want the connection to be closed gracefully
    /// so that the server can clean up resources.
    #[inline(always)]
    pub fn close_on_drop(&mut self) {
        self.close_on_drop = true;
    }

    /// Detach this connection from the pool, allowing it to open a replacement.
    ///
    /// Note that if your application uses a single shared pool, this
    /// effectively lets the application exceed the [`max_connections`] setting.
    ///
    /// If [`min_connections`] is nonzero, a task will be spawned to replace this connection.
    ///
    /// If you want the pool to treat this connection as permanently checked-out,
    /// use [`.leak()`][Self::leak] instead.
    ///
    /// [`max_connections`]: crate::pool::PoolOptions::max_connections
    /// [`min_connections`]: crate::pool::PoolOptions::min_connections
    pub fn detach(mut self) -> DB::Connection {
        self.take_live().float(self.pool.clone()).detach()
    }

    /// Detach this connection from the pool, treating it as permanently checked-out.
    ///
    /// This effectively will reduce the maximum capacity of the pool by 1 every time it is used.
    ///
    /// If you don't want to impact the pool's capacity, use [`.detach()`][Self::detach] instead.
    pub fn leak(mut self) -> DB::Connection {
        self.take_live().raw
    }

    fn take_live(&mut self) -> Live<DB> {
        self.live.take().expect(EXPECT_MSG)
    }

    /// Test the connection to make sure it is still live before returning it to the pool.
    ///
    /// This effectively runs the drop handler eagerly instead of spawning a task to do it.
    #[doc(hidden)]
    pub fn return_to_pool(&mut self) -> impl Future<Output = ()> + Send + 'static {
        let observed = self.return_to_pool_observed();
        async move {
            let _ = observed.await;
        }
    }

    /// Test and explicitly return the exact checked-out connection while preserving
    /// whether it became idle, was retired, or had already been consumed.
    #[doc(hidden)]
    pub fn return_to_pool_observed(
        &mut self,
    ) -> impl Future<Output = PoolConnectionReturnDisposition> + Send + 'static {
        let returned = self.return_to_pool_observed_inner(None);
        async move { returned.await.0 }
    }

    /// Return the exact checked-out connection before an absolute deadline.
    ///
    /// If release hooks or the final ping do not complete by `deadline`, the
    /// exact holder is synchronously retired by dropping its connection before
    /// `RetiredClosed` is reported.
    #[doc(hidden)]
    pub fn return_to_pool_observed_until(
        &mut self,
        deadline: Instant,
    ) -> impl Future<Output = PoolConnectionReturnDisposition> + Send + 'static {
        let returned = self.return_to_pool_observed_until_with_cause(deadline);
        async move { returned.await.0 }
    }

    /// Return the holder and preserve the bounded release check that retired it.
    #[doc(hidden)]
    pub fn return_to_pool_observed_until_with_cause(
        &mut self,
        deadline: Instant,
    ) -> impl Future<Output = (PoolConnectionReturnDisposition, Option<&'static str>)> + Send + 'static {
        self.return_to_pool_observed_inner(Some(deadline))
    }

    fn return_to_pool_observed_inner(
        &mut self,
        deadline: Option<Instant>,
    ) -> impl Future<Output = (PoolConnectionReturnDisposition, Option<&'static str>)> + Send + 'static {
        // Float the connection before moving into the future so dropping the
        // returned future cannot make the pool believe the holder is idle.
        let floating: Option<Floating<DB, Live<DB>>> =
            self.live.take().map(|live| live.float(self.pool.clone()));
        let cleanup = (floating, self.checkout_guard.take());
        let pool = self.pool.clone();

        async move {
            let cleanup = cleanup;
            let (floating, checkout) = cleanup;
            let had_live = floating.is_some();
            let returned = match (floating, deadline) {
                (Some(floating), Some(deadline)) => {
                    Box::pin(floating.return_to_pool_until(deadline)).await
                }
                (Some(floating), None) => Box::pin(floating.return_to_pool())
                    .await
                    .then_some(())
                    .ok_or("unbounded_return_retired"),
                (None, _) => Err("no_evidence"),
            };
            let disposition = match (&returned, had_live) {
                (_, false) => PoolConnectionReturnDisposition::NoEvidence,
                (Ok(()), true) => PoolConnectionReturnDisposition::ReturnedToIdle,
                (Err(_), true) => PoolConnectionReturnDisposition::RetiredClosed,
            };
            if let Some(report) = checkout {
                report(disposition);
            }
            if returned.is_err() {
                Box::pin(pool.min_connections_maintenance(None)).await;
            }
            (disposition, returned.err())
        }
    }

    fn take_and_close(&mut self) -> impl Future<Output = ()> + Send + 'static {
        // float the connection in the pool before we move into the task
        // in case the returned `Future` isn't executed, like if it's spawned into a dying runtime
        // https://github.com/launchbadge/sqlx/issues/1396
        // Type hints seem to be broken by `Option` combinators in IntelliJ Rust right now (6/22).
        let floating = self.live.take().map(|live| live.float(self.pool.clone()));

        let cleanup = (floating, self.checkout_guard.take());
        let pool = self.pool.clone();

        async move {
            let cleanup = cleanup;
            let (floating, checkout) = cleanup;
            if let Some(floating) = floating {
                // Don't hold the connection forever if it hangs while trying to close
                crate::rt::timeout(CLOSE_ON_DROP_TIMEOUT, floating.close())
                    .await
                    .ok();
            }

            if let Some(report) = checkout {
                report(PoolConnectionReturnDisposition::RetiredClosed);
            }
            pool.min_connections_maintenance(None).await;
        }
    }
}

impl<'c, DB: Database> crate::acquire::Acquire<'c> for &'c mut PoolConnection<DB> {
    type Database = DB;

    type Connection = &'c mut <DB as Database>::Connection;

    #[inline]
    fn acquire(self) -> futures_core::future::BoxFuture<'c, Result<Self::Connection, Error>> {
        Box::pin(future::ready(Ok(&mut **self)))
    }

    #[inline]
    fn begin(
        self,
    ) -> futures_core::future::BoxFuture<'c, Result<crate::transaction::Transaction<'c, DB>, Error>>
    {
        crate::transaction::Transaction::begin(&mut **self, None)
    }
}

/// Returns the connection to the [`Pool`][crate::pool::Pool] it was checked-out from.
impl<DB: Database> Drop for PoolConnection<DB> {
    fn drop(&mut self) {
        if self.close_on_drop {
            crate::rt::spawn(self.take_and_close());
            return;
        }

        // We still need to spawn a task to maintain `min_connections`.
        if self.live.is_some() && self.checkout_guard.is_some() {
            let deadline = Instant::now() + self.pool.options.acquire_timeout.min(CLOSE_ON_DROP_TIMEOUT);
            crate::rt::spawn(self.return_to_pool_observed_until(deadline));
        } else if self.live.is_some() || self.pool.options.min_connections > 0 {
            crate::rt::spawn(self.return_to_pool());
        }
    }
}

impl<DB: Database> Live<DB> {
    pub fn float(self, pool: Arc<PoolInner<DB>>) -> Floating<DB, Self> {
        Floating {
            inner: self,
            // create a new guard from a previously leaked permit
            guard: DecrementSizeGuard::new_permit(pool),
        }
    }

    pub fn into_idle(self) -> Idle<DB> {
        Idle {
            live: self,
            idle_since: Instant::now(),
        }
    }
}

impl<DB: Database> Deref for Idle<DB> {
    type Target = Live<DB>;

    fn deref(&self) -> &Self::Target {
        &self.live
    }
}

impl<DB: Database> DerefMut for Idle<DB> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.live
    }
}

impl<DB: Database> Floating<DB, Live<DB>> {
    pub fn new_live(conn: DB::Connection, guard: DecrementSizeGuard<DB>) -> Self {
        Self {
            inner: Live {
                raw: conn,
                created_at: Instant::now(),
            },
            guard,
        }
    }

    pub fn reattach(self) -> PoolConnection<DB> {
        let Floating { inner, guard } = self;

        let pool = Arc::clone(&guard.pool);

        guard.cancel();
        PoolConnection {
            live: Some(inner),
            close_on_drop: false,
            checkout_guard: None,
            pool,
        }
    }

    pub fn release(self) {
        self.guard.pool.clone().release(self);
    }

    /// Return the connection to the pool.
    ///
    /// Returns `true` if the connection was successfully returned, `false` if it was closed.
    async fn return_to_pool(mut self) -> bool {
        // Immediately close the connection.
        if self.guard.pool.is_closed() {
            self.close().await;
            return false;
        }

        // If the connection is beyond max lifetime, close the connection and
        // immediately create a new connection
        if is_beyond_max_lifetime(&self.inner, &self.guard.pool.options) {
            self.close().await;
            return false;
        }

        if let Some(test) = &self.guard.pool.options.after_release {
            let meta = self.metadata();
            match (test)(&mut self.inner.raw, meta).await {
                Ok(true) => (),
                Ok(false) => {
                    self.close().await;
                    return false;
                }
                Err(error) => {
                    let failure_class = redacted_release_failure_class(&error);
                    drop(error);
                    tracing::warn!(failure_class, "error from `after_release`");
                    // Connection is broken, don't try to gracefully close as
                    // something weird might happen.
                    self.close_hard().await;
                    return false;
                }
            }
        }

        // test the connection on-release to ensure it is still viable,
        // and flush anything time-sensitive like transaction rollbacks
        // if an Executor future/stream is dropped during an `.await` call, the connection
        // is likely to be left in an inconsistent state, in which case it should not be
        // returned to the pool; also of course, if it was dropped due to an error
        // this is simply a band-aid as SQLx-next connections should be able
        // to recover from cancellations
        if let Err(error) = self.raw.ping().await {
            let failure_class = redacted_release_failure_class(&error);
            drop(error);
            tracing::warn!(
                failure_class,
                "error occurred while testing the connection on-release",
            );

            // Connection is broken, don't try to gracefully close.
            self.close_hard().await;
            false
        } else {
            // if the connection is still viable, release it to the pool
            self.release();
            true
        }
    }

    async fn return_to_pool_until(mut self, deadline: Instant) -> Result<(), &'static str> {
        if self.guard.pool.is_closed() {
            self.retire_by_drop();
            return Err("pool_closed");
        }
        if is_beyond_max_lifetime(&self.inner, &self.guard.pool.options) {
            self.retire_by_drop();
            return Err("max_lifetime");
        }

        if let Some(test) = &self.guard.pool.options.after_release {
            let meta = self.metadata();
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.retire_by_drop();
                return Err("after_release_timeout");
            }

            match crate::rt::timeout(remaining, (test)(&mut self.inner.raw, meta)).await {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => {
                    self.retire_by_drop();
                    return Err("after_release_refused");
                }
                Ok(Err(error)) => {
                    let failure_class = redacted_release_failure_class(&error);
                    drop(error);
                    tracing::warn!(failure_class, "error from `after_release`");
                    self.retire_by_drop();
                    return Err("after_release_failed");
                }
                Err(_) => {
                    self.retire_by_drop();
                    return Err("after_release_timeout");
                }
            }
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.retire_by_drop();
            return Err("ping_timeout");
        }

        match crate::rt::timeout(remaining, self.inner.raw.ping()).await {
            Ok(Ok(())) => {
                self.release();
                Ok(())
            }
            Ok(Err(error)) => {
                let failure_class = redacted_release_failure_class(&error);
                drop(error);
                tracing::warn!(
                    failure_class,
                    "error occurred while testing the connection on-release",
                );
                self.retire_by_drop();
                Err("ping_failed")
            }
            Err(_) => {
                self.retire_by_drop();
                Err("ping_timeout")
            }
        }
    }

    fn retire_by_drop(self) {
        let Floating { inner, guard } = self;
        drop(inner.raw);
        drop(guard);
    }

    pub async fn close(self) {
        // This isn't used anywhere that we care about the return value
        let _ = self.inner.raw.close().await;

        // `guard` is dropped as intended
    }

    pub async fn close_hard(self) {
        let _ = self.inner.raw.close_hard().await;
    }

    pub fn detach(self) -> DB::Connection {
        self.inner.raw
    }

    pub fn into_idle(self) -> Floating<DB, Idle<DB>> {
        Floating {
            inner: self.inner.into_idle(),
            guard: self.guard,
        }
    }

    pub fn metadata(&self) -> PoolConnectionMetadata {
        PoolConnectionMetadata {
            age: self.created_at.elapsed(),
            idle_for: Duration::ZERO,
        }
    }
}

impl<DB: Database> Floating<DB, Idle<DB>> {
    pub fn from_idle(
        idle: Idle<DB>,
        pool: Arc<PoolInner<DB>>,
        permit: AsyncSemaphoreReleaser<'_>,
    ) -> Self {
        Self {
            inner: idle,
            guard: DecrementSizeGuard::from_permit(pool, permit),
        }
    }

    pub async fn ping(&mut self) -> Result<(), Error> {
        self.live.raw.ping().await
    }

    pub fn into_live(self) -> Floating<DB, Live<DB>> {
        Floating {
            inner: self.inner.live,
            guard: self.guard,
        }
    }

    pub async fn close(self) -> DecrementSizeGuard<DB> {
        if let Err(error) = self.inner.live.raw.close().await {
            let failure_class = redacted_release_failure_class(&error);
            drop(error);
            tracing::debug!(
                failure_class,
                "error occurred while closing the pool connection"
            );
        }
        self.guard
    }

    pub async fn close_hard(self) -> DecrementSizeGuard<DB> {
        let _ = self.inner.live.raw.close_hard().await;

        self.guard
    }

    pub(crate) fn retire_by_drop(self) {
        let Floating { inner, guard } = self;
        drop(inner.live.raw);
        drop(guard);
    }

    pub fn metadata(&self) -> PoolConnectionMetadata {
        // Use a single `now` value for consistency.
        let now = Instant::now();

        PoolConnectionMetadata {
            // NOTE: the receiver is the later `Instant` and the arg is the earlier
            // https://github.com/launchbadge/sqlx/issues/1912
            age: now.saturating_duration_since(self.created_at),
            idle_for: now.saturating_duration_since(self.idle_since),
        }
    }
}

impl<DB: Database, C> Deref for Floating<DB, C> {
    type Target = C;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<DB: Database, C> DerefMut for Floating<DB, C> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}
