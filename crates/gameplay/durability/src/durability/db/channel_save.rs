//! The transaction of one background save of a channel: every changed owner of its scope at once.
//!
//! The unit is a consistent prefix of the ordered changes of the channel, never one character
//! alone. An item that went from one character to another is then in one transaction for both, or
//! its new owner is saved later than the old one. The keys always name the scope, so with several
//! write connections all saves of one scope use one connection, in the order of their calls, and
//! a scope with an unanswered COMMIT waits until the outcome is known. A save of one character
//! without its scope cannot be expressed here.
use super::pass_locks::{PassKey, PassKeys};
use super::{
    DurabilityRoot, HolderCommitError, LaneUse, begin_semantic_transaction,
    commit_holder_transaction, holder_wait_forbidden, lock_admission_relations,
};
use crate::domain::{CharacterId, ItemInstanceId};
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::RuntimeScopeRefV1;
use sqlx::{Postgres, Transaction};
use std::future::Future;
use std::pin::Pin;
use tokio::time::Instant;

/// The owners that one save writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelSaveKeys {
    scope: RuntimeScopeRefV1,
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
            characters,
            items,
        })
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
        PassKeys::new(
            characters
                .map(PassKey::Character)
                .chain([PassKey::scope(self.scope)])
                .chain(items.map(PassKey::Item)),
        )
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
    /// The COMMIT was sent and its answer is not known. The next save of the same scope starts
    /// only after the lost server process has ended, so it reads a final answer in its own rows.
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
    /// Run one save in one transaction: wait in turn, BEGIN, the locks of the scope and of its
    /// characters, `operation`, COMMIT.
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
        let issued = self.issue_owned_pass_by(keys.pass_keys(), LaneUse::Background, deadline);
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
                    // A later durable COMMIT also writes out everything before it, so a player's
                    // action never outlives the save it builds on.
                    sqlx::query("SET LOCAL synchronous_commit = off")
                        .execute(&mut *transaction)
                        .await?;
                }
                lock_admission_relations(&mut transaction).await?;
                let value = operation(&mut transaction).await?;
                run.commit_sent = true;
                match commit_holder_transaction(transaction, deadline).await {
                    Ok(()) => {
                        run.committed = Some(value);
                        Ok(())
                    }
                    Err(HolderCommitError::BeforeCommit(error)) => {
                        run.commit_sent = false;
                        Err(error)
                    }
                    Err(error) => Err(error.into()),
                }
            })
        });
        let ended = ended.await;
        run.outcome(ended)
    }
}

impl<T, F> SaveRun<T, F> {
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
    use crate::domain::{ChannelId, WorldId};

    fn scope() -> RuntimeScopeRefV1 {
        RuntimeScopeRefV1::Channel {
            world_id: WorldId::from_bytes(id(1)).unwrap(),
            channel_id: ChannelId::from_bytes(id(2)).unwrap(),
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
}
