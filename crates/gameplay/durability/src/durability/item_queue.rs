//! One item action that waits in the list of a Channel and is committed behind the game
//! (channel memory save design 8.3).
//!
//! The action is one of the ordinary item transactions with every fence, guard, receipt and audit
//! event it always had. What differs is the time: the player was answered from memory, so
//! everything the transaction needs was fixed at that moment. The ids of the transaction, of its
//! event and of every new item are part of the entry, and so are the values the action was planned
//! from. The writer compares them with the stored rows under its locks and refuses when one
//! differs. It never plans again, because memory already shows the first plan.
use super::DurabilityError;
use super::channel_batch::SaveSession;
use super::item_mint_audit::Type2Transaction;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

/// Why a queued action was not written. The transaction is rolled back.
#[derive(Debug)]
pub enum QueuedItemError {
    /// The database did not do its part. Whether a repeat may pass depends on the error.
    Unavailable(DurabilityError),
    /// The stored state is not the one the action was planned from, or a rule refuses it.
    Refused,
}

impl From<DurabilityError> for QueuedItemError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<sqlx::Error> for QueuedItemError {
    fn from(error: sqlx::Error) -> Self {
        Self::Unavailable(error.into())
    }
}

/// What the saver proves for the writer in the same transaction.
pub struct QueuedWriteContext {
    /// Compared with the stored fence already, under its lock.
    pub recovery: CharacterRecoveryFenceV1,
    pub node: NodeIncarnationProof,
    /// The session of the action with its present connection.
    pub fence: CurrentCharacterItemFence,
}

pub type QueuedFuture<'t> = Pin<Box<dyn Future<Output = Result<(), QueuedItemError>> + Send + 't>>;

/// The statements of one item action.
///
/// `Ok` means that the transaction now holds the complete action, or that an earlier send of the
/// same action committed it. The second case must be proven by the receipt with the ids and the
/// binding of this action, read under a lock that an earlier send also held until its end.
pub trait QueuedItemWrite: fmt::Debug + Send + Sync {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t>;
}

/// One entry of the list.
#[derive(Debug, Clone)]
pub struct QueuedItem {
    /// The transaction id of the action, which its receipt carries.
    pub id: [u8; 16],
    pub session: SaveSession,
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    /// Every item instance the action reads, changes or makes, and every container it takes from
    /// or puts into. When the action is refused, everything later with one of them goes too.
    pub touches: Vec<[u8; 16]>,
    pub write: Arc<dyn QueuedItemWrite>,
}

impl QueuedItem {
    /// An action of the session and scope that `fence` names.
    #[must_use]
    pub fn new(
        id: [u8; 16],
        fence: &CurrentCharacterItemFence,
        touches: Vec<[u8; 16]>,
        write: Arc<dyn QueuedItemWrite>,
    ) -> Self {
        Self {
            id,
            session: SaveSession::of(fence),
            scope: fence.runtime_scope,
            generation: fence.scope_ownership_generation,
            touches,
            write,
        }
    }
}
