//! DUR-03 TRANSFER from Ground into the equipped main backpack (B3 decision
//! `B3-INVENTORY-DESTINATION-CAPACITY-STACKS-V1`, D80-D83; child B3-1), and
//! (child D3-4, decisions D133/D134) from a live corpse's container into the
//! same destinations.
//!
//! The source family is derived from the durable state of the source item,
//! never from the request: a live Ground item, or a direct entry of a live
//! corpse container. A corpse entry is gated by the D133 exclusivity window:
//! during `[materialized_at, materialized_at + 10 s)` only the corpse's
//! captured top-damage Character may take it out
//! ([`ItemTransferRefusal::CorpseExclusiveWindow`]), judged by the database
//! clock here and again, authoritatively, by the commit-time database guard.
//! The corpse `ItemInstance` itself is never a legal source, whatever it
//! holds ([`ItemTransferRefusal::CorpseNotPickupable`]).
//!
//! This component owns durable admission, application, idempotency and
//! reconciliation. It does not prove that the player command was legitimately
//! ingested (the runtime owner's FND-02 `CommandIngress` holds the pending
//! [`CommandRef`]) nor resolve the item definition facts from Content: the
//! caller supplies [`ItemDefinitionFacts`] from the current compatible
//! Content, and this component checks them against the stored items.
//!
//! Destinations (D80): the character's CharacterEquipment `container` slot
//! (a canonical container whose definition declares a complete `container`-slot
//! equip pattern, into an empty slot) and direct entries of the item in that
//! slot, the main backpack. An entry's placement ordinal is the highest
//! existing ordinal plus one, taken under the `character_root` row lock; the
//! display order is newest first and nothing is renumbered.
//!
//! Capacity (D81): an entry-placing TRANSFER needs
//! `current_entry_count < definition_capacity`. Weight (B3-3, BAGS0 §7): a
//! TRANSFER into the character also needs the carried weight (every equipped
//! item and the main backpack tree, re-read and locked at commit) plus the
//! complete incoming tree weight to stay within the Character's
//! derived capacity; weights come from the [`ItemWeightLookup`] of the admitted
//! Content generation bound in the request, and an unknown weight is refused.
//! Stacks (D82): the stack maximum is the definition's proven value or 100,
//! never above 100; an unknown stack class is refused. Merge (D83): the
//! receiver is the compatible stack with room and the highest ordinal; full
//! merge retires the source, top-up keeps the remainder in a new entry, and
//! a top-up with no free entry is refused with nothing moved.
//!
//! Lifecycle of one logical TRANSFER, keyed by its full CommandRef:
//! 1. [`DurabilityRoot::freeze_item_transfer`] validates the intent, checks the
//!    complete current fence and that the TRANSFER is admissible now, then
//!    reserves TransactionId, EventId, the trusted timestamp and a zero
//!    DUR03-RL-08 budget in its own transaction. A refusal writes nothing.
//! 2. [`DurabilityRoot::commit_item_transfer`] re-checks the fence, rereads
//!    the authoritative before-state under the `character_root` row lock,
//!    materializes the plan and the exact event bytes, and commits every item,
//!    location, receipt and audit row together. After a proven non-commit the
//!    same TransactionId may re-materialize for the same intent (DUR-03
//!    §23.2); after commit the receipt and event bytes are terminal.
//! 3. [`DurabilityRoot::reconcile_item_transfer`] reads the receipt after an
//!    unknown outcome under the current recovery fence.
//!
//! The fence is the Character XP writer's complete fence with the CommandRef
//! in place of the XP occurrence (CHARACTER-REVISION-ITEM-TRANSACTION-
//! COMPOSITION-V1): recovery fence and admission-relation locks, the cause
//! lock and replay, then the reconnect-session row, the runtime-scope
//! assignment and current node incarnation, and the admission guards; the
//! CommandRef's GameSession is the fenced one and the fenced scope owns the
//! source Ground. `CharacterRevision` is never read as a fence nor written.

use super::character_authority::{
    ReconciledCharacterAuthority, SERVER_BUILD_ID, assert_recovery_fence,
};
use super::db::{
    FinalSemanticPass, begin_semantic_transaction, begin_type2_transaction,
    commit_semantic_transaction, lock_admission_relations,
};
use super::item_loop_move::first_move_decay;
use super::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, TypedDefinitionRef, decode_ground_scope,
    ground_scope_columns, uuid_text,
};
use super::item_mint_audit::{
    self as mint_audit, AuditError, ITEM_LIFECYCLE_LIVE, OneItemGroundV1, OneItemStateV1,
    OneItemTypedDefinitionRevisionV1, RL08_RETRY_WORK_UNITS_MAX, SelectedType2Tuple,
};
use super::item_transfer_audit::{
    self as audit, GROUND_PICKUP_TYPED_CAUSE, ITEM_LIFECYCLE_RETIRED, OneItemCommandRefV1,
    OneItemContainerEntryV1, OneItemCorpseSourceV1, OneItemInventoryV1, OneItemReceiverV1,
    OneItemTransferCauseV1, OneItemTransferV1, TransferEventIdentity,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_owner_commit::SpellLanePermit;
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::domain::CharacterId;
use crate::durability::db::commit_semantic_read;
use crate::foundation::{
    ChannelId, CommandRef, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
    ScopeOwnershipGeneration, WorldId,
};
mod container_slot_tree;
pub mod queued;

use sha2::{Digest, Sha256};
use sqlx::Row;

pub use super::item_transfer_audit::TransferShape;

type Result<T> = std::result::Result<T, ItemTransferError>;
type Pass<T> = std::result::Result<std::result::Result<T, ItemTransferError>, DurabilityError>;
const INTENT_BINDING_VERSION: u8 = 2;
const EVENT_TYPE_ID: i64 = mint_audit::EVENT_TYPE_ID as i64;

pub use oteryn_gameplay_items::item_transfer::*;

/// Current gameplay authority supplied by the runtime owner at commit time.
/// Unlike the XP fence it carries no `expected_character_revision`: an
/// inventory-only TRANSFER neither reads nor advances CharacterRevision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentCharacterItemFence {
    pub character_id: CharacterId,
    pub game_session_id: GameSessionId,
    pub connection_generation: ConnectionGeneration,
    pub character_lease_generation: u64,
    pub runtime_scope: RuntimeScopeRefV1,
    pub scope_ownership_generation: ScopeOwnershipGeneration,
}

pub use crate::domain::item_definition::ItemStackClass;

/// Same admitted Content generation, resolved by the real producer, never a client revision.
pub trait ItemWeightLookup: Send + Sync {
    fn generation_digest(&self) -> [u8; 32];
    /// Live Premium authority for the account read from the locked Character root.
    /// Content-only callers have no authority to activate Wheel capacity.
    fn wheel_premium_current(&self, _account: [u8; 16]) -> bool {
        false
    }
    /// Whether the runtime currently excludes this exact Featherweight occurrence.
    /// Evaluate the live gate when using the budget from the fenced SQL read.
    fn imbuement_suspended(&self, _occurrence: &str) -> bool {
        false
    }
    fn weight_of(
        &self,
        definition: &TypedDefinitionRef,
    ) -> std::result::Result<u32, ItemWeightRefused>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemWeightRefused {
    Unknown,
    DefinitionMismatch,
}

pub use crate::domain::item_definition::ItemDefinitionFacts;

fn destination_kind(destination: ItemTransferDestination) -> i16 {
    match destination {
        ItemTransferDestination::ContainerSlot => 1,
        ItemTransferDestination::MainBackpack => 2,
    }
}

/// Complete semantic intent of one player TRANSFER.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTransferRequest {
    pub weight_generation_digest: [u8; 32],
    /// The actual FND-02 CommandRef; the DUR-03 cause of this TRANSFER.
    pub command: CommandRef,
    pub source_item_instance_id: [u8; 16],
    pub destination: ItemTransferDestination,
    /// Facts of the moved item's definition (and of any receiver stack).
    pub item: ItemDefinitionFacts,
    /// Facts of the main backpack's definition; `MainBackpack` only.
    pub backpack: Option<ItemDefinitionFacts>,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
}

/// Terminal committed result of one CommandRef.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedItemTransfer {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub envelope_sha256: [u8; 32],
    pub shape: TransferShape,
    pub source_item_instance_id: [u8; 16],
    pub source_quantity_before: u32,
    pub source_quantity_after: u32,
    pub receiver: Option<TransferReceiver>,
    /// The new entry of the source (NewEntry, TopUp).
    pub destination: Option<ContainerEntryPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemTransferOutcome {
    Committed(CommittedItemTransfer),
    /// The CommandRef already transferred; this is its original result.
    AlreadyCommitted(CommittedItemTransfer),
}

#[derive(Debug)]
pub enum ItemTransferError {
    /// Malformed or oversize input; never truncated.
    InvalidInput,
    /// A registered DUR-03 ceiling (including RL-08) was exceeded.
    CapacityExceeded,
    /// A current recovery, session, lease, scope, node or binding fence
    /// rejected the TRANSFER.
    AuthorityRejected,
    /// The TRANSFER is not admissible in the current state.
    Refused(ItemTransferRefusal),
    /// The CommandRef was already used with a different intent.
    ConflictingCause,
    /// A frozen identity is bound to a different cause.
    ConflictingCandidate,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for ItemTransferError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<AuditError> for ItemTransferError {
    fn from(error: AuditError) -> Self {
        match error {
            AuditError::InvalidInput => Self::InvalidInput,
            AuditError::CapacityExceeded => Self::CapacityExceeded,
        }
    }
}

impl std::fmt::Display for ItemTransferError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid item TRANSFER input"),
            Self::CapacityExceeded => formatter.write_str("item TRANSFER capacity exceeded"),
            Self::AuthorityRejected => formatter.write_str("item TRANSFER authority rejected"),
            Self::Refused(reason) => write!(formatter, "item TRANSFER refused: {reason:?}"),
            Self::ConflictingCause => {
                formatter.write_str("TRANSFER command was reused with different semantics")
            }
            Self::ConflictingCandidate => {
                formatter.write_str("TRANSFER identity is bound to a different command")
            }
            Self::Unavailable(error) => {
                write!(formatter, "item TRANSFER storage is unavailable: {error:?}")
            }
        }
    }
}

impl std::error::Error for ItemTransferError {}

/// Frozen candidate of one logical TRANSFER: a process-local view of its
/// durable reservation. Deliberately not `Clone`.
#[derive(Debug)]
pub struct ItemTransferCandidate {
    request: ItemTransferRequest,
    character_id: CharacterId,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    intent_binding: [u8; 33],
    work_units_used: u8,
}

impl ItemTransferCandidate {
    #[must_use]
    pub const fn transaction_id(&self) -> &[u8; 16] {
        &self.transaction_id
    }
    #[must_use]
    pub const fn event_id(&self) -> &[u8; 16] {
        &self.event_id
    }
    #[must_use]
    pub const fn occurred_at_unix_ms(&self) -> i64 {
        self.occurred_at_unix_ms
    }
    #[must_use]
    pub const fn work_units_used(&self) -> u8 {
        self.work_units_used
    }
}

fn transfer_shape(plan: &TransferPlan) -> TransferShape {
    match plan {
        TransferPlan::ContainerSlot => TransferShape::ContainerSlot,
        TransferPlan::NewEntry { .. } => TransferShape::NewEntry,
        TransferPlan::FullMerge { .. } => TransferShape::FullMerge,
        TransferPlan::TopUp { .. } => TransferShape::TopUp,
    }
}

/// Owned copy of the frozen candidate moved into one database pass.
struct FrozenTransfer {
    request: ItemTransferRequest,
    character_id: CharacterId,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    intent_binding: [u8; 33],
}

impl FrozenTransfer {
    fn of(candidate: &ItemTransferCandidate) -> Self {
        Self {
            request: candidate.request.clone(),
            character_id: candidate.character_id,
            transaction_id: candidate.transaction_id,
            event_id: candidate.event_id,
            occurred_at_unix_ms: candidate.occurred_at_unix_ms,
            intent_binding: candidate.intent_binding,
        }
    }
}

/// The corpse container entry a source item currently occupies (D3-4).
#[derive(PartialEq)]
struct CorpseEntrySource {
    corpse_item_instance_id: [u8; 16],
    placement_ordinal: u64,
}

/// The source item with the Ground that is its scope authority: its own
/// Ground, or (`corpse` present) its parent corpse's Ground.
#[derive(PartialEq)]
struct SourceRow {
    item: InventoryItem,
    world_id: [u8; 16],
    ground: OneItemGroundV1,
    corpse: Option<CorpseEntrySource>,
    /// KEY-1: the instance's immutable key number, 0 for a non-key.
    key_number: u32,
}

struct Admitted {
    plan: TransferPlan,
    source: SourceRow,
    tree: Option<container_slot_tree::Tree>,
}

impl DurabilityRoot {
    /// Validate the intent and reserve the logical TRANSFER of this CommandRef,
    /// or resume its reservation with the same identities and budget. A new
    /// reservation, and the resumption of one without a receipt, require the
    /// complete current fence and a TRANSFER admissible now; a refusal writes
    /// nothing. This grants nothing and moves nothing.
    pub async fn freeze_item_transfer(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemTransferRequest,
        weights: &dyn ItemWeightLookup,
    ) -> Result<ItemTransferCandidate> {
        validate_request(&request)?;
        let intent_binding = intent_binding(&request, fence.character_id)?;
        let legacy_binding = legacy_intent_binding(&request, fence.character_id)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        let node = node.clone();
        let mut context = weights;
        let (request, reservation, intent_binding) = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, weights| {
                Box::pin(async move {
                    let weights = *weights;
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    lock_cause(&mut tx, request.command).await?;
                    if let Some(row) = load_reservation(&mut tx, request.command).await? {
                        let stored: Vec<u8> = row.try_get("intent_binding")?;
                        let terminal = load_receipt(&mut tx, request.command).await?.is_some();
                        let replay_legacy = terminal && stored == legacy_binding;
                        if stored != intent_binding && !replay_legacy {
                            return Ok(Err(ItemTransferError::ConflictingCause));
                        }
                        let binding: [u8; 33] = stored
                            .try_into()
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        let reservation = decode_reservation(&row)?;
                        if !terminal
                            && let Err(error) =
                                admit(&mut tx, &node, &fence, &request, &reservation, weights)
                                    .await?
                        {
                            return Ok(Err(error));
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok((request, reservation, binding)));
                    }
                    let row = sqlx::query(
                        "SELECT game_character_uuid_v7()::text AS transaction_id, \
                                game_character_uuid_v7()::text AS event_id, \
                                floor(extract(epoch FROM statement_timestamp())*1000)::bigint \
                                  AS occurred_at",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    let reservation = Reservation {
                        character_id: fence.character_id,
                        scope: fence.runtime_scope,
                        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
                        event_id: uuid_text(row.try_get("event_id")?)?,
                        occurred_at_unix_ms: row.try_get("occurred_at")?,
                        work_units_used: 0,
                    };
                    if let Err(error) =
                        admit(&mut tx, &node, &fence, &request, &reservation, weights).await?
                    {
                        return Ok(Err(error));
                    }
                    insert_reservation(&mut tx, &request, &intent_binding, &reservation).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok((request, reservation, intent_binding)))
                })
            })
            .await??;
        Ok(ItemTransferCandidate {
            request,
            character_id: reservation.character_id,
            transaction_id: reservation.transaction_id,
            event_id: reservation.event_id,
            occurred_at_unix_ms: reservation.occurred_at_unix_ms,
            intent_binding,
            work_units_used: reservation.work_units_used,
        })
    }

    /// Durably charge one DUR03-RL-08 work unit to the reservation in its own
    /// committed transaction before the pass does any work.
    /// The holder stays checked out for the one pass the unit pays for, so a queued
    /// waiter cannot take it in between and leave the unit spent on nothing.
    async fn charge_item_transfer_work_unit(
        &self,
        recovery: CharacterRecoveryFenceV1,
        candidate: &mut ItemTransferCandidate,
    ) -> Result<FinalSemanticPass> {
        if candidate.work_units_used >= RL08_RETRY_WORK_UNITS_MAX {
            return Err(ItemTransferError::CapacityExceeded);
        }
        let command = candidate.request.command;
        let transaction_id = candidate.transaction_id;
        let charged = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_then_keep(&mut (), move |holder, deadline, _| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let used = sqlx::query(
                        "UPDATE game_item_transfer_reservations \
                            SET work_units_used = work_units_used + 1 \
                          WHERE game_session_id = encode($1,'hex')::uuid \
                            AND command_id = $2::text::numeric(20,0) \
                            AND transaction_id = encode($3,'hex')::uuid \
                            AND work_units_used < $4 RETURNING work_units_used",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .bind(transaction_id.as_slice())
                    .bind(i16::from(RL08_RETRY_WORK_UNITS_MAX))
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(used) = used else {
                        let reserved = sqlx::query(
                            "SELECT 1 FROM game_item_transfer_reservations \
                              WHERE game_session_id = encode($1,'hex')::uuid \
                                AND command_id = $2::text::numeric(20,0) \
                                AND transaction_id = encode($3,'hex')::uuid",
                        )
                        .bind(command.game_session_id().as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .bind(transaction_id.as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                        return Ok(Err(if reserved.is_some() {
                            ItemTransferError::CapacityExceeded
                        } else {
                            ItemTransferError::ConflictingCandidate
                        }));
                    };
                    let used = u8::try_from(used.try_get::<i16, _>("work_units_used")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(used))
                })
            })
            .await?;
        match charged {
            Ok((used, pass)) => {
                candidate.work_units_used = used;
                Ok(pass)
            }
            Err(ItemTransferError::CapacityExceeded) => {
                candidate.work_units_used = RL08_RETRY_WORK_UNITS_MAX;
                Err(ItemTransferError::CapacityExceeded)
            }
            Err(error) => Err(error),
        }
    }

    /// Commit one frozen TRANSFER. A CommandRef that already transferred
    /// returns its original result under the current recovery fence without
    /// reacquiring session authority; a changed intent conflicts. A new
    /// TRANSFER commits only under the complete current fence and with the
    /// authoritative before-state admitting it.
    ///
    /// `permit` is the Spell lane of the fenced Channel (SPELL-LOCK-2 §1.2): the source Ground
    /// row's owner-lock trigger takes advisory key 33, so the lane is held from before `begin`
    /// to the end of the transaction.
    pub async fn commit_item_transfer(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut ItemTransferCandidate,
        weights: &dyn ItemWeightLookup,
    ) -> Result<ItemTransferOutcome> {
        permit.check_scope(fence.runtime_scope)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        let pass = self
            .charge_item_transfer_work_unit(recovery.clone(), candidate)
            .await?;
        let frozen = FrozenTransfer::of(candidate);
        let node = node.clone();
        let mut context = (permit, weights);

        pass.run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                let (permit, weights) = *context;
                let mut tx = begin_type2_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                let command = frozen.request.command;
                lock_cause(&mut tx, command).await?;

                if let Some(row) = load_receipt(&mut tx, command).await? {
                    let stored: Vec<u8> = row.try_get("intent_binding")?;
                    if stored != frozen.intent_binding {
                        return Ok(Err(ItemTransferError::ConflictingCause));
                    }
                    let committed = decode_receipt(&row)?;
                    tx.commit(deadline).await?;
                    return Ok(Ok(ItemTransferOutcome::AlreadyCommitted(committed)));
                }

                let Some(row) = load_reservation(&mut tx, command).await? else {
                    return Ok(Err(ItemTransferError::ConflictingCandidate));
                };
                let stored: Vec<u8> = row.try_get("intent_binding")?;
                if stored != frozen.intent_binding {
                    return Ok(Err(ItemTransferError::ConflictingCause));
                }
                let reservation = decode_reservation(&row)?;
                if reservation.transaction_id != frozen.transaction_id
                    || reservation.event_id != frozen.event_id
                    || reservation.occurred_at_unix_ms != frozen.occurred_at_unix_ms
                    || reservation.character_id != frozen.character_id
                {
                    return Ok(Err(ItemTransferError::ConflictingCandidate));
                }
                let writer = TransferWriter {
                    permit,
                    node: &node,
                    fence: &fence,
                    weights,
                    expected: None,
                };
                let committed =
                    match write_transfer(&mut tx, &writer, &frozen, &reservation).await? {
                        Ok(committed) => committed,
                        Err(error) => return Ok(Err(error)),
                    };
                tx.commit(deadline).await?;
                Ok(Ok(ItemTransferOutcome::Committed(committed)))
            })
        })
        .await?
    }

    /// Resolve an unknown outcome. The cause lock waits for any in-flight
    /// attempt, so `None` proves nothing committed for this CommandRef and the
    /// same candidate may be retried. Never reacquires session authority.
    pub async fn reconcile_item_transfer(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut ItemTransferCandidate,
    ) -> Result<Option<CommittedItemTransfer>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        let pass = self
            .charge_item_transfer_work_unit(recovery.clone(), candidate)
            .await?;
        let command = candidate.request.command;
        let binding = candidate.intent_binding;
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_cause(&mut tx, command).await?;
                let Some(row) = load_receipt(&mut tx, command).await? else {
                    commit_semantic_read(tx, deadline).await?;
                    return Ok(Ok(None));
                };
                let stored: Vec<u8> = row.try_get("intent_binding")?;
                if stored != binding {
                    return Ok(Err(ItemTransferError::ConflictingCause));
                }
                let committed = decode_receipt(&row)?;
                commit_semantic_read(tx, deadline).await?;
                Ok(Ok(Some(committed)))
            })
        })
        .await?
    }

    /// ITEM-MOVE-1 replay first: the committed result of `command` when the
    /// Character `character_id` committed it, else `None`. The cause lock
    /// waits for any in-flight attempt, so `None` proves nothing committed
    /// for this CommandRef. Read-only; never reacquires session authority.
    pub async fn read_item_transfer_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        command: CommandRef,
    ) -> Result<Option<CommittedItemTransfer>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_cause(&mut tx, command).await?;
                    let Some(row) = load_receipt(&mut tx, command).await? else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    let owner = CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if owner != character_id {
                        return Ok(Err(ItemTransferError::ConflictingCause));
                    }
                    let committed = decode_receipt(&row)?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(Some(committed)))
                })
            })
            .await?
    }

    /// Read the character's main backpack and its direct entries, newest
    /// first (at most GAMEITEM01-REACHABLE-ITEMS rows).
    pub async fn read_character_backpack(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<Option<CharacterBackpack>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        self.issue_ready_semantic_pass()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let backpack = load_backpack(&mut tx, character_id).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(backpack))
                })
            })
            .await?
    }

    /// The same backpack as of one snapshot, on a read connection when the root has one. For
    /// an owner whose own commit proves the backpack again.
    pub async fn observe_character_backpack(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<Option<CharacterBackpack>> {
        if !self.has_read_connections() {
            return self.read_character_backpack(authority, character_id).await;
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        Ok(self
            .run_pooled_read(&mut (), move |connection, deadline, ()| {
                Box::pin(async move {
                    let mut tx =
                        super::db::begin_observation_transaction(connection, deadline).await?;
                    super::character_authority::observe_recovery_fence(&mut tx, &recovery).await?;
                    let backpack = load_backpack(&mut tx, character_id).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(backpack)
                })
            })
            .await?)
    }

    /// D3-5: where the live item `item_instance_id` is as a TRANSFER source,
    /// or `None` when it is neither live on Ground nor a direct entry of a
    /// live corpse. Read-only; TRANSFER admission re-derives it under lock.
    pub async fn read_item_source_location(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        item_instance_id: [u8; 16],
    ) -> Result<Option<ItemSourceLocation>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let on_ground: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_item_instances i \
                                          JOIN game_item_ground_locations g \
                                         USING (item_instance_id, world_id) \
                                         WHERE i.item_instance_id = encode($1,'hex')::uuid \
                                           AND i.lifecycle = 1)",
                    )
                    .bind(item_instance_id.as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    let location = if on_ground {
                        Some(ItemSourceLocation::Ground)
                    } else {
                        let corpse: Option<String> = sqlx::query_scalar(
                            "SELECT e.parent_item_instance_id::text \
                               FROM game_item_instances i \
                               JOIN game_item_corpse_container_entries e \
                                 ON e.item_instance_id = i.item_instance_id \
                                AND e.world_id = i.world_id \
                               JOIN game_item_instances ci \
                                 ON ci.item_instance_id = e.parent_item_instance_id \
                                AND ci.lifecycle = 1 \
                              WHERE i.item_instance_id = encode($1,'hex')::uuid \
                                AND i.lifecycle = 1",
                        )
                        .bind(item_instance_id.as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                        match corpse {
                            Some(corpse) => Some(ItemSourceLocation::CorpseEntry {
                                corpse_item_instance_id: uuid_text(&corpse)?,
                            }),
                            None => None,
                        }
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(location))
                })
            })
            .await?
    }

    /// MAP-ITEM-REF-1 Part B: the live direct entries of the corpse
    /// `corpse_item_instance_id` in loot order (ascending placement ordinal),
    /// or `None` when it is not a live corpse on Ground (a corpse MINT
    /// receipt, a Ground location and a live instance). Read-only; the
    /// TRANSFER re-derives every source under its own lock.
    pub async fn read_corpse_contents(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        corpse_item_instance_id: [u8; 16],
    ) -> Result<Option<Vec<BackpackEntry>>> {
        use super::item_mint::{
            CORPSE_CONTAINER_ENTRIES_MAX, player_death::PLAYER_CORPSE_ITEMS_MAX,
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        let contents = self
            .run_look(recovery, move |tx| {
                Box::pin(async move {
                    let player_corpse: Option<bool> = sqlx::query_scalar(
                        "SELECT r.loot_table_family='PlayerDeath' FROM game_item_mint_receipts r \
                             JOIN game_item_ground_locations g \
                               ON g.item_instance_id = r.item_instance_id \
                             JOIN game_item_instances i \
                               ON i.item_instance_id = r.item_instance_id \
                            WHERE r.item_instance_id = encode($1,'hex')::uuid \
                              AND r.loot_purpose_key = $2 \
                              AND i.lifecycle = 1",
                    )
                    .bind(corpse_item_instance_id.as_slice())
                    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
                    .fetch_optional(&mut **tx)
                    .await?;
                    let Some(player_corpse) = player_corpse else {
                        return Ok(None);
                    };
                    let limit = if player_corpse {
                        PLAYER_CORPSE_ITEMS_MAX
                    } else {
                        CORPSE_CONTAINER_ENTRIES_MAX as usize
                    };
                    let rows = sqlx::query(
                        "SELECT e.item_instance_id::text, e.placement_ordinal::text, \
                                i.definition_family, i.definition_production_key, \
                                i.definition_revision_ref, i.quantity \
                           FROM game_item_corpse_container_entries e \
                           JOIN game_item_instances i USING (item_instance_id, world_id) \
                          WHERE e.parent_item_instance_id = encode($1,'hex')::uuid \
                            AND i.lifecycle = 1 \
                          ORDER BY e.placement_ordinal ASC LIMIT $2",
                    )
                    .bind(corpse_item_instance_id.as_slice())
                    .bind(limit as i64 + 1)
                    .fetch_all(&mut **tx)
                    .await?;
                    if rows.len() > limit {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let entries = rows
                        .iter()
                        .map(|row| {
                            Ok(BackpackEntry {
                                item: InventoryItem {
                                    item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                                    definition: decode_definition(row)?,
                                    quantity: decode_quantity(row)?,
                                },
                                placement_ordinal: row
                                    .try_get::<String, _>("placement_ordinal")?
                                    .parse()
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            })
                        })
                        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
                    Ok(Some(entries))
                })
            })
            .await
            .map_err(ItemTransferError::from);
        #[cfg(any(test, feature = "test-support"))]
        if matches!(&contents, Ok(Some(_)))
            && matches!(
                REFUSE_FIRST_CORPSE_READ.try_with(|fault| fault.replace(false)),
                Ok(true)
            )
        {
            return Err(DurabilityError::RootPassDeadlineExceeded.into());
        }
        contents
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static REFUSE_FIRST_CORPSE_READ: std::cell::Cell<bool>;
}

/// Inject one transient failure after a successful fenced corpse read.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_refused_first_corpse_read<F: std::future::Future>(
    operation: F,
) -> (F::Output, bool) {
    REFUSE_FIRST_CORPSE_READ
        .scope(std::cell::Cell::new(true), async {
            let result = operation.await;
            (result, !REFUSE_FIRST_CORPSE_READ.with(std::cell::Cell::get))
        })
        .await
}

/// Who writes a TRANSFER, and under what authority.
struct TransferWriter<'a> {
    permit: &'a SpellLanePermit,
    node: &'a NodeIncarnationProof,
    fence: &'a CurrentCharacterItemFence,
    weights: &'a dyn ItemWeightLookup,
    /// Whether the admitted result is the one the player was shown already.
    expected: Option<&'a (dyn Fn(&Admitted) -> bool + Sync)>,
}

/// The TRANSFER of a command that has a reservation and no receipt, up to the COMMIT.
async fn write_transfer(
    tx: &mut mint_audit::Type2Transaction<'_>,
    writer: &TransferWriter<'_>,
    frozen: &FrozenTransfer,
    reservation: &Reservation,
) -> Pass<CommittedItemTransfer> {
    let identity_reused: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_item_transfer_receipts \
                             WHERE transaction_id = encode($1,'hex')::uuid \
                                OR event_id = encode($2,'hex')::uuid) \
                 OR EXISTS (SELECT 1 FROM game_item_audit_outbox \
                             WHERE transaction_id = encode($1,'hex')::uuid \
                                OR event_id = encode($2,'hex')::uuid)",
    )
    .bind(frozen.transaction_id.as_slice())
    .bind(frozen.event_id.as_slice())
    .fetch_one(&mut ***tx)
    .await?;
    if identity_reused {
        return Ok(Err(ItemTransferError::ConflictingCandidate));
    }
    let admitted = match admit(
        tx,
        writer.node,
        writer.fence,
        &frozen.request,
        reservation,
        writer.weights,
    )
    .await?
    {
        Ok(admitted) => admitted,
        Err(error) => return Ok(Err(error)),
    };
    if writer.expected.is_some_and(|expected| !expected(&admitted)) {
        return Ok(Err(ItemTransferError::ConflictingCause));
    }
    let message = transfer_message(&frozen.request, writer.fence, &admitted);
    let tuple = tx.tuple();
    let envelope = match audit::encode_transfer_event(
        TransferEventIdentity {
            event_id: frozen.event_id,
            transaction_id: frozen.transaction_id,
            occurred_at_unix_ms: frozen.occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID,
        },
        message,
        tuple.tuple(),
    ) {
        Ok(envelope) => envelope,
        Err(error) => return Ok(Err(error.into())),
    };
    let committed = apply_transfer(tx, writer.permit, frozen, &admitted, &envelope, tuple).await?;
    super::quest_state::collect_outcome::decide(
        tx,
        writer.fence,
        frozen.request.command,
        super::quest_state::collect_outcome::CollectReceipt::Transfer,
    )
    .await?;
    Ok(Ok(committed))
}

/// The durable reservation row of one CommandRef.
struct Reservation {
    character_id: CharacterId,
    scope: RuntimeScopeRefV1,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    work_units_used: u8,
}

pub fn scope_of(fence: &CurrentCharacterItemFence) -> Result<(WorldId, ChannelId)> {
    match fence.runtime_scope {
        RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } => Ok((world_id, channel_id)),
        _ => Err(ItemTransferError::AuthorityRejected),
    }
}

/// The complete current Character item fence in the XP writer's lock order,
/// shared by every CommandRef-keyed Character item transaction (B3-1
/// TRANSFER, CHEST-1 reward-claim MINT): the CommandRef belongs to the fenced
/// GameSession, the cause is keyed to the fenced Character and the fenced
/// scope is the reserved one; then the reconnect-session row, the
/// runtime-scope assignment and current node incarnation, the admission
/// guards, and finally the live `character_root` and current interpretation proof
/// (with a row lock, never an UPDATE, so
/// CharacterRevision stays unchanged). `false` means the fence rejected.
/// Writes nothing.
pub async fn character_item_fence_is_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    reserved_character_id: CharacterId,
    reserved_world_id: [u8; 16],
    reserved_channel_id: [u8; 16],
) -> std::result::Result<bool, DurabilityError> {
    if !character_item_command_matches(
        fence,
        command,
        reserved_character_id,
        reserved_world_id,
        reserved_channel_id,
    ) {
        return Ok(false);
    }
    // Use the same live root and interpretation proof as gameplay and command
    // 133. An item-only command does not compare CharacterRevision, but cannot
    // keep mutating a Character under a superseded interpretation.
    Ok(
        super::character_progression::assert_item_only_fence(tx, fence, node)
            .await?
            .is_ok(),
    )
}

pub(super) async fn character_item_fence_without_root(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    reserved_character_id: CharacterId,
    reserved_world_id: [u8; 16],
    reserved_channel_id: [u8; 16],
) -> std::result::Result<bool, DurabilityError> {
    if !character_item_command_matches(
        fence,
        command,
        reserved_character_id,
        reserved_world_id,
        reserved_channel_id,
    ) {
        return Ok(false);
    }
    Ok(
        super::character_progression::assert_session_fence(tx, fence, node)
            .await?
            .is_ok(),
    )
}

/// Scope-general custody fence. Older Channel-only owners keep the strict
/// wrapper above; full-scope reservations must match the exact tagged owner.
pub(crate) async fn character_item_fence_for_scope_is_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    reserved_character: CharacterId,
    reserved_scope: RuntimeScopeRefV1,
) -> std::result::Result<bool, DurabilityError> {
    if command.game_session_id() != fence.game_session_id
        || reserved_character != fence.character_id
        || reserved_scope != fence.runtime_scope
    {
        return Ok(false);
    }
    Ok(
        super::character_progression::assert_item_only_fence(tx, fence, node)
            .await?
            .is_ok(),
    )
}

/// The immutable content binding of the admitted activity, under the current
/// complete session/node/assignment fence. Origin Channel identity is history,
/// never authority for private Ground. Instances do not hot-swap their template.
pub(crate) async fn assert_activity_item_content(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    digest: [u8; 32],
) -> std::result::Result<bool, DurabilityError> {
    let RuntimeScopeRefV1::Instance {
        world_id,
        instance_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    if !character_item_fence_for_scope_is_current(
        tx,
        node,
        fence,
        command,
        fence.character_id,
        fence.runtime_scope,
    )
    .await?
    {
        return Ok(false);
    }
    let fact = node.fact();
    let current: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s \
         JOIN game_activity_handoff_groups g ON g.handoff_id=s.activity_handoff_id \
         JOIN game_activity_runtime_entries e USING(handoff_id) \
         JOIN game_activity_handoff_participants p ON p.handoff_id=g.handoff_id AND p.character_id=s.character_id \
         WHERE s.game_session_id=encode($1,'hex')::uuid AND s.character_id=encode($2,'hex')::uuid \
           AND g.world_id=encode($3,'hex')::uuid AND g.instance_id=encode($4,'hex')::uuid \
           AND g.ownership_generation=$5::text::numeric AND g.state=2 \
           AND e.destination_server_artifact_digest=$6 \
           AND e.holder_node_id=encode($7,'hex')::uuid AND e.holder_registration_revision=$8::text::numeric \
           AND game_activity_session_origin_valid(s.game_session_id,s.character_id))")
        .bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
        .bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(digest.as_slice())
        .bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string())
        .fetch_one(&mut **tx).await?;
    Ok(current)
}

fn character_item_command_matches(
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    reserved_character_id: CharacterId,
    reserved_world_id: [u8; 16],
    reserved_channel_id: [u8; 16],
) -> bool {
    let Ok((world_id, channel_id)) = scope_of(fence) else {
        return false;
    };
    // These consumers still own Channel reservations and Channel-ground
    // receipts. A shared session proof must not widen their scope to Instance.
    command.game_session_id() == fence.game_session_id
        && reserved_character_id == fence.character_id
        && reserved_world_id == *world_id.as_bytes()
        && reserved_channel_id == *channel_id.as_bytes()
}

/// The complete current fence, the binding checks, the `character_root` row
/// lock, the authoritative before-state and the D80-D83 plan, in the XP
/// writer's lock order. Writes nothing.
async fn admit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    request: &ItemTransferRequest,
    reservation: &Reservation,
    weights: &dyn ItemWeightLookup,
) -> Pass<Admitted> {
    let world_id = fence.runtime_scope.world_id();
    if !character_item_fence_for_scope_is_current(
        tx,
        node,
        fence,
        request.command,
        reservation.character_id,
        reservation.scope,
    )
    .await?
    {
        return Ok(Err(ItemTransferError::AuthorityRejected));
    }

    // Slot promotion and corpse loot lock the incoming tree and the carried
    // inventory before load_source reacquires the already-held root lock.
    let equip = request.destination == ItemTransferDestination::ContainerSlot;
    let from_player_corpse = if equip {
        false
    } else {
        is_player_corpse_entry(tx, request.source_item_instance_id).await?
    };
    let tree = if equip || from_player_corpse {
        match container_slot_tree::lock_tree(tx, fence, request).await? {
            Ok(tree) => Some(tree),
            Err(error) => return Ok(Err(error)),
        }
    } else {
        None
    };
    let Some(source) = load_source(tx, request.source_item_instance_id).await? else {
        return Ok(Err(ItemTransferError::Refused(
            ItemTransferRefusal::SourceNotOnGround,
        )));
    };
    if !equip {
        let still_player_corpse = source.corpse.is_some()
            && is_player_corpse_entry(tx, request.source_item_instance_id).await?;
        if from_player_corpse != still_player_corpse {
            return Err(DurabilityError::Unavailable);
        }
    }
    if let Err(error) = source_eligibility(tx, fence, request, &source).await? {
        return Ok(Err(error));
    }
    let source_has_entries: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_item_container_entries \
                         WHERE parent_item_instance_id = encode($1,'hex')::uuid)",
    )
    .bind(request.source_item_instance_id.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let slot = load_slot(tx, fence.character_id).await?;
    let entries = match (request.destination, slot.as_ref()) {
        (ItemTransferDestination::MainBackpack, Some(slot)) => {
            load_entries(tx, slot.item_instance_id).await?
        }
        _ => Vec::new(),
    };
    let other_binding = match slot.as_ref() {
        Some(slot) if !entries.is_empty() => {
            other_binding(tx, request.source_item_instance_id, slot.item_instance_id).await?
        }
        _ => Vec::new(),
    };
    let input = PlanInput {
        destination: request.destination,
        item: &request.item,
        backpack: request.backpack.as_ref(),
        source: &source.item,
        source_has_entries,
        slot: slot.as_ref(),
        entries: &entries,
    };
    let plan = match plan_transfer_beside(&input, &other_binding) {
        Ok(plan) => plan,
        Err(refusal) => return Ok(Err(ItemTransferError::Refused(refusal))),
    };
    if weights.generation_digest() != request.weight_generation_digest {
        return Ok(Err(ItemTransferError::Refused(
            ItemTransferRefusal::WeightGenerationMismatch,
        )));
    }
    if let Err(refusal) = check_incoming_capacity_core(
        tx,
        fence.character_id,
        world_id.as_bytes(),
        &request.item,
        &source.item,
        weights,
        tree.as_ref(),
    )
    .await?
    {
        return Ok(Err(ItemTransferError::Refused(refusal)));
    }
    if matches!(
        plan,
        TransferPlan::NewEntry { .. } | TransferPlan::TopUp { .. }
    ) {
        let occupied: i64 =
            sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_one(&mut **tx)
                .await?;
        let incoming = tree.as_ref().map_or(1, |tree| tree.items.len() as i64);
        if occupied + incoming > super::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX {
            return Ok(Err(ItemTransferError::CapacityExceeded));
        }
    }
    if let TransferPlan::FullMerge { receiver, .. } | TransferPlan::TopUp { receiver, .. } = plan {
        let locked = sqlx::query(
            "SELECT 1 FROM game_item_instances \
              WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 \
                AND quantity = $2 FOR UPDATE",
        )
        .bind(receiver.item_instance_id.as_slice())
        .bind(i64::from(receiver.quantity_before))
        .fetch_optional(&mut **tx)
        .await?;
        if locked.is_none() {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    if let Err(error) = transfer_shape(&plan).usage().check() {
        return Ok(Err(error.into()));
    }
    let tree = if equip { tree } else { None };
    Ok(Ok(Admitted { plan, source, tree }))
}

/// The entries of `parent` whose Character binding differs from the one of `source`.
async fn other_binding(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    source: [u8; 16],
    parent: [u8; 16],
) -> std::result::Result<Vec<[u8; 16]>, DurabilityError> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT e.item_instance_id::text FROM game_item_container_entries e \
          WHERE e.parent_item_instance_id=encode($2,'hex')::uuid \
            AND (SELECT jsonb_build_array(world_id,character_id,cause) FROM game_item_bindings b \
                  WHERE b.item_instance_id=e.item_instance_id) IS DISTINCT FROM \
                (SELECT jsonb_build_array(world_id,character_id,cause) FROM game_item_bindings b \
                  WHERE b.item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(source.as_slice())
    .bind(parent.as_slice())
    .fetch_all(&mut **tx)
    .await?;
    rows.iter().map(|row| uuid_text(row)).collect()
}

async fn is_player_corpse_entry(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item: [u8; 16],
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(
           SELECT 1 FROM game_item_corpse_container_entries e
           JOIN game_item_mint_receipts m ON m.item_instance_id=e.parent_item_instance_id
           WHERE e.item_instance_id=encode($1,'hex')::uuid
             AND m.loot_table_family='PlayerDeath' AND m.loot_purpose_key='CORPSE_MATERIALIZATION')",
    )
    .bind(item.as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

/// Weigh the actual custody graph while the native Character root is locked.
/// No client total, persisted capacity, or separately cached inventory participates.
pub(super) async fn check_incoming_capacity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    world: &[u8; 16],
    item: &ItemDefinitionFacts,
    source: &InventoryItem,
    weights: &dyn ItemWeightLookup,
) -> std::result::Result<std::result::Result<(), ItemTransferRefusal>, DurabilityError> {
    check_incoming_capacity_core(tx, character, world, item, source, weights, None).await
}

// Reward claims retain singleton admission, including not-yet-minted sources.
async fn check_incoming_capacity_core(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    world: &[u8; 16],
    item: &ItemDefinitionFacts,
    source: &InventoryItem,
    weights: &dyn ItemWeightLookup,
    tree: Option<&container_slot_tree::Tree>,
) -> std::result::Result<std::result::Result<(), ItemTransferRefusal>, DurabilityError> {
    let source_unit_weight = match weights.weight_of(&source.definition) {
        Ok(weight) => weight,
        Err(error) => return Ok(Err(weight_refusal(error))),
    };
    if item.weight != Some(source_unit_weight) {
        return Ok(Err(if item.weight.is_none() {
            ItemTransferRefusal::WeightUnknown
        } else {
            ItemTransferRefusal::WeightDefinitionMismatch
        }));
    }
    let capacity = load_transfer_capacity(tx, character, weights, true).await?;
    // UNION ALL with an explicit path reports corrupt cycles instead of hiding them.
    // Every location is retained for duplicate/world validation; every actual instance
    // is locked, including non-container equipment and all backpack descendants.
    let incoming_items = tree.map_or_else(
        || std::slice::from_ref(source),
        |tree| tree.items.as_slice(),
    );
    let rows = if let Some(tree) = tree {
        let rows = container_slot_tree::carried_rows(tx, character, tree.union_limit).await?;
        if rows.len() + incoming_items.len() > tree.union_limit {
            // Admission already proved this bound under the complete lock set.
            return Err(DurabilityError::Unavailable);
        }
        rows
    } else {
        load_carried_rows(tx, character).await?
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0_u64;
    for row in rows {
        let item = uuid_text(row.try_get("item_instance_id")?)?;
        if row.try_get::<bool, _>("cycle")?
            || row.try_get::<i16, _>("lifecycle")? != 1
            || uuid_text(row.try_get("item_world")?)? != *world
            || uuid_text(row.try_get("custody_world")?)? != *world
            || incoming_items
                .iter()
                .any(|incoming| incoming.item_instance_id == item)
            || tree.is_some_and(|tree| !tree.locked.contains(&item))
            || !seen.insert(item)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        let definition = decode_definition(&row)?;
        let unit = match weights.weight_of(&definition) {
            Ok(weight) => weight,
            Err(error) => return Ok(Err(weight_refusal(error))),
        };
        let quantity = decode_quantity(&row)?;
        if quantity == 0 {
            return Err(DurabilityError::InvalidStoredState);
        }
        total = total
            .checked_add(u64::from(unit) * u64::from(quantity))
            .ok_or(DurabilityError::InvalidStoredState)?;
    }
    let pouch = match super::item_loop_move::pouch_weight(tx, character, *world, weights).await? {
        Ok(weight) => weight,
        Err(error) => return Ok(Err(weight_refusal(error))),
    };
    total = total
        .checked_add(pouch)
        .ok_or(DurabilityError::InvalidStoredState)?;
    use oteryn_gameplay_items::item_capacity::{
        CapacityMove, CapacityRefusal, IncomingWeight, plan_capacity,
    };
    let mut incoming_weights = Vec::with_capacity(incoming_items.len());
    for node in incoming_items {
        let unit = if node.item_instance_id == source.item_instance_id {
            source_unit_weight
        } else {
            match weights.weight_of(&node.definition) {
                Ok(weight) => weight,
                Err(error) => return Ok(Err(weight_refusal(error))),
            }
        };
        incoming_weights.push(IncomingWeight {
            item: node,
            weight_definition: if node.item_instance_id == source.item_instance_id {
                &item.definition
            } else {
                &node.definition
            },
            unit_weight: Some(unit),
        });
    }
    match plan_capacity(CapacityMove::IntoCharacter {
        carried_weight: Some(total),
        // The durable inputs are protected by the transaction. Featherweight
        // can still reach its live cutoff while the weight reads are pending.
        capacity: Some(capacity.current(weights)?),
        incoming: &incoming_weights,
    }) {
        Ok(_) => Ok(Ok(())),
        Err(CapacityRefusal::Overweight { .. }) => Ok(Err(ItemTransferRefusal::Overweight)),
        Err(_) => Err(DurabilityError::InvalidStoredState),
    }
}

async fn load_carried_rows(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
) -> std::result::Result<Vec<sqlx::postgres::PgRow>, DurabilityError> {
    let sql = "WITH RECURSIVE roots AS ( \
           SELECT item_instance_id, world_id FROM game_item_container_slots \
            WHERE character_id=encode($1,'hex')::uuid \
           UNION ALL \
           SELECT item_instance_id, world_id FROM game_character_equipment_slots \
            WHERE character_id=encode($1,'hex')::uuid \
         ), carried(item_instance_id,world_id,path,cycle) AS ( \
           SELECT item_instance_id,world_id,ARRAY[item_instance_id],false FROM roots \
           UNION ALL \
           SELECT e.item_instance_id,e.world_id,c.path||e.item_instance_id, \
                  e.item_instance_id=ANY(c.path) \
             FROM carried c JOIN ( \
                  SELECT item_instance_id,world_id,parent_item_instance_id \
                    FROM game_item_container_entries \
                  UNION ALL \
                  SELECT item_instance_id,world_id,parent_item_instance_id \
                    FROM game_item_nested_entries \
                  ) e ON e.parent_item_instance_id=c.item_instance_id WHERE NOT c.cycle \
         ) \
         SELECT i.item_instance_id::text,i.definition_family,i.definition_production_key, \
                i.definition_revision_ref,i.quantity,i.lifecycle,i.world_id::text AS item_world, \
                c.world_id::text AS custody_world,c.cycle \
           FROM carried c JOIN game_item_instances i USING(item_instance_id) \
          ORDER BY i.item_instance_id FOR UPDATE OF i";
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(character.as_bytes().as_slice())
        .fetch_all(&mut **tx)
        .await?)
}

fn weight_refusal(error: ItemWeightRefused) -> ItemTransferRefusal {
    match error {
        ItemWeightRefused::Unknown => ItemTransferRefusal::WeightUnknown,
        ItemWeightRefused::DefinitionMismatch => ItemTransferRefusal::WeightDefinitionMismatch,
    }
}

/// Capacity from the locked progression/build, current Wheel/Atelier and worn Featherweight.
/// Called only after the native current item fence; Premium is read from the live owner.
pub(super) async fn read_derived_transfer_capacity_centi_oz(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    weights: &dyn ItemWeightLookup,
) -> std::result::Result<u64, DurabilityError> {
    load_transfer_capacity(tx, character, weights, true)
        .await?
        .current(weights)
}

/// Identical derivation in a read-only snapshot, without locking durable writers' rows.
pub(super) async fn observe_transfer_capacity_centi_oz(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    weights: &dyn ItemWeightLookup,
) -> std::result::Result<u64, DurabilityError> {
    load_transfer_capacity(tx, character, weights, false)
        .await?
        .current(weights)
}

struct TransferCapacity {
    base: u64,
    wheel: u64,
    featherweight: Option<(i16, i64, String)>,
}

impl TransferCapacity {
    fn current(&self, weights: &dyn ItemWeightLookup) -> std::result::Result<u64, DurabilityError> {
        let featherweight = self
            .featherweight
            .as_ref()
            .filter(|(_, _, occurrence)| !weights.imbuement_suspended(occurrence))
            .map(|&(tier, remaining_ms, _)| Ok((u8::try_from(tier)?, u32::try_from(remaining_ms)?)))
            .transpose()
            .map_err(|_: std::num::TryFromIntError| DurabilityError::InvalidStoredState)?;
        oteryn_gameplay_items::item_capacity::capacity_with_featherweight(
            self.base,
            self.wheel,
            featherweight,
        )
        .map_err(|_| DurabilityError::InvalidStoredState)
    }
}

async fn load_transfer_capacity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    weights: &dyn ItemWeightLookup,
    lock: bool,
) -> std::result::Result<TransferCapacity, DurabilityError> {
    // The native transfer fence already holds this live root. Reacquire that same row before
    // taking progression/build locks, retaining the native per-Character serialization order.
    let sql = "SELECT uuid_send(account_id) FROM game_character_roots \
         WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1 FOR UPDATE";
    let sql = if lock {
        sql
    } else {
        sql.trim_end_matches(" FOR UPDATE")
    };
    let account: Option<Vec<u8>> = sqlx::query_scalar(sql)
        .bind(character.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    let account: [u8; 16] = account
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(DurabilityError::InvalidStoredState)?;
    let sql = "SELECT level FROM game_character_progression_state \
         WHERE character_id=encode($1,'hex')::uuid FOR UPDATE";
    let sql = if lock {
        sql
    } else {
        sql.trim_end_matches(" FOR UPDATE")
    };
    let level: Option<i64> = sqlx::query_scalar(sql)
        .bind(character.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    // Bootstrap-only roots are permitted by 0009 but have no admitted capacity level. Missing
    // progression must not become level one merely to make a pickup pass.
    let level = level
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let sql = "SELECT vocation FROM game_character_build_state \
         WHERE character_id=encode($1,'hex')::uuid FOR UPDATE";
    let sql = if lock {
        sql
    } else {
        sql.trim_end_matches(" FOR UPDATE")
    };
    let vocation: Option<String> = sqlx::query_scalar(sql)
        .bind(character.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    // Native DurableBuildState::default is exactly `none`; this is not a capacity default.
    let vocation = vocation
        .as_deref()
        .unwrap_or(super::character_build::NO_VOCATION);
    let base = match super::admin_value::read_capacity_override(
        tx,
        sqlx::types::Uuid::from_bytes(*character.as_bytes()),
    )
    .await?
    {
        Some(capacity) => u64::from(capacity),
        None => {
            oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(level, vocation)
                .map_err(|_| DurabilityError::InvalidStoredState)?
        }
    };
    let wheel = if weights.wheel_premium_current(account) {
        super::character_wheel::read_capacity_bonus_in_transaction(tx, character, vocation, level)
            .await?
    } else {
        0
    };
    // The same character root serializes the main-backpack swap and imbuement checkpoint.
    // The observation variant reads these facts in its repeatable-read snapshot.
    let featherweight: Option<(i16, i64, String)> = sqlx::query_as(
        "SELECT b.tier,b.remaining_ms,b.applying_occurrence_id::text FROM game_item_container_slots s \
         JOIN game_item_instances i USING(item_instance_id,world_id) \
         JOIN game_item_imbuements b USING(item_instance_id) \
         WHERE s.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND b.category=$2 \
         AND b.remaining_ms>0",
    )
    .bind(character.as_bytes().as_slice())
    .bind(i16::from(
        oteryn_gameplay_items::imbuement::FEATHERWEIGHT_CATEGORY,
    ))
    .fetch_optional(&mut **tx)
    .await?;
    Ok(TransferCapacity {
        base,
        wheel,
        featherweight,
    })
}

/// Rejection-only eligibility for an actual stored source under a proven current
/// actor fence. A hint grants no authority: admission repeats this after locking
/// and re-reading the complete Item union.
async fn source_eligibility(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    request: &ItemTransferRequest,
    source: &SourceRow,
) -> Pass<()> {
    // DUR-03 §32: the fenced runtime scope owns the source Ground (for a
    // corpse entry, its corpse's Ground).
    if source.world_id != *fence.runtime_scope.world_id().as_bytes()
        || source
            .ground
            .runtime_scope()
            .map_err(|_| DurabilityError::InvalidStoredState)?
            != fence.runtime_scope
    {
        return Ok(Err(ItemTransferError::AuthorityRejected));
    }
    // D134: the corpse ItemInstance itself is never a legal source, checked
    // independently of `ContainerNotEmpty` (an emptied corpse would pass it).
    let is_corpse: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_item_mint_receipts \
                         WHERE item_instance_id = encode($1,'hex')::uuid \
                           AND loot_purpose_key = $2)",
    )
    .bind(request.source_item_instance_id.as_slice())
    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
    .fetch_one(&mut **tx)
    .await?;
    if is_corpse {
        return Ok(Err(ItemTransferError::Refused(
            ItemTransferRefusal::CorpseNotPickupable,
        )));
    }
    // D133: the exclusivity window, read against the database clock.
    if let Some(corpse) = source.corpse.as_ref() {
        let row = sqlx::query(
            "SELECT corpse_top_damage_character_id::text AS top_damage, materialized_at, \
                    loot_table_family='PlayerDeath' AS player_corpse, \
                    floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS db_now, \
                    CASE WHEN corpse_top_damage_character_id IS NULL THEN \
                        game_bakragore_corpse_loot_proven(item_instance_id, encode($3,'hex')::uuid) \
                        ELSE false END AS source_witness \
               FROM game_item_mint_receipts \
              WHERE item_instance_id = encode($1,'hex')::uuid \
                AND loot_purpose_key = $2 AND draw_ordinal = 0",
        )
        .bind(corpse.corpse_item_instance_id.as_slice())
        .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
        .bind(request.source_item_instance_id.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
        let Some(row) = row else {
            return Err(DurabilityError::InvalidStoredState);
        };
        let materialized_at = row
            .try_get::<Option<i64>, _>("materialized_at")?
            .ok_or(DurabilityError::InvalidStoredState)?;
        let player_corpse = row.try_get::<bool, _>("player_corpse")?;
        let top_damage = row.try_get::<Option<String>, _>("top_damage")?;
        let top_damage = match top_damage {
            _ if player_corpse => None,
            Some(top_damage) => Some(top_damage),
            None if row.try_get::<bool, _>("source_witness")? => return Ok(Ok(())),
            None => return Err(DurabilityError::InvalidStoredState),
        };
        if let Some(top_damage) = top_damage
            && !corpse_window_allows(
                *fence.character_id.as_bytes(),
                uuid_text(&top_damage)?,
                materialized_at,
                row.try_get("db_now")?,
            )
            && !corpse_is_open_to(tx, corpse.corpse_item_instance_id, fence.character_id).await?
        {
            return Ok(Err(ItemTransferError::Refused(
                ItemTransferRefusal::CorpseExclusiveWindow,
            )));
        }
    }
    Ok(Ok(()))
}

/// D133 for whoever loots or drags a corpse: the killer and the killer's party at once, everybody
/// after the window. A player's corpse and one without a killer have no window.
pub(super) async fn corpse_is_open_to(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    corpse: [u8; 16],
    character: CharacterId,
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT 1 FROM game_item_mint_receipts r \
          WHERE r.item_instance_id=encode($1,'hex')::uuid AND r.loot_purpose_key=$3 \
            AND r.loot_table_family<>'PlayerDeath' \
            AND r.corpse_top_damage_character_id<>encode($2,'hex')::uuid \
            AND floor(extract(epoch FROM clock_timestamp())*1000)::bigint < r.materialized_at+$4 \
            AND NOT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) \
                WHERE a.character_id=r.corpse_top_damage_character_id \
                  AND b.character_id=encode($2,'hex')::uuid))",
    )
    .bind(corpse.as_slice())
    .bind(character.as_bytes().as_slice())
    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
    .bind(CORPSE_EXCLUSIVE_WINDOW_MS)
    .fetch_one(&mut **tx)
    .await
}

async fn load_source(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
) -> std::result::Result<Option<SourceRow>, DurabilityError> {
    load_source_read(tx, item_instance_id, true).await
}

async fn load_source_read(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
    lock: bool,
) -> std::result::Result<Option<SourceRow>, DurabilityError> {
    let sql = "SELECT i.world_id::text, i.definition_family, i.definition_production_key, \
                i.definition_revision_ref, i.quantity, g.channel_id::text, g.scope_kind, g.instance_id::text, \
                g.runtime_scope_ownership_generation::text, g.spatial_position, g.corpse_ref, \
                g.map_revision, g.content_revision, g.native_room_placement_context, \
                COALESCE(k.key_number, 0) AS key_number \
           FROM game_item_instances i \
           JOIN game_item_ground_locations g USING (item_instance_id, world_id) \
           LEFT JOIN game_item_keys k USING (item_instance_id) \
          WHERE i.item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1";
    let locked_sql = format!("{sql} FOR UPDATE OF i");
    let row = sqlx::query(sqlx::AssertSqlSafe(if lock { &locked_sql } else { sql }))
        .bind(item_instance_id.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(row) = row else {
        return load_corpse_entry_source(tx, item_instance_id, lock).await;
    };
    source_row(&row, item_instance_id, None)
}

fn source_row(
    row: &sqlx::postgres::PgRow,
    item_instance_id: [u8; 16],
    corpse: Option<CorpseEntrySource>,
) -> std::result::Result<Option<SourceRow>, DurabilityError> {
    let world_id = uuid_text(row.try_get("world_id")?)?;
    Ok(Some(SourceRow {
        item: InventoryItem {
            item_instance_id,
            definition: decode_definition(row)?,
            quantity: decode_quantity(row)?,
        },
        world_id,
        ground: OneItemGroundV1 {
            instance_id: ground_scope_columns(decode_ground_scope(row)?)
                .2
                .map(|id| id.to_vec()),
            world_id: world_id.to_vec(),
            channel_id: ground_scope_columns(decode_ground_scope(row)?)
                .1
                .map_or_else(Vec::new, |id| id.to_vec()),
            spatial_position: row.try_get("spatial_position")?,
            corpse_ref: row.try_get("corpse_ref")?,
            map_revision: row.try_get("map_revision")?,
            content_revision: row.try_get("content_revision")?,
            native_room_placement_context: row.try_get("native_room_placement_context")?,
            runtime_scope_ownership_generation: row
                .try_get::<String, _>("runtime_scope_ownership_generation")?
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        },
        corpse,
        key_number: row
            .try_get::<i32, _>("key_number")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    }))
}

/// D3-4: the item as a direct entry of a live corpse container, with the
/// corpse's own live Ground as scope authority. The item row is locked in its
/// own statement first, so the read below is a fresh statement snapshot that
/// sees a concurrent winner's committed removal of the entry.
async fn load_corpse_entry_source(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
    lock: bool,
) -> std::result::Result<Option<SourceRow>, DurabilityError> {
    if lock {
        let locked = sqlx::query(
            "SELECT 1 FROM game_item_instances \
          WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 FOR UPDATE",
        )
        .bind(item_instance_id.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
        if locked.is_none() {
            return Ok(None);
        }
    }
    let row = sqlx::query(
        "SELECT i.world_id::text, i.definition_family, i.definition_production_key, \
                i.definition_revision_ref, i.quantity, \
                e.parent_item_instance_id::text AS corpse_id, \
                e.placement_ordinal::text AS placement_ordinal, g.channel_id::text, g.scope_kind, g.instance_id::text, \
                g.runtime_scope_ownership_generation::text, g.spatial_position, g.corpse_ref, \
                g.map_revision, g.content_revision, g.native_room_placement_context, \
                COALESCE(k.key_number, 0) AS key_number \
           FROM game_item_instances i \
           JOIN game_item_corpse_container_entries e \
             ON e.item_instance_id = i.item_instance_id AND e.world_id = i.world_id \
           JOIN game_item_ground_locations g \
             ON g.item_instance_id = e.parent_item_instance_id AND g.world_id = e.world_id \
           JOIN game_item_instances ci \
             ON ci.item_instance_id = e.parent_item_instance_id AND ci.lifecycle = 1 \
           LEFT JOIN game_item_keys k ON k.item_instance_id = i.item_instance_id \
          WHERE i.item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1",
    )
    .bind(item_instance_id.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let corpse = CorpseEntrySource {
        corpse_item_instance_id: uuid_text(row.try_get("corpse_id")?)?,
        placement_ordinal: row
            .try_get::<String, _>("placement_ordinal")?
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    };
    source_row(&row, item_instance_id, Some(corpse))
}

pub async fn load_slot(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
) -> std::result::Result<Option<InventoryItem>, DurabilityError> {
    let row = sqlx::query(
        "SELECT s.item_instance_id::text, i.definition_family, i.definition_production_key, \
                i.definition_revision_ref, i.quantity \
           FROM game_item_container_slots s \
           JOIN game_item_instances i USING (item_instance_id, world_id) \
          WHERE s.character_id = encode($1,'hex')::uuid AND i.lifecycle = 1",
    )
    .bind(character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    row.map(|row| {
        Ok(InventoryItem {
            item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
            definition: decode_definition(&row)?,
            quantity: decode_quantity(&row)?,
        })
    })
    .transpose()
}

async fn load_backpack(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
) -> std::result::Result<Option<CharacterBackpack>, DurabilityError> {
    let Some(backpack) = load_slot(tx, character_id).await? else {
        return Ok(None);
    };
    let entries = load_entries(tx, backpack.item_instance_id).await?;
    let fluids = load_fluids(tx, &entries).await?;
    Ok(Some(CharacterBackpack {
        backpack,
        entries,
        fluids,
    }))
}

/// Direct entries of `parent`, newest first; bounded by the registered
/// container ceiling (a larger stored set is invalid state).
/// I10a: the fluid sub-type of each of `entries` that holds one (`game_item_fluid_states`).
pub async fn load_fluids(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    entries: &[BackpackEntry],
) -> std::result::Result<std::collections::BTreeMap<[u8; 16], u8>, DurabilityError> {
    let ids: Vec<&[u8]> = entries
        .iter()
        .map(|entry| entry.item.item_instance_id.as_slice())
        .collect();
    let rows = sqlx::query(
        "SELECT item_instance_id::text, fluid_subtype FROM game_item_fluid_states \
          WHERE item_instance_id = ANY(SELECT encode(x,'hex')::uuid FROM unnest($1::bytea[]) x)",
    )
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;
    rows.iter()
        .map(|row| {
            Ok((
                uuid_text(row.try_get("item_instance_id")?)?,
                u8::try_from(row.try_get::<i16, _>("fluid_subtype")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            ))
        })
        .collect()
}

pub async fn load_entries(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    parent: [u8; 16],
) -> std::result::Result<Vec<BackpackEntry>, DurabilityError> {
    let rows = sqlx::query(
        "SELECT e.item_instance_id::text, e.placement_ordinal::text, i.definition_family, \
                i.definition_production_key, i.definition_revision_ref, i.quantity \
           FROM game_item_container_entries e \
           JOIN game_item_instances i USING (item_instance_id, world_id) \
          WHERE e.parent_item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1 \
          ORDER BY e.placement_ordinal DESC LIMIT $2",
    )
    .bind(parent.as_slice())
    .bind(i64::from(GAMEITEM01_CONTAINER_ENTRIES_MAX) + 1)
    .fetch_all(&mut **tx)
    .await?;
    check_entry_count(rows.len())?;
    rows.iter()
        .map(|row| {
            Ok(BackpackEntry {
                item: InventoryItem {
                    item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                    definition: decode_definition(row)?,
                    quantity: decode_quantity(row)?,
                },
                placement_ordinal: row
                    .try_get::<String, _>("placement_ordinal")?
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            })
        })
        .collect()
}

/// More stored entries than a container may hold refuse the read, and the refusal names itself:
/// the caller sees only an invalid stored state.
fn check_entry_count(entries: usize) -> std::result::Result<(), DurabilityError> {
    if entries <= GAMEITEM01_CONTAINER_ENTRIES_MAX as usize {
        return Ok(());
    }
    use oteryn_error_codes::{FieldValue, Level, Line};
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(Level::Warn, "durability", "container_entries_over_limit").field(
            "limit",
            FieldValue::U64(u64::from(GAMEITEM01_CONTAINER_ENTRIES_MAX)),
        ),
    );
    Err(DurabilityError::InvalidStoredState)
}

fn decode_definition(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<TypedDefinitionRef, DurabilityError> {
    Ok(TypedDefinitionRef {
        family: row.try_get("definition_family")?,
        production_key: row.try_get("definition_production_key")?,
        revision_ref: row.try_get("definition_revision_ref")?,
    })
}

fn decode_quantity(row: &sqlx::postgres::PgRow) -> std::result::Result<u32, DurabilityError> {
    u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

pub fn definition_message(value: &TypedDefinitionRef) -> OneItemTypedDefinitionRevisionV1 {
    OneItemTypedDefinitionRevisionV1 {
        family: value.family.clone(),
        production_key: value.production_key.clone(),
        revision_ref: value.revision_ref.clone(),
    }
}

pub fn entry_message(position: ContainerEntryPosition) -> OneItemContainerEntryV1 {
    OneItemContainerEntryV1 {
        parent_item_instance_id: position.parent_item_instance_id.to_vec(),
        placement_ordinal: position.placement_ordinal,
    }
}

/// The complete typed before/after evidence of the materialized plan.
fn transfer_message(
    request: &ItemTransferRequest,
    fence: &CurrentCharacterItemFence,
    admitted: &Admitted,
) -> OneItemTransferV1 {
    let source = &admitted.source;
    let state = |quantity: u32, lifecycle: u32| OneItemStateV1 {
        item_instance_id: source.item.item_instance_id.to_vec(),
        world_id: source.world_id.to_vec(),
        definition: Some(definition_message(&source.item.definition)),
        quantity,
        lifecycle,
        key_number: source.key_number,
    };
    let before = source.item.quantity;
    let (after, entry, slot, receiver) = match admitted.plan {
        TransferPlan::ContainerSlot => (state(before, ITEM_LIFECYCLE_LIVE), None, true, None),
        TransferPlan::NewEntry { position } => (
            state(before, ITEM_LIFECYCLE_LIVE),
            Some(entry_message(position)),
            false,
            None,
        ),
        TransferPlan::FullMerge {
            receiver,
            receiver_position,
        } => (
            state(0, ITEM_LIFECYCLE_RETIRED),
            None,
            false,
            Some((receiver, receiver_position)),
        ),
        TransferPlan::TopUp {
            receiver,
            receiver_position,
            position,
            source_after,
        } => (
            state(source_after, ITEM_LIFECYCLE_LIVE),
            Some(entry_message(position)),
            false,
            Some((receiver, receiver_position)),
        ),
    };
    // Exactly one source form: the item's own Ground, or its corpse entry
    // together with that corpse's Ground (scope authority).
    let (ground_source, corpse_source) = match source.corpse.as_ref() {
        None => (Some(source.ground.clone()), None),
        Some(corpse) => (
            None,
            Some(Box::new(OneItemCorpseSourceV1 {
                corpse_item_instance_id: corpse.corpse_item_instance_id.to_vec(),
                placement_ordinal: corpse.placement_ordinal,
                corpse_ground: Some(source.ground.clone()),
            })),
        ),
    };
    OneItemTransferV1 {
        before: Some(state(before, ITEM_LIFECYCLE_LIVE)),
        after: Some(after),
        source: ground_source,
        corpse_source,
        destination: Some(OneItemInventoryV1 {
            character_id: fence.character_id.as_bytes().to_vec(),
            expected_session_generation: fence.connection_generation.get(),
            expected_game_session_id: fence.game_session_id.as_bytes().to_vec(),
            expected_character_lease_generation: fence.character_lease_generation,
            container_entry: entry,
            equipment_container_slot: slot,
        }),
        cause: Some(OneItemTransferCauseV1 {
            typed_cause: GROUND_PICKUP_TYPED_CAUSE.into(),
            content_revision: request.content_revision.clone(),
            ruleset_revision: request.ruleset_revision.clone(),
            sim_revision: request.sim_revision.clone(),
            command_ref: Some(OneItemCommandRefV1 {
                game_session_id: request.command.game_session_id().as_bytes().to_vec(),
                command_id: request.command.command_id().get(),
            }),
        }),
        receiver: receiver.map(|(receiver, position)| OneItemReceiverV1 {
            item_instance_id: receiver.item_instance_id.to_vec(),
            position: Some(entry_message(position)),
            quantity_before: receiver.quantity_before,
            quantity_after: receiver.quantity_after,
        }),
    }
}

/// Apply every effect of the admitted plan with its receipt and audit event.
async fn apply_transfer(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    permit: &SpellLanePermit,
    frozen: &FrozenTransfer,
    admitted: &Admitted,
    envelope: &[u8],
    tuple: SelectedType2Tuple,
) -> std::result::Result<CommittedItemTransfer, DurabilityError> {
    let source = &admitted.source;
    let source_id = source.item.item_instance_id;
    let before = source.item.quantity;
    let (source_after, receiver, destination) = match admitted.plan {
        TransferPlan::ContainerSlot => (before, None, None),
        TransferPlan::NewEntry { position } => (before, None, Some(position)),
        TransferPlan::FullMerge { receiver, .. } => (0, Some(receiver), None),
        TransferPlan::TopUp {
            receiver,
            position,
            source_after,
            ..
        } => (source_after, Some(receiver), Some(position)),
    };
    let tx_id = frozen.transaction_id.as_slice();

    // SPELL-LOCK-2 §1.2: the DELETE fires the key-33 owner lock of this Ground (or of the
    // corpse entry's Ground root), so the lane must be that Channel's.
    permit.check_scope(
        source
            .ground
            .runtime_scope()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    )?;
    let removed = match source.corpse.as_ref() {
        None => {
            sqlx::query(
                "DELETE FROM game_item_ground_locations \
                  WHERE item_instance_id = encode($1,'hex')::uuid",
            )
            .bind(source_id.as_slice())
            .execute(&mut **tx)
            .await?
        }
        Some(corpse) => {
            sqlx::query(
                "DELETE FROM game_item_corpse_container_entries \
                  WHERE item_instance_id = encode($1,'hex')::uuid \
                    AND parent_item_instance_id = encode($2,'hex')::uuid \
                    AND placement_ordinal = $3::text::numeric(20,0)",
            )
            .bind(source_id.as_slice())
            .bind(corpse.corpse_item_instance_id.as_slice())
            .bind(corpse.placement_ordinal.to_string())
            .execute(&mut **tx)
            .await?
        }
    };
    if removed.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let lifecycle = if source_after == 0 {
        ITEM_LIFECYCLE_RETIRED
    } else {
        ITEM_LIFECYCLE_LIVE
    };
    let updated = sqlx::query(
        "UPDATE game_item_instances SET quantity = $2, lifecycle = $3, \
                last_transaction_id = encode($4,'hex')::uuid \
          WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 AND quantity = $5",
    )
    .bind(source_id.as_slice())
    .bind(i64::from(source_after))
    .bind(i16::try_from(lifecycle).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(tx_id)
    .bind(i64::from(before))
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    if let Some(receiver) = receiver {
        let grown = sqlx::query(
            "UPDATE game_item_instances SET quantity = $2, \
                    last_transaction_id = encode($3,'hex')::uuid \
              WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 \
                AND quantity = $4",
        )
        .bind(receiver.item_instance_id.as_slice())
        .bind(i64::from(receiver.quantity_after))
        .bind(tx_id)
        .bind(i64::from(receiver.quantity_before))
        .execute(&mut **tx)
        .await?;
        if grown.rows_affected() != 1 {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    match admitted.plan {
        TransferPlan::ContainerSlot => {
            sqlx::query(
                "INSERT INTO game_item_container_slots(character_id, item_instance_id, world_id, \
                   placed_transaction_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                   encode($3,'hex')::uuid, encode($4,'hex')::uuid)",
            )
            .bind(frozen.character_id.as_bytes().as_slice())
            .bind(source_id.as_slice())
            .bind(source.world_id.as_slice())
            .bind(tx_id)
            .execute(&mut **tx)
            .await?;
        }
        TransferPlan::NewEntry { position } | TransferPlan::TopUp { position, .. } => {
            sqlx::query(
                "INSERT INTO game_item_container_entries(item_instance_id, world_id, \
                   character_id, parent_item_instance_id, placement_ordinal, \
                   placed_transaction_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                   encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5::text::numeric(20,0), \
                   encode($6,'hex')::uuid)",
            )
            .bind(source_id.as_slice())
            .bind(source.world_id.as_slice())
            .bind(frozen.character_id.as_bytes().as_slice())
            .bind(position.parent_item_instance_id.as_slice())
            .bind(position.placement_ordinal.to_string())
            .bind(tx_id)
            .execute(&mut **tx)
            .await?;
        }
        TransferPlan::FullMerge { .. } => {}
    }
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id, transaction_id, transaction_ordinal, \
           transaction_count, event_type_id, schema_revision, retention_profile_id, \
           item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
           publication_state) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, 1, $3, $4, $5, \
           encode($6,'hex')::uuid, $7, $7 + $8, $9, sha256($9), 1)",
    )
    .bind(frozen.event_id.as_slice())
    .bind(tx_id)
    .bind(EVENT_TYPE_ID)
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(source_id.as_slice())
    .bind(frozen.occurred_at_unix_ms)
    .bind(mint_audit::AUDIT_RETENTION_P90D_MS)
    .bind(envelope)
    .execute(&mut **tx)
    .await?;
    let envelope_sha256: [u8; 32] = Sha256::digest(envelope).into();
    let shape = transfer_shape(&admitted.plan);
    let committed_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let command = frozen.request.command;
    sqlx::query(
        "INSERT INTO game_item_transfer_receipts(game_session_id, command_id, character_id, \
           intent_binding, transaction_id, event_id, shape, source_item_instance_id, \
           source_quantity_before, source_quantity_after, receiver_item_instance_id, \
           receiver_quantity_before, receiver_quantity_after, \
           destination_parent_item_instance_id, destination_ordinal, occurred_at, \
           envelope_sha256, committed_at) \
         VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), encode($3,'hex')::uuid, $4, \
           encode($5,'hex')::uuid, encode($6,'hex')::uuid, $7, encode($8,'hex')::uuid, $9, $10, \
           CASE WHEN $11::bytea IS NULL THEN NULL ELSE encode($11,'hex')::uuid END, $12, $13, \
           CASE WHEN $14::bytea IS NULL THEN NULL ELSE encode($14,'hex')::uuid END, \
           $15::text::numeric(20,0), $16, $17, $18)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(frozen.character_id.as_bytes().as_slice())
    .bind(frozen.intent_binding.as_slice())
    .bind(tx_id)
    .bind(frozen.event_id.as_slice())
    .bind(shape_code(shape))
    .bind(source_id.as_slice())
    .bind(i64::from(before))
    .bind(i64::from(source_after))
    .bind(receiver.map(|value| value.item_instance_id.to_vec()))
    .bind(receiver.map(|value| i64::from(value.quantity_before)))
    .bind(receiver.map(|value| i64::from(value.quantity_after)))
    .bind(destination.map(|value| value.parent_item_instance_id.to_vec()))
    .bind(destination.map(|value| value.placement_ordinal.to_string()))
    .bind(frozen.occurred_at_unix_ms)
    .bind(envelope_sha256.as_slice())
    .bind(committed_at)
    .execute(&mut **tx)
    .await?;
    if let Some(tree) = &admitted.tree {
        let binding = container_slot_tree::load_binding(tx, frozen.transaction_id).await?;
        if binding != tree.binding() {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    if matches!(permit.runtime_scope(), RuntimeScopeRefV1::Channel { .. })
        && source.item.definition.production_key == first_move_decay::MIMAR_CRYSTAL_KEY
        && before == 1
        && matches!(admitted.plan, TransferPlan::NewEntry { .. })
    {
        first_move_decay::arm_pickup(
            tx,
            frozen.transaction_id,
            source_id,
            first_move_decay::PickupReceipt::Transfer,
        )
        .await?;
    }
    Ok(CommittedItemTransfer {
        transaction_id: frozen.transaction_id,
        event_id: frozen.event_id,
        occurred_at_unix_ms: frozen.occurred_at_unix_ms,
        envelope_sha256,
        shape,
        source_item_instance_id: source_id,
        source_quantity_before: before,
        source_quantity_after: source_after,
        receiver,
        destination,
    })
}

const fn shape_code(shape: TransferShape) -> i16 {
    match shape {
        TransferShape::ContainerSlot => 1,
        TransferShape::NewEntry => 2,
        TransferShape::FullMerge => 3,
        TransferShape::TopUp => 4,
    }
}

async fn lock_cause(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<(), DurabilityError> {
    let mut key = Vec::with_capacity(24);
    key.extend_from_slice(command.game_session_id().as_bytes());
    key.extend_from_slice(&command.command_id().get().to_be_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:item-transfer:' || encode($1, 'hex'), 0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn load_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT intent_binding, character_id::text, world_id::text, channel_id::text, scope_kind, instance_id::text, \
                transaction_id::text, event_id::text, occurred_at, work_units_used \
           FROM game_item_transfer_reservations \
          WHERE game_session_id = encode($1,'hex')::uuid \
            AND command_id = $2::text::numeric(20,0)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_reservation(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<Reservation, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    Ok(Reservation {
        character_id: CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        scope: decode_ground_scope(row)?,
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        work_units_used: u8::try_from(row.try_get::<i16, _>("work_units_used")?)
            .map_err(invalid)?,
    })
}

async fn insert_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &ItemTransferRequest,
    intent_binding: &[u8; 33],
    reservation: &Reservation,
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_item_transfer_reservations(game_session_id, command_id, \
           character_id, world_id, channel_id, source_item_instance_id, destination_kind, \
           intent_binding, transaction_id, event_id, occurred_at, work_units_used, \
           reserved_at, scope_kind, instance_id) \
         VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), encode($3,'hex')::uuid, \
           encode($4,'hex')::uuid, encode($5,'hex')::uuid, encode($6,'hex')::uuid, $7, $8, \
           encode($9,'hex')::uuid, encode($10,'hex')::uuid, $11, 0, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $12, encode($13,'hex')::uuid)",
    )
    .bind(request.command.game_session_id().as_bytes().as_slice())
    .bind(request.command.command_id().get().to_string())
    .bind(reservation.character_id.as_bytes().as_slice())
    .bind(reservation.scope.world_id().as_bytes().as_slice())
    .bind(ground_scope_columns(reservation.scope).1.map(|id| id.to_vec()))
    .bind(request.source_item_instance_id.as_slice())
    .bind(destination_kind(request.destination))
    .bind(intent_binding.as_slice())
    .bind(reservation.transaction_id.as_slice())
    .bind(reservation.event_id.as_slice())
    .bind(reservation.occurred_at_unix_ms)
    .bind(ground_scope_columns(reservation.scope).0)
    .bind(ground_scope_columns(reservation.scope).2.map(|id| id.to_vec()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    let row = sqlx::query(
        "SELECT intent_binding, character_id::text, transaction_id::text, event_id::text, \
                shape, source_item_instance_id::text, source_quantity_before, source_quantity_after, \
                receiver_item_instance_id::text, receiver_quantity_before, \
                receiver_quantity_after, destination_parent_item_instance_id::text, \
                destination_ordinal::text, occurred_at, envelope_sha256 \
           FROM game_item_transfer_receipts \
          WHERE game_session_id = encode($1,'hex')::uuid \
            AND command_id = $2::text::numeric(20,0)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = &row {
        container_slot_tree::load_binding(tx, uuid_text(row.try_get("transaction_id")?)?).await?;
    }
    Ok(row)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedItemTransfer, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let quantity = |column: &str| -> std::result::Result<Option<u32>, DurabilityError> {
        row.try_get::<Option<i64>, _>(column)?
            .map(|value| u32::try_from(value).map_err(invalid))
            .transpose()
    };
    let shape = match row.try_get::<i16, _>("shape")? {
        1 => TransferShape::ContainerSlot,
        2 => TransferShape::NewEntry,
        3 => TransferShape::FullMerge,
        4 => TransferShape::TopUp,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    let receiver = match row.try_get::<Option<String>, _>("receiver_item_instance_id")? {
        Some(id) => Some(TransferReceiver {
            item_instance_id: uuid_text(&id)?,
            quantity_before: quantity("receiver_quantity_before")?
                .ok_or(DurabilityError::InvalidStoredState)?,
            quantity_after: quantity("receiver_quantity_after")?
                .ok_or(DurabilityError::InvalidStoredState)?,
        }),
        None => None,
    };
    let destination = match (
        row.try_get::<Option<String>, _>("destination_parent_item_instance_id")?,
        row.try_get::<Option<String>, _>("destination_ordinal")?,
    ) {
        (Some(parent), Some(ordinal)) => Some(ContainerEntryPosition {
            parent_item_instance_id: uuid_text(&parent)?,
            placement_ordinal: ordinal
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        }),
        (None, None) => None,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    let digest: Vec<u8> = row.try_get("envelope_sha256")?;
    Ok(CommittedItemTransfer {
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        envelope_sha256: digest
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        shape,
        source_item_instance_id: uuid_text(row.try_get("source_item_instance_id")?)?,
        source_quantity_before: quantity("source_quantity_before")?
            .ok_or(DurabilityError::InvalidStoredState)?,
        source_quantity_after: quantity("source_quantity_after")?
            .ok_or(DurabilityError::InvalidStoredState)?,
        receiver,
        destination,
    })
}

pub fn validate_facts(value: &ItemDefinitionFacts) -> Result<()> {
    mint_audit::check_technical_text(&value.definition.family)?;
    mint_audit::check_content_key(&value.definition.production_key)?;
    mint_audit::check_content_key(&value.definition.revision_ref)?;
    Ok(())
}

fn validate_request(request: &ItemTransferRequest) -> Result<()> {
    mint_audit::check_uuid_v7(&request.source_item_instance_id)?;
    validate_facts(&request.item)?;
    match (request.destination, request.backpack.as_ref()) {
        (ItemTransferDestination::ContainerSlot, None) => {}
        (ItemTransferDestination::MainBackpack, Some(backpack)) => validate_facts(backpack)?,
        _ => return Err(ItemTransferError::InvalidInput),
    }
    for revision in [
        &request.content_revision,
        &request.ruleset_revision,
        &request.sim_revision,
    ] {
        mint_audit::check_content_key(revision)?;
    }
    Ok(())
}

pub fn push_text(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    let length = u16::try_from(value.len()).map_err(|_| ItemTransferError::InvalidInput)?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(value);
    Ok(())
}

pub fn push_facts(out: &mut Vec<u8>, value: &ItemDefinitionFacts) -> Result<()> {
    push_text(out, value.definition.family.as_bytes())?;
    push_text(out, value.definition.production_key.as_bytes())?;
    push_text(out, value.definition.revision_ref.as_bytes())?;
    let (class, maximum) = match value.stack {
        ItemStackClass::NonStackable => (1_u8, 0),
        ItemStackClass::Stackable { proven_maximum } => (2, proven_maximum.unwrap_or(0)),
        ItemStackClass::Unknown => (3, 0),
    };
    out.push(class);
    out.extend_from_slice(&maximum.to_be_bytes());
    out.push(u8::from(value.container_capacity.is_some()));
    out.extend_from_slice(&value.container_capacity.unwrap_or(0).to_be_bytes());
    out.push(u8::from(value.container_slot_equip_pattern));
    Ok(())
}

/// Version byte plus SHA-256 over the complete intent: the CommandRef, the
/// fenced Character, the source item, the destination kind, the definition
/// facts and the interpretation revisions. The connection generation is not
/// part of the intent (DUR-03 §31).
fn legacy_intent_binding(
    request: &ItemTransferRequest,
    character_id: CharacterId,
) -> Result<[u8; 33]> {
    let mut canonical = Vec::new();
    canonical.extend_from_slice(request.command.game_session_id().as_bytes());
    canonical.extend_from_slice(&request.command.command_id().get().to_be_bytes());
    canonical.extend_from_slice(character_id.as_bytes());
    canonical.extend_from_slice(&request.source_item_instance_id);
    canonical.extend_from_slice(&destination_kind(request.destination).to_be_bytes());
    push_facts(&mut canonical, &request.item)?;
    match request.backpack.as_ref() {
        Some(backpack) => {
            canonical.push(1);
            push_facts(&mut canonical, backpack)?;
        }
        None => canonical.push(0),
    }
    for revision in [
        &request.content_revision,
        &request.ruleset_revision,
        &request.sim_revision,
    ] {
        push_text(&mut canonical, revision.as_bytes())?;
    }
    let mut out = [0_u8; 33];
    out[0] = 1;
    out[1..].copy_from_slice(&Sha256::digest(&canonical));
    Ok(out)
}

/// V2 binds the admitted generation and normalized weights without changing other writers'
/// shared v1 facts encoding. Only terminal v1 history is replayable.
fn intent_binding(request: &ItemTransferRequest, character_id: CharacterId) -> Result<[u8; 33]> {
    let mut canonical = legacy_intent_binding(request, character_id)?.to_vec();
    canonical.extend_from_slice(&request.weight_generation_digest);
    for facts in [Some(&request.item), request.backpack.as_ref()] {
        canonical.push(u8::from(facts.is_some()));
        if let Some(facts) = facts {
            canonical.push(u8::from(facts.weight.is_some()));
            canonical.extend_from_slice(&facts.weight.unwrap_or(0).to_be_bytes());
        }
    }
    let mut out = [0_u8; 33];
    out[0] = INTENT_BINDING_VERSION;
    out[1..].copy_from_slice(&Sha256::digest(&canonical));
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::foundation::CommandId;

    fn id(seed: u8) -> [u8; 16] {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    }

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        }
    }

    fn facts(key: &str, stack: ItemStackClass) -> ItemDefinitionFacts {
        ItemDefinitionFacts {
            weight: Some(1),
            definition: definition(key),
            stack,
            container_capacity: None,
            container_slot_equip_pattern: false,
        }
    }

    #[test]
    fn a_container_over_its_limit_names_itself_in_the_operator_log() {
        let full = GAMEITEM01_CONTAINER_ENTRIES_MAX as usize;
        let lines = oteryn_error_codes::capture(|| {
            assert!(check_entry_count(full).is_ok());
            assert!(matches!(
                check_entry_count(full + 1),
                Err(DurabilityError::InvalidStoredState)
            ));
        });
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("event=container_entries_over_limit"));
    }

    fn backpack_facts(capacity: u32) -> ItemDefinitionFacts {
        ItemDefinitionFacts {
            weight: Some(1),
            definition: definition("fixture:b3.backpack"),
            stack: ItemStackClass::NonStackable,
            container_capacity: Some(capacity),
            container_slot_equip_pattern: true,
        }
    }

    const COIN: ItemStackClass = ItemStackClass::Stackable {
        proven_maximum: None,
    };

    fn request() -> ItemTransferRequest {
        ItemTransferRequest {
            weight_generation_digest: [0xD1; 32],
            command: CommandRef::new(
                GameSessionId::decode(&id(50)).expect("session"),
                CommandId::new(7).expect("command"),
            ),
            source_item_instance_id: id(9),
            destination: ItemTransferDestination::MainBackpack,
            item: facts("fixture:b3.coin", COIN),
            backpack: Some(backpack_facts(20)),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
        }
    }

    #[test]
    fn intent_binding_covers_the_whole_intent_but_not_the_connection() {
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let base = intent_binding(&request(), character).expect("binding");
        assert_eq!(base[0], INTENT_BINDING_VERSION);
        let mutations: [fn(&mut ItemTransferRequest); 10] = [
            |r| {
                r.command = CommandRef::new(
                    r.command.game_session_id(),
                    CommandId::new(8).expect("command"),
                );
            },
            |r| r.source_item_instance_id = id(10),
            |r| {
                r.destination = ItemTransferDestination::ContainerSlot;
                r.backpack = None;
            },
            |r| r.item.stack = ItemStackClass::NonStackable,
            |r| {
                r.backpack = Some(backpack_facts(19));
            },
            |r| r.weight_generation_digest = [0xD2; 32],
            |r| r.item.weight = Some(2),
            |r| r.backpack.as_mut().expect("backpack").weight = None,
            |r| r.sim_revision = "sim-2".into(),
            |r| r.item.definition.revision_ref = "definition-r2".into(),
        ];
        for mutate in mutations {
            let mut changed = request();
            mutate(&mut changed);
            assert_ne!(intent_binding(&changed, character).expect("binding"), base);
        }
        let other = CharacterId::from_bytes(id(42)).expect("character");
        assert_ne!(intent_binding(&request(), other).expect("binding"), base);
    }

    #[test]
    fn invalid_input_fails_before_database_work() {
        assert!(validate_request(&request()).is_ok());
        let mut missing = request();
        missing.backpack = None;
        assert!(matches!(
            validate_request(&missing),
            Err(ItemTransferError::InvalidInput)
        ));
        let mut extra = request();
        extra.destination = ItemTransferDestination::ContainerSlot;
        assert!(matches!(
            validate_request(&extra),
            Err(ItemTransferError::InvalidInput)
        ));
        let mut long = request();
        long.item.definition.production_key = "k".repeat(513);
        assert!(matches!(
            validate_request(&long),
            Err(ItemTransferError::InvalidInput)
        ));
        let mut nil = request();
        nil.source_item_instance_id = [0; 16];
        assert!(matches!(
            validate_request(&nil),
            Err(ItemTransferError::InvalidInput)
        ));
    }
}
