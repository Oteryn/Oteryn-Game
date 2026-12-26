//! The real common PostgreSQL commit boundary for locally proposed spell item
//! and companion source receipts. Its token is historical durable evidence,
//! never a replacement for current physical actor/session/scope authority.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::spell_item_transaction::{CommittedCompanionAcquisition, PendingCompanionAcquisition};
use super::spell_item_transaction::{
    CommittedDirectCompanionAcquisition, PendingDirectCompanionAcquisition,
};
use super::spell_items_abi::CommittedSpellItems;
use super::{DurabilityError, db};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
use sqlx::{Postgres, Row, Transaction};
use std::any::Any;
use std::sync::Arc;
use tokio::time::Instant;

/// The spell lane (ARCH-SPELL-LOCK-2 §1.2) protects the Channel's in-memory turn
/// and unresolved receipts. A detached STEP uses SQL key 33 for Ground
/// serialization and re-proves its lane predecessor before physical publication.
/// A live lane permit is acquired before any Channel guard.
#[derive(Clone)]
pub struct SpellLane {
    scope: RuntimeScopeRefV1,
    state: Arc<tokio::sync::Mutex<SpellLaneState>>,
}

/// The lane's own state, inside the lane mutex (§1.6). `unresolved` holds the complete attempt
/// of a committing writer whose `COMMIT` succeeded, or may have, without an install. It is
/// type-erased here because the durability layer is built without the gameplay owners; the
/// gameplay owner parks and resolves its `UnresolvedSpellCommit`. The inner mutex is never
/// contended: it is reached only through the lane guard, and it makes a permit `Sync`.
#[derive(Default)]
struct SpellLaneState {
    acquisitions: u64,
    detached: Option<Arc<DetachedReceipt>>,
    unresolved: std::sync::Mutex<Option<Box<dyn Any + Send>>>,
}

impl SpellLaneState {
    fn unresolved(&mut self) -> &mut Option<Box<dyn Any + Send>> {
        self.unresolved
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Proof that the holder owns the spell lane of one World and Channel. Its only constructor
/// acquires the lane, and it is never handed out while an attempt is parked in `unresolved`.
pub struct SpellLanePermit {
    scope: RuntimeScopeRefV1,
    guard: tokio::sync::OwnedMutexGuard<SpellLaneState>,
    _no_holder_wait: db::NoHolderWait,
}

/// Predecessor of a detached current-map observation on this exact lane.
pub struct SpellLaneReadFence {
    lane: std::sync::Weak<tokio::sync::Mutex<SpellLaneState>>,
    acquisitions: u64,
}

/// A short publication guard for an observation. It grants no writer permit.
pub struct SpellLaneObservation {
    _guard: tokio::sync::OwnedMutexGuard<SpellLaneState>,
}

/// The lane acquired while an attempt is parked in `unresolved`. It yields a permit only through
/// the resolution of that attempt.
pub struct UnresolvedLane {
    permit: SpellLanePermit,
}

impl SpellLane {
    pub fn new(world_id: WorldId, channel_id: ChannelId) -> Self {
        Self::for_scope(RuntimeScopeRefV1::channel(world_id, channel_id))
    }

    /// One lane belongs to one exact native scope, including its namespace. An Instance
    /// cannot acquire a Channel lane merely because their local UUID bytes happen to match.
    pub fn for_scope(scope: RuntimeScopeRefV1) -> Self {
        Self {
            scope,
            state: Arc::default(),
        }
    }

    pub fn world_id(&self) -> WorldId {
        self.scope.world_id()
    }

    pub fn channel_id(&self) -> Option<ChannelId> {
        self.scope.channel_id()
    }

    pub fn runtime_scope(&self) -> RuntimeScopeRefV1 {
        self.scope
    }

    /// Waits for the lane. Returns the permit, or the [`UnresolvedLane`] while a committed or
    /// possibly committed attempt still waits for its install.
    pub async fn acquire(&self) -> Result<SpellLanePermit, UnresolvedLane> {
        let mut guard = loop {
            let mut guard = Arc::clone(&self.state).lock_owned().await;
            let Some(receipt) = guard.detached.clone() else {
                break guard;
            };
            let done = receipt.done.notified();
            tokio::pin!(done);
            done.as_mut().enable();
            let parked = receipt.parked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some(parked) = parked {
                *guard.unresolved() = Some(parked);
                guard.detached = None;
                break guard;
            }
            drop(guard);
            done.await;
        };
        guard.acquisitions = guard.acquisitions.wrapping_add(1);
        let permit = SpellLanePermit::new(self.scope, guard);
        if permit.has_unresolved() {
            Err(UnresolvedLane { permit })
        } else {
            Ok(permit)
        }
    }

    /// Acquire for a synchronous publication with separately validated facts.
    /// Never wait or take over a detached or parked receipt while a database transaction is open.
    pub fn try_acquire(&self) -> Option<SpellLanePermit> {
        let mut guard = Arc::clone(&self.state).try_lock_owned().ok()?;
        if guard.detached.is_some() || guard.unresolved.lock().ok()?.is_some() {
            return None;
        }
        guard.acquisitions = guard.acquisitions.wrapping_add(1);
        Some(SpellLanePermit::new(self.scope, guard))
    }

    /// Publish detached DATA only if no spell-lane owner has intervened.
    pub fn try_resume_read(&self, fence: &SpellLaneReadFence) -> Option<SpellLanePermit> {
        let mut guard = self.try_observe_unchanged(fence)?._guard;
        guard.acquisitions = guard.acquisitions.wrapping_add(1);
        Some(SpellLanePermit::new(self.scope, guard))
    }

    /// Whether an attempt waits here for its resolution. False while another owner has the lane.
    pub fn has_parked(&self) -> bool {
        let waits = |attempt: &std::sync::Mutex<Option<Box<dyn Any + Send>>>| {
            attempt
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some()
        };
        self.state.try_lock().is_ok_and(|state| {
            waits(&state.unresolved)
                || state
                    .detached
                    .as_ref()
                    .is_some_and(|receipt| waits(&receipt.parked))
        })
    }

    /// Capture a predecessor for read-only work without reserving the lane.
    pub fn try_observe_read_fence(&self) -> Option<SpellLaneReadFence> {
        let state = self.state.try_lock().ok()?;
        if state.detached.is_some() || state.unresolved.lock().ok()?.is_some() {
            return None;
        }
        Some(SpellLaneReadFence {
            lane: Arc::downgrade(&self.state),
            acquisitions: state.acquisitions,
        })
    }

    /// Publish a read-only response without invalidating other observations.
    pub fn try_observe_unchanged(&self, fence: &SpellLaneReadFence) -> Option<SpellLaneObservation> {
        if !fence.lane.ptr_eq(&Arc::downgrade(&self.state)) {
            return None;
        }
        let guard = Arc::clone(&self.state).try_lock_owned().ok()?;
        if guard.acquisitions != fence.acquisitions
            || guard.detached.is_some()
            || guard.unresolved.lock().ok()?.is_some()
        {
            return None;
        }
        Some(SpellLaneObservation { _guard: guard })
    }

    /// A caller already holding a SQL transaction must roll it back if the
    /// current lane owner or a pending receipt prevents immediate acquisition.
    pub fn try_acquire_unparked(&self) -> Option<SpellLanePermit> {
        let mut permit =
            SpellLanePermit::new(self.scope, Arc::clone(&self.state).try_lock_owned().ok()?);
        if permit.guard.detached.is_some() || permit.has_unresolved() {
            return None;
        }
        permit.guard.acquisitions = permit.guard.acquisitions.wrapping_add(1);
        Some(permit)
    }

    /// Read under an idle lane without intervening in pending writes or invalidating readers.
    pub fn try_acquire_for_observation(&self) -> Option<SpellLanePermit> {
        let guard = Arc::clone(&self.state).try_lock_owned().ok()?;
        if guard.detached.is_some() || guard.unresolved.lock().ok()?.is_some() {
            return None;
        }
        Some(SpellLanePermit::new(self.scope, guard))
    }

    /// A Channel reload from durable truth (§1.6): the in-memory attempt is dropped with the
    /// runtime it belonged to.
    pub async fn clear_after_reload(&self) {
        let mut state = self.state.lock().await;
        state.acquisitions = state.acquisitions.wrapping_add(1);
        if let Some(detached) = state.detached.take() {
            detached.done.notify_waiters();
        }
        *state.unresolved() = None;
    }
}

/// A held attempt: an unresolved lane's from the park until its resolution takes it, an open
/// commit window's until the consuming call takes it. Both take it only while consuming their
/// owner, so it is never observed absent.
fn held<T>(attempt: Option<T>) -> T {
    match attempt {
        Some(attempt) => attempt,
        None => unreachable!("a held spell attempt is present until its owner is consumed"),
    }
}

impl UnresolvedLane {
    /// The only path from an [`UnresolvedLane`] to a permit: the caller takes the parked attempt
    /// and must install it, release it as proven uncommitted, or park it again.
    pub fn into_resolution(mut self) -> (SpellLanePermit, Box<dyn Any + Send>) {
        let attempt = self.permit.guard.unresolved().take();
        let attempt = held(attempt);
        (self.permit, attempt)
    }
}

impl SpellLanePermit {
    fn new(scope: RuntimeScopeRefV1, guard: tokio::sync::OwnedMutexGuard<SpellLaneState>) -> Self {
        Self {
            scope,
            guard,
            _no_holder_wait: db::NoHolderWait::enter(),
        }
    }
    /// The physical successor is prepared. Leave a receipt marker in the
    /// live lane, and return its mutex before sending COMMIT to PostgreSQL.
    pub fn detach_receipt<T: Send + 'static>(
        mut self,
        attempt: T,
        park: fn(T) -> Box<dyn Any + Send>,
    ) -> DetachedSpellReceipt<T> {
        let marker = Arc::new(DetachedReceipt::default());
        self.guard.detached = Some(Arc::clone(&marker));
        DetachedSpellReceipt {
            lane: SpellLane {
                scope: self.scope,
                state: Arc::clone(tokio::sync::OwnedMutexGuard::mutex(&self.guard)),
            },
            marker,
            attempt: Some(attempt),
            park,
        }
    }

    pub fn read_fence(&self) -> SpellLaneReadFence {
        SpellLaneReadFence {
            lane: Arc::downgrade(tokio::sync::OwnedMutexGuard::mutex(&self.guard)),
            acquisitions: self.guard.acquisitions,
        }
    }

    pub(super) fn continues_read(&self, fence: &SpellLaneReadFence) -> bool {
        let current = self.read_fence();
        current.lane.ptr_eq(&fence.lane)
            && (current.acquisitions == fence.acquisitions
                || current.acquisitions == fence.acquisitions.wrapping_add(1))
    }

    /// Infallible fresh scoped permit for the MINT test-support facade. The typed
    /// scope has already been validated; acquiring its empty lane cannot fail.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) async fn fresh_mint_scope(scope: RuntimeScopeRefV1) -> Self {
        let lane = SpellLane::for_scope(scope);
        Self::new(scope, Arc::clone(&lane.state).lock_owned().await)
    }

    /// The permit of a fresh lane, which never holds a parked attempt: for the PostgreSQL test
    /// support of the DB-only item writers, which owns no Channel runtime.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        dead_code,
        reason = "used only by the PostgreSQL item-writer test support"
    )]
    pub async fn of_fresh_scope(
        scope: crate::foundation::RuntimeScopeRefV1,
    ) -> Result<Self, DurabilityError> {
        Ok(Self::of_fresh_scope_lane(scope).await)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) async fn of_fresh_scope_lane(scope: RuntimeScopeRefV1) -> Self {
        let lane = SpellLane::for_scope(scope);
        Self::new(scope, Arc::clone(&lane.state).lock_owned().await)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        dead_code,
        reason = "used only by the PostgreSQL item-writer test support"
    )]
    pub async fn of_fresh_lane(world_id: WorldId, channel_id: ChannelId) -> Self {
        let lane = SpellLane::new(world_id, channel_id);
        Self::new(lane.scope, Arc::clone(&lane.state).lock_owned().await)
    }

    pub fn world_id(&self) -> WorldId {
        self.scope.world_id()
    }

    pub fn channel_id(&self) -> Option<ChannelId> {
        self.scope.channel_id()
    }

    pub fn runtime_scope(&self) -> RuntimeScopeRefV1 {
        self.scope
    }

    /// Whether an attempt is parked: the holder's own work must then be refused retryably.
    pub fn has_unresolved(&self) -> bool {
        self.guard
            .unresolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    /// The permit's scope must match the Channel of every row its holder locks or writes. A
    /// permit whose lane holds a parked attempt is refused too: the holder's own work waits for
    /// the resolution.
    pub fn check_channel(
        &self,
        world_id: WorldId,
        channel_id: ChannelId,
    ) -> Result<(), DurabilityError> {
        self.check_scope(RuntimeScopeRefV1::channel(world_id, channel_id))
    }

    /// [`Self::check_channel`] against the stored identifiers of a Ground row (or of a corpse
    /// entry's Ground root).
    pub fn check_stored_channel(
        &self,
        world_id: &[u8],
        channel_id: &[u8],
    ) -> Result<(), DurabilityError> {
        if self.has_unresolved() {
            Err(DurabilityError::Unavailable)
        } else if self.scope.world_id().as_bytes().as_slice() == world_id
            && self
                .scope
                .channel_id()
                .is_some_and(|channel| channel.as_bytes().as_slice() == channel_id)
        {
            Ok(())
        } else {
            Err(DurabilityError::InvalidStoredState)
        }
    }

    /// Compares the complete runtime scope, preserving the Channel/Instance namespace.
    pub fn check_scope(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
    ) -> Result<(), DurabilityError> {
        if self.has_unresolved() {
            Err(DurabilityError::Unavailable)
        } else if self.scope == scope {
            Ok(())
        } else {
            Err(DurabilityError::InvalidStoredState)
        }
    }

    /// Opens the commit window of a committing writer around its retained attempt (§1.6).
    pub fn open_commit_window<T: Send + 'static>(
        &mut self,
        attempt: T,
        park: fn(T) -> Box<dyn Any + Send>,
    ) -> SpellCommitWindow<'_, T> {
        SpellCommitWindow {
            permit: self,
            attempt: Some(attempt),
            park,
            commit_called: false,
        }
    }
}

#[derive(Default)]
struct DetachedReceipt {
    done: tokio::sync::Notify,
    parked: std::sync::Mutex<Option<Box<dyn Any + Send>>>,
}

/// An issued physical successor remains fenced during COMMIT. A cancelled
/// owner parks its exact attempt so only the normal reconciliation can use it.
#[must_use]
pub struct DetachedSpellReceipt<T: Send + 'static> {
    lane: SpellLane,
    marker: Arc<DetachedReceipt>,
    attempt: Option<T>,
    park: fn(T) -> Box<dyn Any + Send>,
}

impl<T: Send + 'static> DetachedSpellReceipt<T> {
    pub fn attempt(&self) -> &T {
        held(self.attempt.as_ref())
    }

    pub fn attempt_mut(&mut self) -> &mut T {
        held(self.attempt.as_mut())
    }

    /// Borrow the exact lane marker during reconciliation. The receipt
    /// still owns the attempt and continues to exclude other lane owners.
    pub fn try_permit(&self) -> Option<SpellLanePermit> {
        let guard = Arc::clone(&self.lane.state).try_lock_owned().ok()?;
        if !guard
            .detached
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.marker))
        {
            return None;
        }
        Some(SpellLanePermit::new(self.lane.scope, guard))
    }

    pub async fn commit(
        &mut self,
        tx: Transaction<'_, Postgres>,
        deadline: Instant,
    ) -> Result<(), DurabilityError> {
        super::db::commit_semantic_transaction(tx, deadline).await
    }

    /// A replacement or reload invalidates this marker. Keep the attempt in a
    /// regular commit window until its new live owner has re-proved publication.
    pub async fn resume(mut self) -> Option<(SpellLanePermit, T)> {
        let guard = Arc::clone(&self.lane.state).lock_owned().await;
        self.resume_with(guard)
    }

    pub fn try_resume(mut self) -> Option<(SpellLanePermit, T)> {
        let guard = Arc::clone(&self.lane.state).try_lock_owned().ok()?;
        self.resume_with(guard)
    }

    fn resume_with(
        &mut self,
        mut guard: tokio::sync::OwnedMutexGuard<SpellLaneState>,
    ) -> Option<(SpellLanePermit, T)> {
        if !guard
            .detached
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.marker))
        {
            return None;
        }
        guard.detached = None;
        self.marker.done.notify_waiters();
        Some((
            SpellLanePermit::new(self.lane.scope, guard),
            held(self.attempt.take()),
        ))
    }
}

impl<T: Send + 'static> Drop for DetachedSpellReceipt<T> {
    fn drop(&mut self) {
        if let Some(attempt) = self.attempt.take() {
            *self.marker.parked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some((self.park)(attempt));
            self.marker.done.notify_waiters();
        }
    }
}

/// The commit window (§1.6): from the `COMMIT` call on, the permit owns the attempt. It is
/// consumed only by the install, the release of a batch proven uncommitted, or the move into
/// `unresolved`. Dropping it unconsumed parks the attempt, so no early return after the
/// `COMMIT` skips the fence.
pub struct SpellCommitWindow<'p, T: Send + 'static> {
    permit: &'p mut SpellLanePermit,
    attempt: Option<T>,
    park: fn(T) -> Box<dyn Any + Send>,
    commit_called: bool,
}

impl<T: Send + 'static> SpellCommitWindow<'_, T> {
    /// The permit that owns this window, for the scope checks of the writer's transaction.
    pub fn permit(&self) -> &SpellLanePermit {
        self.permit
    }

    pub fn attempt(&self) -> &T {
        held(self.attempt.as_ref())
    }

    pub fn attempt_mut(&mut self) -> &mut T {
        held(self.attempt.as_mut())
    }

    /// Consumes the window for the infallible install phase.
    pub fn install(mut self) -> T {
        held(self.attempt.take())
    }

    /// Consumes the window for the release of an attempt proven uncommitted.
    pub fn release(mut self) -> T {
        held(self.attempt.take())
    }

    /// Whether `commit_spell_owner_transaction` reached the `COMMIT` call through this window.
    pub fn commit_called(&self) -> bool {
        self.commit_called
    }

    /// Takes the attempt back when no `COMMIT` was called through this window, so the writer's
    /// transaction rolled back and the attempt is proven uncommitted. Otherwise the window is
    /// returned unchanged, to install or park.
    pub fn reclaim_uncommitted(mut self) -> Result<T, Self> {
        if self.commit_called {
            Err(self)
        } else {
            Ok(held(self.attempt.take()))
        }
    }

    /// A historical receipt proves the attempt's decision is already durable: the window then
    /// owns the attempt exactly as after its own `COMMIT` call.
    pub fn mark_already_committed(&mut self) {
        self.commit_called = true;
    }

    /// Keep an audited item-owner attempt parked if its real COMMIT is cancelled
    /// or ambiguous. Only a definite rejection makes it reclaimable again.
    pub(in crate::durability) async fn commit_type2_transaction(
        &mut self,
        tx: super::item_mint_audit::Type2Transaction<'_>,
        deadline: Instant,
    ) -> Result<(), DurabilityError> {
        self.commit_called = true;
        tx.commit(deadline)
            .await
            .map_err(|error| self.observe_commit_error(error))
    }

    /// A definite `COMMIT` rejection proves the transaction rolled back, so the attempt is
    /// reclaimable again. Every other error after the call keeps the ambiguity and parks.
    fn observe_commit_error(&mut self, error: DurabilityError) -> DurabilityError {
        if matches!(
            error,
            DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout
        ) {
            self.commit_called = false;
        }
        error
    }

    /// Parks the attempt in the lane's `unresolved` record.
    pub fn park(self) {}
}

impl<T: Send + 'static> Drop for SpellCommitWindow<'_, T> {
    fn drop(&mut self) {
        if let Some(attempt) = self.attempt.take() {
            *self.permit.guard.unresolved() = Some((self.park)(attempt));
        }
    }
}

/// A writer's pass over its caster's marker (§1.6): from the creation of the marker, or the take
/// of its retained attempt, until the pass settles the marker. The pass owns the permit and,
/// between its commit windows, the attempt. Dropping it unsettled (a cancelled writer) parks the
/// attempt in `unresolved`, or the reference to the marker when the pass holds no attempt, so the
/// lane stays fenced and its resolution settles the marker and any reservation of the attempt.
pub struct SpellWriterPass<'p, T: Send + 'static> {
    permit: &'p mut SpellLanePermit,
    attempt: Option<T>,
    park: fn(T) -> Box<dyn Any + Send>,
    vacant: Option<Box<dyn Any + Send>>,
}

impl<'p, T: Send + 'static> SpellWriterPass<'p, T> {
    pub fn new(
        permit: &'p mut SpellLanePermit,
        attempt: Option<T>,
        park: fn(T) -> Box<dyn Any + Send>,
        vacant: Box<dyn Any + Send>,
    ) -> Self {
        Self {
            permit,
            attempt,
            park,
            vacant: Some(vacant),
        }
    }

    pub fn permit(&mut self) -> &mut SpellLanePermit {
        self.permit
    }

    /// The permit and the attempt slot, for a pass body that opens a commit window from the slot
    /// and puts a reclaimed attempt back into it.
    pub fn parts(&mut self) -> (&mut SpellLanePermit, &mut Option<T>) {
        (self.permit, &mut self.attempt)
    }

    /// The end of the pass, with no await before the caller settles the marker: the attempt
    /// the pass still holds, and whether the lane holds one in `unresolved`.
    pub fn finish(mut self) -> (Option<T>, bool) {
        self.vacant = None;
        (self.attempt.take(), self.permit.has_unresolved())
    }
}

impl<T: Send + 'static> Drop for SpellWriterPass<'_, T> {
    fn drop(&mut self) {
        let Some(vacant) = self.vacant.take() else {
            return;
        };
        if self.permit.has_unresolved() {
            // A commit window of this pass already parked the attempt.
            return;
        }
        let parked = match self.attempt.take() {
            Some(attempt) => (self.park)(attempt),
            None => vacant,
        };
        *self.permit.guard.unresolved() = Some(parked);
    }
}

pub struct PendingSpellOwnerTransaction {
    items: Option<CommittedSpellItems>,
    companion: Option<PendingCompanionAcquisition>,
    direct_companion: Option<PendingDirectCompanionAcquisition>,
    familiar: Option<super::character_familiar::PendingCharacterFamiliar>,
    physical_transaction: String,
    deadline: Instant,
}
pub struct CommittedSpellOwnerTransaction {
    items: Option<CommittedSpellItems>,
    companion: Option<CommittedCompanionAcquisition>,
    direct_companion: Option<CommittedDirectCompanionAcquisition>,
    familiar: Option<super::character_familiar::CommittedCharacterFamiliar>,
    physical_transaction: String,
}
impl CommittedSpellOwnerTransaction {
    pub fn items(&self) -> Option<&CommittedSpellItems> {
        self.items.as_ref()
    }
    pub fn companion(&self) -> Option<&CommittedCompanionAcquisition> {
        self.companion.as_ref()
    }
    pub fn direct_companion(&self) -> Option<&CommittedDirectCompanionAcquisition> {
        self.direct_companion.as_ref()
    }
    pub fn physical_transaction(&self) -> &str {
        &self.physical_transaction
    }
    pub fn familiar(&self) -> Option<&super::character_familiar::CommittedCharacterFamiliar> {
        self.familiar.as_ref()
    }
}

/// Reconciliation observes the same immutable command/event/cost bytes and a
/// committed physical XID. It does not stage a second source or upgrade a row
/// written in the reader's transaction. Current Item authority is checked by
/// the writer before calling this historical-evidence reader.
pub(super) async fn reconcile_committed_spell_owner_transaction(
    tx: &mut Transaction<'_, Postgres>,
    items: CommittedSpellItems,
    companion: Option<CommittedCompanionAcquisition>,
) -> Result<CommittedSpellOwnerTransaction, DurabilityError> {
    reconcile_committed_spell_owner_transaction_with_direct(tx, items, companion, None).await
}
pub(super) async fn reconcile_committed_spell_owner_transaction_with_direct(
    tx: &mut Transaction<'_, Postgres>,
    items: CommittedSpellItems,
    companion: Option<CommittedCompanionAcquisition>,
    direct_companion: Option<CommittedDirectCompanionAcquisition>,
) -> Result<CommittedSpellOwnerTransaction, DurabilityError> {
    let row = sqlx::query("SELECT event_id::text,binding,cost_binding,created_xact_id::text AS physical FROM game_spell_item_receipts WHERE transaction_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric(20,0) AND created_xact_id<>pg_current_xact_id() AND pg_xact_status(created_xact_id)='committed'")
        .bind(items.transaction_id.as_slice()).bind(items.command.game_session_id().as_bytes().as_slice()).bind(items.command.command_id().get().to_string()).fetch_optional(&mut **tx).await?.ok_or(DurabilityError::InvalidStoredState)?;
    let expected_event: String = items.event_id.iter().map(|b| format!("{b:02x}")).collect();
    if row.try_get::<String, _>("event_id")?.replace('-', "") != expected_event
        || row.try_get::<Vec<u8>, _>("binding")?.as_slice() != items.binding
        || row.try_get::<Vec<u8>, _>("cost_binding")?.as_slice() != items.cost_binding
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let physical_transaction: String = row.try_get("physical")?;
    if let Some(value) = &direct_companion {
        if companion.is_some() {
            return Err(DurabilityError::InvalidStoredState);
        }
        value
            .verify_committed_row(tx, &items.transaction_id, &physical_transaction)
            .await?;
    }
    Ok(CommittedSpellOwnerTransaction {
        physical_transaction,
        items: Some(items),
        companion,
        direct_companion,
        familiar: None,
    })
}

/// Only the actual writer can stage this descriptor. Independently verify its
/// real rows in this physical transaction, including all event/cost bindings.
pub(super) async fn prepare_pending_spell_owner_transaction(
    tx: &mut Transaction<'_, Postgres>,
    items: CommittedSpellItems,
    companion: Option<PendingCompanionAcquisition>,
    familiar: Option<super::character_familiar::PendingCharacterFamiliar>,
    deadline: Instant,
) -> Result<PendingSpellOwnerTransaction, DurabilityError> {
    prepare_pending_spell_owner_transaction_with_direct(
        tx, items, companion, None, familiar, deadline,
    )
    .await
}
pub(super) async fn prepare_pending_spell_owner_transaction_with_direct(
    tx: &mut Transaction<'_, Postgres>,
    items: CommittedSpellItems,
    companion: Option<PendingCompanionAcquisition>,
    direct_companion: Option<PendingDirectCompanionAcquisition>,
    familiar: Option<super::character_familiar::PendingCharacterFamiliar>,
    deadline: Instant,
) -> Result<PendingSpellOwnerTransaction, DurabilityError> {
    if deadline <= Instant::now() || deadline > Instant::now() + db::DB_PASS_DEADLINE {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    let row=sqlx::query("SELECT event_id::text,binding,cost_binding,created_xact_id::text AS physical,pg_current_xact_id()::text AS current FROM game_spell_item_receipts WHERE transaction_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric(20,0)")
        .bind(items.transaction_id.as_slice()).bind(items.command.game_session_id().as_bytes().as_slice()).bind(items.command.command_id().get().to_string()).fetch_optional(&mut **tx).await?.ok_or(DurabilityError::InvalidStoredState)?;
    let physical: String = row.try_get("physical")?;
    let event: String = row.try_get("event_id")?;
    let expected_event: String = items.event_id.iter().map(|b| format!("{b:02x}")).collect();
    if physical != row.try_get::<String, _>("current")?
        || event.replace('-', "") != expected_event
        || row.try_get::<Vec<u8>, _>("binding")?.as_slice() != items.binding
        || row.try_get::<Vec<u8>, _>("cost_binding")?.as_slice() != items.cost_binding
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    if let Some(value) = &companion {
        if !value.matches_transaction(&items.transaction_id) {
            return Err(DurabilityError::InvalidStoredState);
        }
        value.verify_staged_row(tx).await?;
    }
    if let Some(value) = &familiar {
        value.verify_staged_row(tx).await?;
    }
    if let Some(value) = &direct_companion {
        if companion.is_some()
            || familiar.is_some()
            || !value.matches_transaction(&items.transaction_id)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        value.verify_staged_row(tx).await?;
    }
    // Execute every deferred source/custody check before the final commit. The
    // commit also rechecks constraints; any error rolls back the whole source.
    sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut **tx)
        .await?;
    Ok(PendingSpellOwnerTransaction {
        items: Some(items),
        companion,
        direct_companion,
        familiar,
        physical_transaction: physical,
        deadline,
    })
}

/// Familiar lifecycle transitions have their own genuine source receipt and
/// cannot invent a cast command or a mana/cooldown debit merely to use COMMIT.
pub async fn stage_familiar_owner_commit(
    tx: &mut Transaction<'_, Postgres>,
    familiar: super::character_familiar::PendingCharacterFamiliar,
    deadline: Instant,
) -> Result<PendingSpellOwnerTransaction, DurabilityError> {
    if deadline <= Instant::now() || deadline > Instant::now() + db::DB_PASS_DEADLINE {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    familiar.verify_staged_row(tx).await?;
    let physical_transaction = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut **tx)
        .await?;
    Ok(PendingSpellOwnerTransaction {
        items: None,
        companion: None,
        direct_companion: None,
        familiar: Some(familiar),
        physical_transaction,
        deadline,
    })
}

/// A rejected source callback has genuine immutable result history and no
/// resource debit. Its descriptor is minted only from this physical outbox row.
pub async fn stage_parameter_result_commit(
    tx: &mut Transaction<'_, Postgres>,
    result: &super::spell_parameter_result::ParameterResultRecord,
    deadline: Instant,
) -> Result<PendingSpellOwnerTransaction, DurabilityError> {
    if deadline <= Instant::now() || deadline > Instant::now() + db::DB_PASS_DEADLINE {
        return Err(DurabilityError::RootPassDeadlineExceeded);
    }
    if result.cost_transaction().is_some() {
        return Err(DurabilityError::InvalidStoredState);
    }
    result.verify_staged_row(tx).await?;
    sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut **tx)
        .await?;
    Ok(PendingSpellOwnerTransaction {
        items: None,
        companion: None,
        direct_companion: None,
        familiar: None,
        physical_transaction: result.physical_transaction().to_owned(),
        deadline,
    })
}

/// Commits inside the caller's commit window: no committing writer can `COMMIT` outside one.
pub async fn commit_spell_owner_transaction<T: Send + 'static>(
    mut tx: Transaction<'_, Postgres>,
    pending: PendingSpellOwnerTransaction,
    window: &mut SpellCommitWindow<'_, T>,
) -> Result<CommittedSpellOwnerTransaction, DurabilityError> {
    if window.attempt.is_none() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let current: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut *tx)
        .await?;
    if current != pending.physical_transaction {
        return Err(DurabilityError::InvalidStoredState);
    }
    window.commit_called = true;
    db::commit_semantic_transaction(tx, pending.deadline)
        .await
        .map_err(|error| window.observe_commit_error(error))?;
    // The private token constructor is reached only after an observed
    // successful real COMMIT. Unknown outcome produces no install capability.
    Ok(CommittedSpellOwnerTransaction {
        items: pending.items,
        companion: pending
            .companion
            .map(CommittedCompanionAcquisition::after_successful_commit),
        direct_companion: pending
            .direct_companion
            .map(CommittedDirectCompanionAcquisition::after_successful_commit),
        familiar: pending
            .familiar
            .map(super::character_familiar::PendingCharacterFamiliar::after_successful_commit),
        physical_transaction: pending.physical_transaction,
    })
}

/// ARCH-SPELL-LOCK-2 §1.2 and §1.6: the lane, its permit and the commit window.
#[cfg(test)]
#[allow(clippy::panic)]
mod lane_tests {
    use super::*;

    fn identity(last: u8) -> [u8; 16] {
        [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, last]
    }

    fn lane(channel: u8) -> SpellLane {
        let (Ok(world), Ok(channel)) = (
            WorldId::decode(&identity(9)),
            ChannelId::decode(&identity(channel)),
        ) else {
            unreachable!("the fixed identities are valid UUIDv7 bytes")
        };
        SpellLane::new(world, channel)
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        match tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
        {
            Ok(runtime) => runtime.block_on(future),
            Err(error) => unreachable!("a current-thread runtime builds: {error}"),
        }
    }

    fn park(attempt: u32) -> Box<dyn Any + Send> {
        Box::new(attempt)
    }

    async fn permit(lane: &SpellLane) -> SpellLanePermit {
        match lane.acquire().await {
            Ok(permit) => permit,
            Err(_) => panic!("the lane holds no parked attempt"),
        }
    }

    #[test]
    fn synchronous_publication_refuses_a_held_or_parked_spell_lane() {
        block_on(async {
            let lane = lane(41);
            let mut held = permit(&lane).await;
            assert!(lane.try_acquire().is_none());
            drop(held.open_commit_window(7_u32, park));
            drop(held);
            assert!(lane.try_acquire().is_none());
            let Err(unresolved) = lane.acquire().await else {
                panic!("the attempt must remain parked");
            };
            let (permit, attempt) = unresolved.into_resolution();
            assert_eq!(attempt.downcast_ref::<u32>(), Some(&7));
            drop(permit);
            assert!(lane.try_acquire().is_some());
        });
    }

    #[test]
    fn synchronous_publication_refuses_a_live_detached_spell_receipt() {
        block_on(async {
            let lane = lane(41);
            let receipt = permit(&lane).await.detach_receipt(41_u32, park);
            assert!(lane.try_acquire().is_none());
            let Some((permit, attempt)) = receipt.try_resume() else {
                panic!("the original receipt must reclaim its lane");
            };
            assert_eq!(attempt, 41);
            drop(permit);
            assert!(lane.try_acquire().is_some());
        });
    }

    #[test]
    fn detached_receipt_releases_mutex_and_cancellation_parks_exact_attempt() {
        block_on(async {
            let lane = lane(41);
            let Ok(permit) = lane.acquire().await else {
                panic!("empty lane");
            };
            let receipt = permit.detach_receipt(41_u32, park);
            assert!(lane.state.try_lock().is_ok());
            assert!(lane.try_observe_read_fence().is_none());
            drop(receipt);
            let Err(unresolved) = lane.acquire().await else {
                panic!("cancelled receipt must reconcile");
            };
            let (_permit, attempt) = unresolved.into_resolution();
            assert_eq!(attempt.downcast_ref::<u32>(), Some(&41));
        });
    }

    #[test]
    fn a_dropped_window_parks_its_attempt_and_only_the_resolution_yields_a_permit() {
        block_on(async {
            let lane = lane(41);
            let mut permit = permit(&lane).await;
            drop(permit.open_commit_window(7_u32, park));
            assert!(permit.has_unresolved());
            assert!(matches!(
                permit.check_scope(lane.runtime_scope()),
                Err(DurabilityError::Unavailable)
            ));
            drop(permit);
            let Err(unresolved) = lane.acquire().await else {
                panic!("a parked attempt blocks the plain permit")
            };
            let (permit, attempt) = unresolved.into_resolution();
            assert_eq!(attempt.downcast_ref::<u32>(), Some(&7));
            assert!(!permit.has_unresolved());
            drop(permit);
            assert!(lane.acquire().await.is_ok());
        });
    }

    #[test]
    fn an_explicit_park_holds_the_attempt_like_a_drop() {
        block_on(async {
            let lane = lane(41);
            let mut permit = permit(&lane).await;
            let mut window = permit.open_commit_window(3_u32, park);
            window.mark_already_committed();
            let Err(window) = window.reclaim_uncommitted() else {
                panic!("a committed attempt is never reclaimed")
            };
            window.park();
            assert!(permit.has_unresolved());
        });
    }

    #[test]
    fn install_release_and_uncommitted_reclaim_consume_the_window_without_parking() {
        block_on(async {
            let lane = lane(41);
            let mut permit = permit(&lane).await;
            assert_eq!(permit.open_commit_window(1_u32, park).install(), 1);
            assert_eq!(permit.open_commit_window(2_u32, park).release(), 2);
            let window = permit.open_commit_window(3_u32, park);
            assert!(!window.commit_called());
            assert!(matches!(window.reclaim_uncommitted(), Ok(3)));
            assert!(!permit.has_unresolved());
        });
    }

    #[test]
    fn a_definite_commit_rejection_is_reclaimable_and_an_unknown_outcome_is_not() {
        block_on(async {
            let lane = lane(41);
            let mut permit = permit(&lane).await;
            for rejected in [
                DurabilityError::CommitRejected,
                DurabilityError::CommitTransactionTimeout,
            ] {
                let mut window = permit.open_commit_window(4_u32, park);
                window.commit_called = true;
                let _ = window.observe_commit_error(rejected);
                assert!(matches!(window.reclaim_uncommitted(), Ok(4)));
            }
            for unknown in [
                DurabilityError::CommitOutcomeUnknown,
                DurabilityError::RootPassDeadlineExceeded,
            ] {
                let mut window = permit.open_commit_window(6_u32, park);
                window.commit_called = true;
                let _ = window.observe_commit_error(unknown);
                let Err(window) = window.reclaim_uncommitted() else {
                    panic!("an unknown COMMIT outcome is never reclaimed")
                };
                window.park();
                assert!(permit.has_unresolved());
                drop(permit);
                let Err(unresolved) = lane.acquire().await else {
                    panic!("the ambiguous attempt stays parked")
                };
                permit = unresolved.into_resolution().0;
            }
        });
    }

    #[test]
    fn a_failure_after_history_is_established_parks_and_keeps_the_lane() {
        // A writer that matched historical receipts and then failed: semantically (training or
        // join validation) or as unavailable (the read-only COMMIT).
        async fn reconcile_then_fail(
            window: &mut SpellCommitWindow<'_, u32>,
            failure: DurabilityError,
        ) -> Result<(), DurabilityError> {
            window.mark_already_committed();
            Err(failure)
        }
        block_on(async {
            let lane = lane(43);
            for failure in [
                DurabilityError::InvalidStoredState,
                DurabilityError::Unavailable,
            ] {
                let mut permit = permit(&lane).await;
                let mut window = permit.open_commit_window(8_u32, park);
                assert!(reconcile_then_fail(&mut window, failure).await.is_err());
                let Err(window) = window.reclaim_uncommitted() else {
                    panic!("a durable historical cast is never reclaimed")
                };
                window.park();
                assert!(permit.has_unresolved());
                drop(permit);
                let Err(unresolved) = lane.acquire().await else {
                    panic!("the lane stays blocked by the parked durable cast")
                };
                let (permit, attempt) = unresolved.into_resolution();
                assert_eq!(attempt.downcast_ref::<u32>(), Some(&8));
                drop(permit);
            }
        });
    }

    /// A writer pass that holds its attempt across an await, as between the marker and the
    /// commit window, and is cancelled there.
    async fn pass_then_wait(lane: SpellLane, attempt: Option<u32>, open_window: bool) {
        let mut permit = permit(&lane).await;
        let mut pass = SpellWriterPass::new(&mut permit, attempt, park, Box::new("vacant"));
        let (permit, slot) = pass.parts();
        let _window = match (open_window, slot.take()) {
            (true, Some(attempt)) => Some(permit.open_commit_window(attempt + 100, park)),
            (_, attempt) => {
                *slot = attempt;
                None
            }
        };
        std::future::pending::<()>().await;
    }

    fn poll_once<F: std::future::Future>(
        future: std::pin::Pin<&mut F>,
    ) -> std::task::Poll<F::Output> {
        future.poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    }

    async fn parked(lane: &SpellLane) -> Box<dyn Any + Send> {
        let Err(unresolved) = lane.acquire().await else {
            panic!("a cancelled writer pass keeps the lane fenced")
        };
        let (permit, attempt) = unresolved.into_resolution();
        drop(permit);
        attempt
    }

    #[test]
    fn a_cancelled_writer_pass_parks_its_attempt_or_its_marker() {
        block_on(async {
            // Aborted as a spawned task while it holds the attempt.
            let lane = lane(44);
            let task = tokio::spawn(pass_then_wait(lane.clone(), Some(9), false));
            tokio::task::yield_now().await;
            task.abort();
            assert!(task.await.is_err_and(|error| error.is_cancelled()));
            assert_eq!(parked(&lane).await.downcast_ref::<u32>(), Some(&9));
            assert!(lane.acquire().await.is_ok());

            // Dropped after the first poll while it holds no attempt: the marker reference.
            let mut future = Box::pin(pass_then_wait(lane.clone(), None, false));
            assert!(poll_once(future.as_mut()).is_pending());
            drop(future);
            assert_eq!(parked(&lane).await.downcast_ref::<&str>(), Some(&"vacant"));

            // Cancelled inside a commit window: the window's park is kept.
            let mut future = Box::pin(pass_then_wait(lane.clone(), Some(1), true));
            assert!(poll_once(future.as_mut()).is_pending());
            drop(future);
            assert_eq!(parked(&lane).await.downcast_ref::<u32>(), Some(&101));
            assert!(lane.acquire().await.is_ok());
        });
    }

    #[test]
    fn a_finished_writer_pass_parks_nothing() {
        block_on(async {
            let lane = lane(45);
            let mut permit = permit(&lane).await;
            let pass = SpellWriterPass::new(&mut permit, Some(2_u32), park, Box::new("vacant"));
            assert_eq!(pass.finish(), (Some(2), false));
            assert!(!permit.has_unresolved());
        });
    }

    #[test]
    fn a_permit_for_another_channel_is_refused() {
        block_on(async {
            let own = lane(41);
            let other = lane(42);
            let permit = permit(&own).await;
            assert!(matches!(
                permit.check_scope(other.runtime_scope()),
                Err(DurabilityError::InvalidStoredState)
            ));
            assert!(matches!(
                permit.check_stored_channel(other.world_id().as_bytes().as_slice(), &identity(42)),
                Err(DurabilityError::InvalidStoredState)
            ));
            assert!(matches!(permit.check_scope(own.runtime_scope()), Ok(())));
        });
    }

    #[test]
    fn activity_lane_separates_same_bytes_from_channel_and_other_instance() {
        block_on(async {
            let channel = lane(41);
            let instance = RuntimeScopeRefV1::Instance {
                world_id: channel.world_id(),
                instance_id: identity(41),
            };
            let other = RuntimeScopeRefV1::Instance {
                world_id: channel.world_id(),
                instance_id: identity(42),
            };
            let lane = SpellLane::for_scope(instance);
            let held = permit(&lane).await;
            assert_eq!(held.runtime_scope(), instance);
            assert!(held.channel_id().is_none());
            assert!(held.check_scope(instance).is_ok());
            assert!(held.check_scope(channel.runtime_scope()).is_err());
            assert!(held.check_scope(other).is_err());
            assert!(
                held.check_stored_channel(channel.world_id().as_bytes(), &identity(41))
                    .is_err()
            );
        });
    }

    #[test]
    fn the_lane_admits_one_holder_and_a_reload_drops_the_parked_attempt() {
        block_on(async {
            let lane = lane(41);
            let mut held = permit(&lane).await;
            let waiting =
                tokio::time::timeout(std::time::Duration::from_millis(20), lane.acquire());
            assert!(waiting.await.is_err(), "a second holder waits for the lane");
            drop(held.open_commit_window(5_u32, park));
            drop(held);
            lane.clear_after_reload().await;
            assert!(lane.acquire().await.is_ok());
        });
    }
}
