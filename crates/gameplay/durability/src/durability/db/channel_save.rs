//! The transaction of one background save of a channel: every changed owner of one part of its list.
//!
//! The unit is a set of ordered changes of the channel to which everything belongs that they could
//! depend on and that is not saved yet. An item that went from one character to another is then in
//! one transaction for both, or its new owner is saved later than the old one. The keys name every
//! character whose rows the save writes and every item that it changes, so two saves without a
//! common owner run beside each other, in one process and in several, and an owner with an
//! unanswered COMMIT waits until the outcome is known.
//!
//! The scope itself is an owner only of the save that opens its numbers. All others read the rows
//! of their scope `FOR SHARE`, and a login that counts the players of the channel writes no row of
//! a save.
//!
//! The operation takes its own locks, the recovery gate before the admission relations, so that a
//! save has the one lock order of all writers (`channel_batch/store.rs`).
use super::pass_locks::{PassKey, PassKeys};
use super::{
    DurabilityRoot, HolderCommitError, IssuedSemanticPass, LaneUse, begin_semantic_transaction,
    begin_type2_transaction, commit_holder_transaction, holder_wait_forbidden,
};
use crate::domain::{CharacterId, ItemInstanceId};
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::spell_owner_commit::{SpellLane, SpellLanePermit};
use crate::durability::{DurabilityError, HolderBusy, SqlxFailureClass};
use crate::foundation::RuntimeScopeRefV1;
use sqlx::{Postgres, Transaction};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// Longest wait for a returned connection before the spell lane is asked for again.
const RETURN_POLL: Duration = Duration::from_millis(20);

/// The owners that one save writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelSaveKeys {
    scope: RuntimeScopeRefV1,
    stream: u8,
    characters: Vec<CharacterId>,
    items: Vec<ItemInstanceId>,
}

impl ChannelSaveKeys {
    /// Both lists have to be sorted ascending and without a duplicate. Two saves that share
    /// owners would otherwise lock them in different orders.
    pub fn new(
        scope: RuntimeScopeRefV1,
        characters: Vec<CharacterId>,
        items: Vec<ItemInstanceId>,
    ) -> Result<Self, DurabilityError> {
        if !characters.is_sorted_by(|left, right| left < right)
            || !items.is_sorted_by(|left, right| left < right)
        {
            return Err(DurabilityError::InvalidConfiguration);
        }
        Ok(Self {
            scope,
            stream: 0,
            characters,
            items,
        })
    }

    /// The same save under another stream of save numbers. With several write connections each
    /// stream of a scope has its own.
    #[must_use]
    pub const fn in_stream(mut self, stream: u8) -> Self {
        self.stream = stream;
        self
    }

    #[must_use]
    pub const fn scope(&self) -> RuntimeScopeRefV1 {
        self.scope
    }

    #[must_use]
    pub fn characters(&self) -> &[CharacterId] {
        &self.characters
    }

    #[must_use]
    pub fn items(&self) -> &[ItemInstanceId] {
        &self.items
    }

    fn pass_keys(&self) -> PassKeys {
        let characters = self.characters.iter().map(|id| *id.as_bytes());
        let items = self.items.iter().map(|id| *id.as_bytes());
        let scope = (self.characters.is_empty()).then(|| PassKey::scope(self.scope));
        PassKeys::new(
            characters
                .map(PassKey::Character)
                .chain(scope)
                .chain(items.map(PassKey::Item)),
        )
    }

    fn lane(&self) -> LaneUse {
        let scope = PassKey::scope(self.scope).number();
        LaneUse::Background {
            home: scope.wrapping_add(u64::from(self.stream)),
        }
    }
}

/// How one save ended.
#[derive(Debug)]
pub enum ChannelSaveOutcome<T> {
    /// PostgreSQL acknowledged the COMMIT.
    Committed(T),
    /// Nothing of this save was written, and nothing of it can appear later. The error tells a
    /// transient refusal (repeat the save) from one that repeating cannot change.
    Refused(DurabilityError),
    /// The COMMIT was sent and its answer is not known. The next save of the same owners
    /// goes on only after the lost transaction has ended, so it reads a final answer in its rows.
    Unknown,
}

/// The statements of one save. It neither commits nor rolls back.
pub type ChannelSaveFuture<'t, T> =
    Pin<Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 't>>;

struct SaveRun<T, F> {
    operation: Option<F>,
    commit_sent: bool,
    committed: Option<T>,
    synchronous_commit: bool,
}

impl DurabilityRoot {
    /// Run one save in one transaction: wait in turn, BEGIN, `operation`, COMMIT. The operation
    /// begins with the recovery gate and [`super::lock_admission_relations`], which also takes the
    /// locks of the characters. A save that forgets it cannot commit.
    ///
    /// `deadline` bounds the wait and the transaction together; the transaction is also bounded
    /// by the ordinary pass deadline. The save waits for its connection, so it is refused at
    /// once where the caller holds a lock that forbids that wait.
    ///
    /// The save waits as a foreground owner of its own, also when a background owner calls it.
    /// It keeps one ticket until it is served: owners that asked before it go first, owners that
    /// ask after it follow. After `deadline`, or one recovery window (5 s) when that is shorter,
    /// it is refused as unavailable, and a repeated save asks anew. It takes nothing from the
    /// turns of background work. The caller bounds how often it saves (about once per interval and scope), because
    /// nothing here does.
    ///
    /// Each row the operation writes still carries its own session-generation compare: the keys
    /// give the order of saves, not the right to write.
    pub async fn run_channel_save<T, F>(
        &self,
        keys: &ChannelSaveKeys,
        deadline: Instant,
        operation: F,
    ) -> ChannelSaveOutcome<T>
    where
        T: Send + 'static,
        F: for<'t, 'c> FnOnce(&'t mut Transaction<'c, Postgres>) -> ChannelSaveFuture<'t, T>
            + Send
            + 'static,
    {
        if holder_wait_forbidden() {
            return ChannelSaveOutcome::Refused(DurabilityError::HolderBusy(HolderBusy(())));
        }
        // The check above is for the owner of the caller, so it comes first. A ticket of the
        // caller must not keep the holder from the save that it waits for.
        let save = Box::pin(self.save_once(keys, deadline, operation));
        self.without_holder_reservation(Self::with_holder_owner(save))
            .await
    }

    async fn save_once<T, F>(
        &self,
        keys: &ChannelSaveKeys,
        deadline: Instant,
        operation: F,
    ) -> ChannelSaveOutcome<T>
    where
        T: Send + 'static,
        F: for<'t, 'c> FnOnce(&'t mut Transaction<'c, Postgres>) -> ChannelSaveFuture<'t, T>
            + Send
            + 'static,
    {
        let issued = self.issue_owned_pass_by(keys.pass_keys(), keys.lane(), deadline);
        let pass = match issued.await {
            Ok(pass) => pass,
            Err(error) => return ChannelSaveOutcome::Refused(error),
        };
        let mut run = SaveRun {
            operation: Some(operation),
            commit_sent: false,
            committed: None,
            synchronous_commit: self.background_synchronous_commit,
        };
        let ended = pass.run_with_context(&mut run, |holder, deadline, run| {
            Box::pin(async move {
                let Some(operation) = run.operation.take() else {
                    return Err(DurabilityError::RootTaskFailed);
                };
                let mut transaction = begin_semantic_transaction(holder, deadline).await?;
                if !run.synchronous_commit {
                    commit_without_flush(&mut transaction).await?;
                }
                let value = operation(&mut transaction).await?;
                run.commit_sent = true;
                let answer = commit_holder_transaction(transaction, deadline).await;
                run.answered(value, answer)
            })
        });
        let ended = ended.await;
        run.outcome(ended)
    }

    /// As [`Self::run_channel_save`], for a save with item actions: BEGIN takes the audit fence
    /// that every item writer takes before all other locks. With a `lane` its permit lives from
    /// before BEGIN until the transaction has ended, and the operation gets it.
    ///
    /// What an item writer locks or counts beyond the rows of the Character that it acts for is
    /// the Ground and the corpses of its Channel. Those have the owner lock 33 of the Channel in
    /// the database, and a saver sends one save under the spell lane at a time. So the Characters
    /// are enough as owners here too.
    ///
    /// Nobody waits for a connection while he has the lane, and nobody waits for the lane while he
    /// has a connection: the players who hold the lane need one. So a busy root gives the lane
    /// back, and both are tried again.
    pub async fn run_channel_item_save<T, F>(
        &self,
        keys: &ChannelSaveKeys,
        lane: Option<&SpellLane>,
        deadline: Instant,
        operation: F,
    ) -> ChannelSaveOutcome<T>
    where
        T: Send + 'static,
        F: for<'t, 'c> FnOnce(
                &'t mut Type2Transaction<'c>,
                Option<Arc<SpellLanePermit>>,
            ) -> ChannelSaveFuture<'t, T>
            + Send
            + 'static,
    {
        if holder_wait_forbidden() {
            return ChannelSaveOutcome::Refused(DurabilityError::HolderBusy(HolderBusy(())));
        }
        let save = Box::pin(self.items_once(keys, lane, deadline, operation));
        self.without_holder_reservation(Self::with_holder_owner(save))
            .await
    }

    async fn items_once<T, F>(
        &self,
        keys: &ChannelSaveKeys,
        lane: Option<&SpellLane>,
        deadline: Instant,
        operation: F,
    ) -> ChannelSaveOutcome<T>
    where
        T: Send + 'static,
        F: for<'t, 'c> FnOnce(
                &'t mut Type2Transaction<'c>,
                Option<Arc<SpellLanePermit>>,
            ) -> ChannelSaveFuture<'t, T>
            + Send
            + 'static,
    {
        let issued = match lane {
            None => self
                .issue_owned_pass_by(keys.pass_keys(), keys.lane(), deadline)
                .await
                .map(|pass| (pass, None)),
            Some(lane) => self
                .pass_under(keys, lane, deadline)
                .await
                .map(|(pass, permit)| (pass, Some(Arc::new(permit)))),
        };
        let (pass, permit) = match issued {
            Ok(issued) => issued,
            Err(error) => return ChannelSaveOutcome::Refused(error),
        };
        let mut run = SaveRun {
            operation: Some(operation),
            commit_sent: false,
            committed: None,
            synchronous_commit: self.background_synchronous_commit,
        };
        let own = permit.clone();
        let ended = pass
            .run_with_context(&mut run, move |holder, deadline, run| {
                Box::pin(async move {
                    let Some(operation) = run.operation.take() else {
                        return Err(DurabilityError::RootTaskFailed);
                    };
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    if !run.synchronous_commit {
                        commit_without_flush(&mut tx).await?;
                    }
                    let value = operation(&mut tx, own).await?;
                    run.commit_sent = true;
                    let answer = commit_holder_transaction(tx.into_inner(), deadline).await;
                    run.answered(value, answer)
                })
            })
            .await;
        drop(permit);
        run.outcome(ended)
    }

    /// The lane and then a free connection. An unresolved commit of a spell keeps the lane until
    /// the next command or clock of the Channel has resolved it. Nothing was started then.
    ///
    /// The save takes a place in the queue for the connection before it asks for the lane and
    /// keeps it to the end, so the place gets older while others come. While it waits for the
    /// lane, the place leaves gaps. Whoever has the lane may have no place of his own: without a
    /// gap he would never get the connection from owners who always wait, nor let the lane go.
    /// He returns his connection before he lets the lane go, and that connection is then still
    /// reserved for this save. Without it the connection would be given to the next owner in the
    /// queue each time, and the save would have the lane or the connection but never both.
    ///
    /// The price: while this waits for the lane, a returned connection stays idle for up to two
    /// `IDLE_RESERVATION` (20 ms) before others get it, also he who has the lane. So there is no
    /// circle, and those who wait for the lane before this save are the only ones who come first.
    ///
    /// With several write connections the place is for a run of shared passes, and the connection
    /// is the one of the save's stream. That one is opened here without the lane.
    async fn pass_under(
        &self,
        keys: &ChannelSaveKeys,
        lane: &SpellLane,
        deadline: Instant,
    ) -> Result<(IssuedSemanticPass, SpellLanePermit), DurabilityError> {
        let _foreground = self.foreground_demand()?;
        let _place = self.holder_waiter_by(deadline);
        loop {
            let Ok(Ok(permit)) = tokio::time::timeout_at(
                deadline,
                acquire_while_attending(&self.holder_queue, lane.acquire()),
            )
            .await
            else {
                return Err(DurabilityError::HolderBusy(HolderBusy(())));
            };
            let pass = self
                .try_issue_owned_pass_by(keys.pass_keys(), keys.lane(), deadline)
                .await;
            match pass {
                Ok(pass) => return Ok((pass, permit)),
                Err(error) if error.is_holder_unavailable() && Instant::now() < deadline => {}
                Err(error) => return Err(error),
            }
            drop(permit);
            self.open_save_lane(&keys.pass_keys(), keys.lane(), deadline)
                .await;
            let now = Instant::now();
            let poll = (now + RETURN_POLL).min(deadline);
            if !self.wait_holder_turn(now, poll).await {
                // No connection is open. The worker of the root opens one.
                self.request_ready();
                self.wait_holder_retry(now, poll).await;
            }
        }
    }
}

/// Answer each offer while queued on the lane. Otherwise the ticket lapses after
/// several returns and a lane owner without a ticket can starve behind the crowd.
/// Answering leaves the idle clock alone: the lane owner can still take the
/// connection after the reservation expires. Keep one FIFO lane request throughout.
async fn acquire_while_attending<F: Future>(
    queue: &std::sync::Mutex<super::HolderQueue>,
    acquire: F,
) -> F::Output {
    let owner = super::holder_queue::current_owner();
    let Some(ready) = queue
        .lock()
        .ok()
        .and_then(|queue| queue.notification(owner))
    else {
        return acquire.await;
    };
    tokio::pin!(acquire);
    loop {
        tokio::select! {
            biased;
            result = &mut acquire => return result,
            () = ready.notified() => {
                if let Ok(mut queue) = queue.lock() {
                    queue.attending(owner);
                }
            }
        }
    }
}

/// A later durable COMMIT also writes out everything before it, so a player's action never
/// outlives the save it builds on.
async fn commit_without_flush(
    transaction: &mut Transaction<'_, Postgres>,
) -> Result<(), DurabilityError> {
    sqlx::query("SET LOCAL synchronous_commit = off")
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

impl HolderCommitError {
    /// What a failed COMMIT says to an owner that keeps the same work and can send it again.
    ///
    /// PostgreSQL answers a COMMIT also with a lost snapshot (40001), a deadlock (40P01) or a
    /// refused lock (55P03) of a deferred check. It rolled everything back, and the work itself is
    /// not at fault, so the error keeps its class instead of [`DurabilityError::CommitRejected`],
    /// which ends the work. A COMMIT without an answer stays
    /// [`DurabilityError::CommitOutcomeUnknown`].
    pub(in crate::durability) fn repeatable(self) -> DurabilityError {
        let class = match &self {
            Self::Commit(error) => Some(SqlxFailureClass::classify(error)),
            Self::BeforeCommit(_) | Self::OutcomeUnknown => None,
        };
        match (DurabilityError::from(self), class) {
            (
                DurabilityError::CommitRejected,
                Some(
                    class @ (SqlxFailureClass::RetryableStatement
                    | SqlxFailureClass::Deadlock
                    | SqlxFailureClass::ServerCondition),
                ),
            ) => DurabilityError::Database(class),
            (error, _) => error,
        }
    }
}

impl<T, F> SaveRun<T, F> {
    /// Note how the COMMIT ended. Only one without an answer leaves it open.
    fn answered(
        &mut self,
        value: T,
        answer: Result<(), HolderCommitError>,
    ) -> Result<(), DurabilityError> {
        let Err(error) = answer else {
            self.committed = Some(value);
            return Ok(());
        };
        let error = error.repeatable();
        self.commit_sent = matches!(error, DurabilityError::CommitOutcomeUnknown);
        Err(error)
    }

    fn outcome(self, ended: Result<(), DurabilityError>) -> ChannelSaveOutcome<T> {
        // An acknowledged COMMIT stays one when the return of the connection fails after it.
        if let Some(value) = self.committed {
            return ChannelSaveOutcome::Committed(value);
        }
        match ended {
            // PostgreSQL answered the COMMIT and rolled back.
            Err(
                error @ (DurabilityError::CommitRejected
                | DurabilityError::CommitTransactionTimeout),
            ) => ChannelSaveOutcome::Refused(error),
            Err(error) if !self.commit_sent => ChannelSaveOutcome::Refused(error),
            _ => ChannelSaveOutcome::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    #[test]
    fn lane_wait_answers_returns_without_extending_the_idle_reservation() {
        use super::super::holder_queue::{
            HolderQueue, HolderWaiter, IDLE_RESERVATION, OwnerKey, Turn,
        };
        use std::task::{Context, Waker};
        let queue = Arc::new(std::sync::Mutex::new(HolderQueue::default()));
        let returned = Arc::new(tokio::sync::Notify::new());
        let now = Instant::now();
        let _place =
            HolderWaiter::enqueue(&queue, &returned, now + Duration::from_secs(10)).unwrap();
        let other = OwnerKey::Place(42);
        let mut cx = Context::from_waker(Waker::noop());
        let mut waiting = std::pin::pin!(acquire_while_attending(
            &queue,
            std::future::pending::<()>()
        ));
        assert!(waiting.as_mut().poll(&mut cx).is_pending());
        for i in 0..8 {
            let at = now + IDLE_RESERVATION * (3 * i);
            queue.lock().unwrap().returned(at);
            assert!(waiting.as_mut().poll(&mut cx).is_pending());
            let mut queue = queue.lock().unwrap();
            assert_eq!(queue.turn(other, at), Turn::Kept);
            assert_eq!(queue.turn(other, at + IDLE_RESERVATION * 2), Turn::Free);
            queue.taken();
        }
    }

    fn scope() -> RuntimeScopeRefV1 {
        RuntimeScopeRefV1::Channel {
            world_id: WorldId::decode(&id(1)).unwrap(),
            channel_id: ChannelId::decode(&id(2)).unwrap(),
        }
    }

    fn id(last: u8) -> [u8; 16] {
        let mut bytes = [0_u8; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = last;
        bytes
    }

    fn character(last: u8) -> CharacterId {
        CharacterId::from_bytes(id(last)).unwrap()
    }

    fn ended(
        commit_sent: bool,
        committed: Option<u8>,
        result: Result<(), DurabilityError>,
    ) -> ChannelSaveOutcome<u8> {
        SaveRun::<u8, ()> {
            operation: None,
            commit_sent,
            committed,
            synchronous_commit: true,
        }
        .outcome(result)
    }

    #[test]
    fn keys_have_one_order_and_no_duplicate() {
        let item = |last| ItemInstanceId::from_bytes(id(last)).unwrap();
        assert!(ChannelSaveKeys::new(scope(), vec![character(1), character(2)], vec![]).is_ok());
        assert!(ChannelSaveKeys::new(scope(), vec![character(2), character(1)], vec![]).is_err());
        assert!(ChannelSaveKeys::new(scope(), vec![character(1), character(1)], vec![]).is_err());
        assert!(ChannelSaveKeys::new(scope(), vec![], vec![item(4), item(3)]).is_err());
        assert!(ChannelSaveKeys::new(scope(), vec![], vec![item(3), item(3)]).is_err());
    }

    #[test]
    fn only_a_commit_without_an_answer_is_unknown() {
        assert!(matches!(
            ended(false, None, Err(DurabilityError::RootPassDeadlineExceeded)),
            ChannelSaveOutcome::Refused(DurabilityError::RootPassDeadlineExceeded)
        ));
        assert!(matches!(
            ended(true, None, Err(DurabilityError::CommitRejected)),
            ChannelSaveOutcome::Refused(DurabilityError::CommitRejected)
        ));
        assert!(matches!(
            ended(true, None, Err(DurabilityError::CommitTransactionTimeout)),
            ChannelSaveOutcome::Refused(DurabilityError::CommitTransactionTimeout)
        ));
        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            assert!(matches!(
                ended(true, None, Err(error)),
                ChannelSaveOutcome::Unknown
            ));
        }
        assert!(matches!(
            ended(true, Some(7), Err(DurabilityError::InvalidStoredState)),
            ChannelSaveOutcome::Committed(7)
        ));
    }

    /// PostgreSQL answered these COMMITs and wrote nothing. The save stays and is sent again.
    #[test]
    fn a_passing_failure_of_the_commit_keeps_its_class() {
        let answered = |code| {
            let mut run = SaveRun::<u8, ()> {
                operation: None,
                commit_sent: true,
                committed: None,
                synchronous_commit: true,
            };
            let error = sqlx::Error::Database(Box::new(Raised(code)));
            let ended = run.answered(7, Err(HolderCommitError::Commit(error)));
            run.outcome(ended)
        };
        for (code, class) in [
            ("40001", SqlxFailureClass::ServerCondition),
            ("40P01", SqlxFailureClass::Deadlock),
            ("55P03", SqlxFailureClass::RetryableStatement),
        ] {
            assert!(
                matches!(
                    answered(code),
                    ChannelSaveOutcome::Refused(DurabilityError::Database(kept)) if kept == class
                ),
                "{code}"
            );
        }
        assert!(matches!(
            answered("23514"),
            ChannelSaveOutcome::Refused(DurabilityError::CommitRejected)
        ));
        for code in ["40003", "08006"] {
            assert!(
                matches!(answered(code), ChannelSaveOutcome::Unknown),
                "{code}"
            );
        }
    }

    #[derive(Debug)]
    struct Raised(&'static str);

    impl std::fmt::Display for Raised {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("raised")
        }
    }

    impl std::error::Error for Raised {}

    impl sqlx::error::DatabaseError for Raised {
        fn message(&self) -> &str {
            "raised"
        }

        fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
            Some(self.0.into())
        }

        fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
            self
        }

        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }
    }
}
