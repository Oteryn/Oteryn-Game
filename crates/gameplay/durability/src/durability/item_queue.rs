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
use super::item_loop_move::LoopGroundItem;
use super::item_mint_audit::Type2Transaction;
use super::item_transfer::CurrentCharacterItemFence;
use super::item_transfer::queued::CorpseCopy;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_owner_commit::{SpellLane, SpellLanePermit};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use std::collections::BTreeSet;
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
    /// The spell lane of the Channel, for an action that asked for it. Taken before BEGIN and
    /// kept until the transaction has ended.
    pub lane: Option<Arc<SpellLanePermit>>,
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

/// A corpse that everybody sees before it is saved.
#[derive(Debug)]
pub struct NewCorpse {
    /// What it holds until somebody takes from it.
    pub copy: Arc<CorpseCopy>,
    /// The Ground cell under it.
    pub cell: Vec<u8>,
}

/// One entry of the list.
#[derive(Clone)]
pub struct QueuedItem {
    /// The transaction id of the action, which its receipt carries.
    pub id: [u8; 16],
    pub session: SaveSession,
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    /// Every item instance the action reads, changes or makes, and every container it takes from
    /// or puts into. When the action is refused, everything later with one of them goes too.
    pub touches: Vec<[u8; 16]>,
    /// What no other action of the same physical transaction may touch, see [`GroupKeys`].
    pub keys: Vec<[u8; 16]>,
    /// The spell lane that the action needs. Such an action is a save of its own.
    pub lane: Option<SpellLane>,
    /// The item that the action puts on the Ground, as everybody sees it from now on.
    pub ground: Option<Arc<LoopGroundItem>>,
    /// The unsaved drop that the action takes from the Ground, as it was shown until now.
    pub lifted: Option<Arc<LoopGroundItem>>,
    /// The corpse that the action makes. All loot out of it names it and is saved behind it.
    pub corpse: Option<Arc<NewCorpse>>,
    /// The action changes nothing that the copy of the carried items names, see
    /// [`QueuedItem::beside_the_carried`].
    pub beside: bool,
    pub write: Arc<dyn QueuedItemWrite>,
}

impl fmt::Debug for QueuedItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueuedItem")
            .field("id", &self.id)
            .field("session", &self.session)
            .field("touches", &self.touches)
            .field("keys", &self.keys)
            .field("alone", &self.lane.is_some())
            .field("write", &self.write)
            .finish_non_exhaustive()
    }
}

impl QueuedItem {
    /// An action of the session and scope that `fence` names. It changes everything it touches.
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
            keys: touches.clone(),
            touches,
            lane: None,
            ground: None,
            lifted: None,
            corpse: None,
            beside: false,
            write,
        }
    }

    /// The action changes only items that the copy of the carried items does not name, as what
    /// lies in a worn quiver. That copy may be read from the store while the action waits.
    #[must_use]
    pub const fn beside_the_carried(mut self) -> Self {
        self.beside = true;
        self
    }

    /// The action moves the equipment revision of its Character as well. The Character stands for
    /// that row.
    #[must_use]
    pub fn changing_equipment(mut self) -> Self {
        self.keys.push(*self.session.character.as_bytes());
        self
    }

    /// The action changes only `items`. Everything else it touches is read.
    #[must_use]
    pub fn changing_only(mut self, items: Vec<[u8; 16]>) -> Self {
        self.keys = items;
        self
    }

    /// The action permutes the entries of a container as well. `game_item_container_sort_receipts`
    /// takes one permutation for each physical transaction (migration 0299), so the next one ends
    /// the group. What stands before it still shares one.
    #[must_use]
    pub fn sorting_a_container(mut self) -> Self {
        self.keys.push(SORT_KEY);
        self
    }

    /// The action takes time from an item as well. `game_item_timed_state_writes` has one row for
    /// each physical transaction (migration 0058), so the next one ends the group.
    #[must_use]
    pub fn taking_time(mut self) -> Self {
        self.keys.push(TIME_KEY);
        self
    }
}

impl QueuedItem {
    /// The action changes a row of the Ground or of a corpse. Their owner lock (advisory key 33)
    /// is only taken under the spell lane of the Channel, so the saver takes `lane` for this
    /// action. It is never held for a group: the action is saved alone, and the players wait for
    /// the lane as long as for one action that commits by itself.
    #[must_use]
    pub fn alone_under(mut self, lane: SpellLane) -> Self {
        self.lane = Some(lane);
        self
    }

    /// The action puts `item` on the Ground.
    #[must_use]
    pub fn dropping(mut self, item: LoopGroundItem) -> Self {
        self.ground = Some(Arc::new(item));
        self
    }

    /// The action makes `corpse`.
    #[must_use]
    pub fn with_corpse(mut self, corpse: NewCorpse) -> Self {
        self.corpse = Some(Arc::new(corpse));
        self
    }

    /// The action takes `drop` from the Ground. An entry before this one put it there, and both
    /// name the item, so the pickup is never saved without the drop.
    #[must_use]
    pub fn lifting(mut self, drop: Arc<LoopGroundItem>) -> Self {
        self.lifted = Some(drop);
        self
    }
}

/// Stands for the one permutation of a transaction. No UUIDv7, so no item has it.
const SORT_KEY: [u8; 16] = *b"container-sort-1";
/// As [`SORT_KEY`], for the one time that a transaction takes.
const TIME_KEY: [u8; 16] = *b"item-time-taken1";

/// Which actions may share one physical transaction.
///
/// The guards of the item tables run when their constraints are checked, and the store checks them
/// after every action of a group ([`super::channel_batch::ChannelSave`]). So each receipt meets the
/// rows exactly as its own action left them, as if it stood alone. What is left are the proofs that
/// hold one row for the whole transaction. For uses, fluids and carried moves they were read in
/// their last definition, and these keys follow from them:
///
/// - an item that an action changes. Its row version is proven by the one receipt of this
///   transaction that names it (`game_item_instance_change_proven`,
///   `game_item_use_consistency_guard`, `game_item_loop_line_proven`,
///   `game_item_fluid_state_proven`), and a loop line of the item in this transaction switches its
///   other proofs off (`game_item_loop_line_current`);
/// - the equipment row of a Character, which one receipt moves by one revision
///   (`game_item_use_consistency_guard` with a worn source, `game_equipment_state_proven`);
/// - the permutation of a container, of which a transaction has one
///   ([`QueuedItem::sorting_a_container`]);
/// - the time taken from an item, of which a transaction has one as well
///   ([`QueuedItem::taking_time`]).
///
/// A container that is only on the way to an item is read and not changed, so any number of
/// actions may share it. It is a key of the action that moves the container itself.
#[derive(Debug, Default)]
pub struct GroupKeys {
    keys: BTreeSet<[u8; 16]>,
    touched: BTreeSet<[u8; 16]>,
}

impl GroupKeys {
    /// Add `item` when it may share the transaction of all the others. `false` adds nothing.
    pub fn add(&mut self, item: &QueuedItem) -> bool {
        let apart = item
            .keys
            .iter()
            .all(|key| !self.keys.contains(key) && !self.touched.contains(key))
            && item.touches.iter().all(|item| !self.keys.contains(item));
        if apart {
            self.keys.extend(&item.keys);
            self.touched.extend(&item.touches);
        }
        apart
    }
}
