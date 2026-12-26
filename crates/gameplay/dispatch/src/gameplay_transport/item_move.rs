//! ITEM-MOVE-1: command 9 (`ItemMoveIntentV1`, ITEM-MOVE-WIRE-0 §5) taking an entry of the open
//! corpse into the Character's main backpack, and (EQUIP-WIRE-1, ITEM-MOVE-WIRE-1 §4) equipping
//! a main backpack entry into a slot or unequipping a slot's item into the main backpack.
//!
//! - **Replay first.** The committed TRANSFER of the CommandRef, then its equipment receipt, then
//!   its item loop receipt, is looked up before the handle is resolved, so a command that committed before a reconnect
//!   answers `MOVED` although its handle is now stale.
//! - **Source.** Only an entry of the open corpse, shown in it and in reach on the Channel owner's
//!   observation (`corpse_open::within_reach`); the TRANSFER (`settle_corpse_pickup`) decides the
//!   rest.
//! - **Item loop (ITEM-LOOP-1, CP D1438).** Every other durable source goes to the loop owner
//!   ([`LoopMove`]): a main-backpack or nested entry into the main backpack or into a visible
//!   container of the carried tree (capability 14), whole or merged into the newest compatible
//!   stack (ITEM-MOVE-2a, BAGS-1, STACK-1); a carried item onto a Ground cell in reach (capability
//!   12 or 11), and a loop Ground item of the map view in reach back into the carried tree
//!   (ITEM-MOVE-2b). The owner decides the rest, the B3-3 weight included, in one transaction.
//! - **Equipment (capability 12).** A main backpack entry to a slot, or a slot's item to the main
//!   backpack, through the equipment owner in one transaction. Into an occupied slot the owner
//!   swaps the whole items atomically (ITEM-MOVE-2a) or refuses. A slot-to-slot move and any other
//!   source answer `NOT_SUPPORTED`; the main backpack itself is a container (`SLOT_MISMATCH`).
//! - **Direct equipment drag.** The item-loop transaction detaches a whole equipped item
//!   and places it in the selected container or reachable Ground cell.
//! - **Deltas.** After `MOVED` the open corpse's domain 11 delta and then the domain 9 delta
//!   follow the result; under capability 12 domain 9 carries the equipment.
//! - **Outcome recovery.** An uncertain write keeps its CommandId for receipt recovery. A failed
//!   receipt read on a parked command can return a refusal when no write was issued. A known
//!   commit keeps its result and any deferred projection is retried on the visibility cadence.

use super::connection::{FreshAdmissionAuthority, UseCommand};
use super::item_use::from_memory::Remembered;
use super::item_view::corpse_open::within_reach;
use super::item_view::{
    InventoryItems, ItemKey, ItemTargetObservation, ItemViewDelta, SessionItemView, UseItemTarget,
};
pub use crate::durability::character_equipment::{EquipmentMoveRefusal, EquipmentMoveReplay};
use crate::durability::item_loop_move::HouseMoveBinding;
pub use crate::durability::item_loop_move::{LoopMoveRefusal, LoopMoveReplay};
use crate::durability::item_transfer::{
    ItemTransferError, ItemTransferOutcome, ItemTransferRefusal,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::item_view::{
    EquipmentSlot, ItemMoveDestination, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
    decode_item_move_intent_for, decode_item_move_intent_with_count_for,
};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

/// One equipment move of command 9 (ITEM-MOVE-WIRE-1 §4), by the item's server-internal key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentMove {
    /// A main backpack entry into a free slot.
    Equip { item: ItemKey, to: EquipmentSlot },
    /// A slot's item into the main backpack.
    Unequip { item: ItemKey, from: EquipmentSlot },
}

/// Where one item loop move of command 9 puts its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopTarget {
    /// A direct entry of the main backpack.
    MainBackpack,
    /// A direct entry of this visible container of the carried tree.
    Container(ItemKey),
    /// The Ground cell, in reach of the actor.
    Ground(WorldTilePosition),
}

/// One item loop move of command 9 (ITEM-LOOP-1), by the source's server-internal key. The whole
/// stack moves when `count` is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopMove {
    pub item: ItemKey,
    /// Explicit requested quantity, bound into the existing durable receipt.
    pub count: Option<u32>,
    pub target: LoopTarget,
    /// Capability 510: the slot a placed entry takes in a carried target container's view order
    /// (newest first); past the last entry is last. `None` is the default first slot.
    pub slot: Option<u32>,
}

/// What the loop owner did with one [`LoopMove`].
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMoveResult {
    Committed,
    /// Temporary snapshot or statement contention.
    Busy,
    /// The holder refused checkout. A partial map pickup resumes from its MINT receipt.
    HolderBusy(super::HolderBusy),
    /// Nothing was written.
    Refused(LoopMoveRefusal),
    /// The Ground cell of a drop or a pickup is out of the actor's reach; nothing was written.
    TooFar,
    /// The write was never attempted or rolled back under brief contention.
    Retry,
    /// Whether it committed is unknown: the replay decides on the resend.
    Unknown,
}

/// The §4 result of one refused loop move. The wire has no weight result: an overweight or
/// unknown-weight pickup is `REJECTED`.
pub(super) const fn loop_outcome(refusal: LoopMoveRefusal) -> ItemMoveOutcome {
    match refusal {
        LoopMoveRefusal::Stale => ItemMoveOutcome::Stale,
        LoopMoveRefusal::NoBackpack => ItemMoveOutcome::NoBackpack,
        LoopMoveRefusal::NoRoom => ItemMoveOutcome::NoRoom,
        LoopMoveRefusal::Blocked => ItemMoveOutcome::Blocked,
        LoopMoveRefusal::NotSupported => ItemMoveOutcome::NotSupported,
        LoopMoveRefusal::NotPickupable => ItemMoveOutcome::NotPickupable,
        LoopMoveRefusal::Overweight
        | LoopMoveRefusal::WeightUnknown
        | LoopMoveRefusal::HouseAccess
        | LoopMoveRefusal::Rejected => ItemMoveOutcome::Rejected,
    }
}

/// PARITY-REFUSAL-DETAIL-1: the cause [`loop_outcome`] folds into `REJECTED` that Canary names
/// (`RETURNVALUE_NOTENOUGHCAPACITY`); `None` leaves the outcome's own detail.
pub(super) const fn loop_detail(refusal: LoopMoveRefusal) -> Option<RefusalDetail> {
    match refusal {
        LoopMoveRefusal::Overweight => Some(RefusalDetail::NotEnoughCapacity),
        LoopMoveRefusal::NotPickupable => Some(RefusalDetail::CannotPickup),
        LoopMoveRefusal::HouseAccess => Some(RefusalDetail::HouseItemMoveDenied),
        _ => None,
    }
}

/// What the equipment owner did with one [`EquipmentMove`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum EquipmentMoveResult {
    Busy(super::HolderBusy),
    Committed,
    /// An earlier kill reward still owns the equipment qualification.
    Deferred,
    /// Nothing was written.
    Refused(EquipmentMoveRefusal),
    /// Whether it committed is unknown: the replay decides on the resend.
    Unknown,
}

/// The §4 result of one refused equipment move.
pub(super) const fn equipment_outcome(refusal: EquipmentMoveRefusal) -> ItemMoveOutcome {
    match refusal {
        EquipmentMoveRefusal::Stale => ItemMoveOutcome::Stale,
        EquipmentMoveRefusal::NoBackpack => ItemMoveOutcome::NoBackpack,
        EquipmentMoveRefusal::NoRoom => ItemMoveOutcome::NoRoom,
        EquipmentMoveRefusal::SlotMismatch => ItemMoveOutcome::SlotMismatch,
        EquipmentMoveRefusal::RequirementNotMet => ItemMoveOutcome::RequirementNotMet,
        EquipmentMoveRefusal::Occupied | EquipmentMoveRefusal::TimedNotHosted => {
            ItemMoveOutcome::NotSupported
        }
        EquipmentMoveRefusal::Rejected => ItemMoveOutcome::Rejected,
    }
}

/// How many times [`observe_inventory`] reads the two custody halves before it gives up.
pub(super) const INVENTORY_SNAPSHOT_ATTEMPTS: usize = 3;

/// Domain 9's content for `view`: the main backpack and its entries, and under capability 12 the
/// occupied equipment slots. The two halves are separate durable reads, so under capability 12
/// the equipment is read before and after the backpack. The pair is kept only when both equipment
/// reads agree and no item is in both halves; otherwise an equipment move committed between the
/// reads, and the pair is read again. `None` when a half cannot be read or the halves never
/// agree within [`INVENTORY_SNAPSHOT_ATTEMPTS`].
pub(super) async fn observe_inventory<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    view: &SessionItemView,
) -> Option<InventoryItems> {
    match authority.remembered_inventory(game_session_id, view).await {
        Remembered::Known(inventory) => return Some(inventory),
        Remembered::Behind => return None,
        Remembered::Stored => {}
    }
    if !view.equip_drop() {
        return authority
            .observe_character_inventory(actor, game_session_id)
            .await;
    }
    for _ in 0..INVENTORY_SNAPSHOT_ATTEMPTS {
        let before = authority
            .observe_character_equipment(actor, game_session_id)
            .await?;
        let mut inventory = authority
            .observe_character_inventory(actor, game_session_id)
            .await?;
        let after = authority
            .observe_character_equipment(actor, game_session_id)
            .await?;
        let worn_in_backpack = after.iter().any(|(_, worn)| {
            inventory
                .main_backpack
                .iter()
                .chain(&inventory.entries)
                .any(|entry| entry.key == worn.key)
        });
        if before == after && !worn_in_backpack {
            inventory.equipment = after;
            return Some(inventory);
        }
    }
    None
}

/// What the connection does with one command 9.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub(super) enum ItemMoveStep {
    /// The result, then the view deltas in order.
    Result(ItemMoveOutcome, Vec<ItemViewDelta>),
    /// PARITY-REFUSAL-DETAIL-1: a refusal without deltas whose cause its outcome folds; the
    /// detail reaches only a session that selected capability 66.
    Refused(ItemMoveOutcome, RefusalDetail),
    HolderBusy(super::HolderBusy),
    /// The receipt probe needs another holder turn before dispatch can continue.
    ReceiptHolderBusy(super::HolderBusy),
    /// An earlier kill reward deferred this move before any equipment write.
    Deferred,
    /// Retry within the SQL budget; no item move was committed by this attempt.
    RetryPrecommitSql,
    /// Retry within the SQL budget; reading the prior outcome did not succeed.
    RetryReceiptSql,
    /// A receipt read failed before this attempt issued a mutation.
    ReceiptUnavailable,
    /// A mutation may have issued without a known outcome.
    IssuedUnknown,
}

/// The admission result for a corpse entry after the wire-level precheck.
#[derive(Debug)]
pub enum CorpsePickupError {
    TooFar,
    SourceMismatch,
    Content(crate::combat_pickup::PickupContentError),
    Transfer(ItemTransferError),
}

impl From<ItemTransferError> for CorpsePickupError {
    fn from(error: ItemTransferError) -> Self {
        Self::Transfer(error)
    }
}

/// The WIRE-0 §5 result of one corpse-entry TRANSFER.
pub(super) fn outcome_of(
    result: &Result<ItemTransferOutcome, CorpsePickupError>,
) -> ItemMoveOutcome {
    use ItemTransferRefusal as Refusal;
    match result {
        Ok(ItemTransferOutcome::Committed(_) | ItemTransferOutcome::AlreadyCommitted(_)) => {
            ItemMoveOutcome::Moved
        }
        Err(CorpsePickupError::TooFar) => ItemMoveOutcome::TooFar,
        Err(CorpsePickupError::SourceMismatch) => ItemMoveOutcome::Stale,
        Err(CorpsePickupError::Content(_)) => ItemMoveOutcome::Rejected,
        Err(CorpsePickupError::Transfer(error)) => match error {
            ItemTransferError::Refused(refusal) => match refusal {
                Refusal::SourceNotOnGround => ItemMoveOutcome::Stale,
                Refusal::NoMainBackpack => ItemMoveOutcome::NoBackpack,
                Refusal::MainBackpackFull => ItemMoveOutcome::NoRoom,
                Refusal::CorpseExclusiveWindow => ItemMoveOutcome::NotOwner,
                Refusal::CorpseNotPickupable => ItemMoveOutcome::NotPickupable,
                Refusal::ContainerNotEmpty => ItemMoveOutcome::NotSupported,
                Refusal::WeightUnknown
                | Refusal::WeightGenerationMismatch
                | Refusal::WeightDefinitionMismatch
                | Refusal::Overweight
                | Refusal::DefinitionMismatch
                | Refusal::UnknownStackClass
                | Refusal::UnsupportedStackMaximum
                | Refusal::QuantityAboveStackMaximum
                | Refusal::NotContainerSlotEquippable
                | Refusal::ContainerSlotOccupied
                | Refusal::UnsupportedContainerCapacity => ItemMoveOutcome::Rejected,
            },
            ItemTransferError::InvalidInput
            | ItemTransferError::CapacityExceeded
            | ItemTransferError::AuthorityRejected
            | ItemTransferError::ConflictingCause
            | ItemTransferError::ConflictingCandidate
            | ItemTransferError::Unavailable(_) => ItemMoveOutcome::Rejected,
        },
    }
}

/// PARITY-REFUSAL-DETAIL-1: the cause [`outcome_of`] folds into `REJECTED` that Canary names.
pub(super) const fn detail_of(
    result: &Result<ItemTransferOutcome, CorpsePickupError>,
) -> Option<RefusalDetail> {
    match result {
        Err(CorpsePickupError::Transfer(ItemTransferError::Refused(
            ItemTransferRefusal::Overweight,
        ))) => Some(RefusalDetail::NotEnoughCapacity),
        _ => None,
    }
}

/// The step of a refusal without deltas: [`ItemMoveStep::Refused`] when it has a detail.
fn refused(outcome: ItemMoveOutcome, detail: Option<RefusalDetail>) -> ItemMoveStep {
    match detail {
        Some(detail) => ItemMoveStep::Refused(outcome, detail),
        None => ItemMoveStep::Result(outcome, Vec::new()),
    }
}

/// One command 9 of an admitted session that selected capability 4.
#[cfg(test)]
pub(super) async fn item_move<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    selection: ItemMoveSelection,
    stack_count: bool,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    item_move_inner(
        authority,
        actor,
        command,
        payload,
        selection,
        stack_count,
        false,
        false,
        None,
        view,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn item_move_with_house_capacity<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    selection: ItemMoveSelection,
    stack_count: bool,
    house_capacity_v2: bool,
    house_probe_complete: bool,
    house_views: Option<&super::container_view::ContainerViewState>,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    item_move_inner(
        authority,
        actor,
        command,
        payload,
        selection,
        stack_count,
        house_capacity_v2,
        house_probe_complete,
        house_views,
        view,
    )
    .await
}

pub(super) fn decode_move(
    payload: &[u8],
    selection: ItemMoveSelection,
    stack_count: bool,
) -> Result<
    (
        oteryn_protocol_oteryn::item_view::ItemMoveIntent,
        Option<u32>,
    ),
    oteryn_protocol_oteryn::item_view::ItemViewWireError,
> {
    if stack_count {
        decode_item_move_intent_with_count_for(payload, selection)
    } else {
        decode_item_move_intent_for(payload, selection).map(|intent| (intent, None))
    }
}

#[allow(clippy::too_many_arguments)]
async fn item_move_inner<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    selection: ItemMoveSelection,
    stack_count: bool,
    house_capacity_v2: bool,
    house_probe_complete: bool,
    house_views: Option<&super::container_view::ContainerViewState>,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    let decoded = decode_move(payload, selection, stack_count);
    let Ok((intent, count)) = decoded else {
        return ItemMoveStep::Result(ItemMoveOutcome::Rejected, Vec::new());
    };
    use super::{ReceiptOutcome, ReceiptReadFailure};
    match replay(authority, actor, command, view, house_probe_complete).await {
        Ok(ReceiptOutcome::NotIssued) => {}
        Ok(ReceiptOutcome::Committed(replay)) => return replay,
        Ok(ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetrySql)) => {
            return ItemMoveStep::RetryReceiptSql;
        }
        Ok(ReceiptOutcome::ReceiptReadFailed(
            ReceiptReadFailure::Unavailable
            | ReceiptReadFailure::Deadline
            | ReceiptReadFailure::RetainedOwner,
        )) => return ItemMoveStep::ReceiptUnavailable,
        Ok(ReceiptOutcome::IssuedUnknown(_)) => return ItemMoveStep::IssuedUnknown,
        Err(busy) => return ItemMoveStep::ReceiptHolderBusy(busy),
    }
    execute_move(
        authority,
        actor,
        command,
        intent,
        payload,
        selection,
        count,
        house_capacity_v2,
        house_views,
        view,
    )
    .await
}

pub(super) async fn replay<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
    house_probe_complete: bool,
) -> Result<super::ReceiptOutcome<ItemMoveStep>, super::HolderBusy> {
    use super::{ReceiptOutcome, ReceiptReadFailure};
    match Box::pin(authority.committed_item_move(actor, command)).await {
        Ok(Some(_)) => {
            return Ok(ReceiptOutcome::Committed(
                committed(authority, actor, command, view).await,
            ));
        }
        Ok(None) => {}
        Err(ItemTransferError::Unavailable(error)) => {
            if let Some(busy) = super::checkout_outcome(&error) {
                return Err(busy);
            }
            if super::loop_move::retryable_move_error(&error) {
                return Ok(ReceiptOutcome::ReceiptReadFailed(
                    ReceiptReadFailure::RetrySql,
                ));
            }
            return Ok(ReceiptOutcome::ReceiptReadFailed(
                ReceiptReadFailure::Unavailable,
            ));
        }
        Err(_) => {
            return Ok(ReceiptOutcome::Committed(ItemMoveStep::Result(
                ItemMoveOutcome::Rejected,
                Vec::new(),
            )));
        }
    }
    let probe = Box::pin(authority.probe_equipment_move_receipt(actor, command)).await?;
    if !probe.is_not_issued() {
        return Ok(item_receipt_dispatch(authority, actor, command, view, probe).await);
    }
    if house_probe_complete {
        return Ok(ReceiptOutcome::not_issued());
    }
    let probe = Box::pin(authority.probe_loop_move_receipt(actor, command)).await?;
    Ok(item_receipt_dispatch(authority, actor, command, view, probe).await)
}

async fn item_receipt_dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
    probe: super::ReceiptOutcome<ItemMoveOutcome>,
) -> super::ReceiptOutcome<ItemMoveStep> {
    use super::ReceiptOutcome;
    match probe {
        ReceiptOutcome::NotIssued => ReceiptOutcome::not_issued(),
        ReceiptOutcome::ReceiptReadFailed(error) => ReceiptOutcome::ReceiptReadFailed(error),
        ReceiptOutcome::IssuedUnknown(pending) => ReceiptOutcome::IssuedUnknown(pending),
        ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => {
            ReceiptOutcome::Committed(committed(authority, actor, command, view).await)
        }
        ReceiptOutcome::Committed(refusal) => {
            ReceiptOutcome::Committed(ItemMoveStep::Result(refusal, Vec::new()))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_move<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: oteryn_protocol_oteryn::item_view::ItemMoveIntent,
    payload: &[u8],
    selection: ItemMoveSelection,
    count: Option<u32>,
    house_capacity_v2: bool,
    house_views: Option<&super::container_view::ContainerViewState>,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    let Some(source) = view.resolve(intent.source) else {
        return ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new());
    };
    let source_parent = if view.equipped_slot(&source).is_none()
        && let Some(views) = house_views
    {
        let Ok(parent) = views.observed_item_parent(source) else {
            return ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new());
        };
        parent
    } else {
        None
    };
    let binding = HouseMoveBinding {
        wire: payload,
        source_parent,
    };
    if count.is_some()
        && (matches!(intent.destination, ItemMoveDestination::Equipment(_))
            || !matches!(source, ItemKey::Instance(_))
            || view.equipped_slot(&source).is_some()
            || view.open_corpse_of(&source).is_some())
    {
        return ItemMoveStep::Result(ItemMoveOutcome::NotSupported, Vec::new());
    }
    let request = match intent.destination {
        ItemMoveDestination::Equipment(to) => {
            if view.is_main_backpack(&source) {
                return ItemMoveStep::Result(ItemMoveOutcome::SlotMismatch, Vec::new());
            }
            // An occupied slot reaches the owner, which swaps atomically or refuses
            // (ITEM-MOVE-2a); a view that does not show the slots never moves into one.
            if !view.equip_drop() || !view.is_backpack_entry(&source) {
                return ItemMoveStep::Result(ItemMoveOutcome::NotSupported, Vec::new());
            }
            let now = tokio::time::Instant::now();
            if to == EquipmentSlot::Necklace
                && !view.admit_necklace(command.command_id, &source, now)
            {
                return refused(ItemMoveOutcome::Rejected, Some(RefusalDetail::Exhausted));
            }
            EquipmentMove::Equip { item: source, to }
        }
        ItemMoveDestination::MainBackpack => match view.equipped_slot(&source) {
            Some(from) => EquipmentMove::Unequip { item: source, from },
            None if view.open_corpse_of(&source).is_some() => {
                return take_from_corpse(authority, actor, command, source, view).await;
            }
            None => {
                let target = LoopTarget::MainBackpack;
                return loop_move(
                    authority,
                    actor,
                    command,
                    selection,
                    source,
                    target,
                    None,
                    count,
                    house_capacity_v2,
                    binding,
                    view,
                )
                .await;
            }
        },
        ItemMoveDestination::Container(handle, slot) => {
            let Some(container) = view.resolve(handle) else {
                return ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new());
            };
            let target = if view.is_main_backpack(&container) {
                LoopTarget::MainBackpack
            } else {
                LoopTarget::Container(container)
            };
            return loop_move(
                authority,
                actor,
                command,
                selection,
                source,
                target,
                slot,
                count,
                house_capacity_v2,
                binding,
                view,
            )
            .await;
        }
        ItemMoveDestination::Ground(mut at) => {
            at.floor = -at.floor;
            let target = LoopTarget::Ground(at);
            return loop_move(
                authority,
                actor,
                command,
                selection,
                source,
                target,
                None,
                count,
                house_capacity_v2,
                binding,
                view,
            )
            .await;
        }
    };
    match authority.move_equipment(actor, command, request).await {
        EquipmentMoveResult::Committed => committed(authority, actor, command, view).await,
        EquipmentMoveResult::Busy(busy) => ItemMoveStep::HolderBusy(busy),
        EquipmentMoveResult::Deferred => ItemMoveStep::Deferred,
        EquipmentMoveResult::Unknown => ItemMoveStep::IssuedUnknown,
        EquipmentMoveResult::Refused(refusal) => {
            ItemMoveStep::Result(admitted(equipment_outcome(refusal), selection), Vec::new())
        }
    }
}

/// `outcome`, or `REJECTED` when the session's selection does not admit it: the results 10 to
/// 12 are never sent without capability 12 (`BLOCKED` also with capability 11).
fn admitted(outcome: ItemMoveOutcome, selection: ItemMoveSelection) -> ItemMoveOutcome {
    let admitted = match outcome {
        ItemMoveOutcome::SlotMismatch | ItemMoveOutcome::RequirementNotMet => selection.equip_drop,
        ItemMoveOutcome::Blocked => selection.equip_drop || selection.world_interaction,
        _ => true,
    };
    if admitted {
        outcome
    } else {
        ItemMoveOutcome::Rejected
    }
}

/// ITEM-LOOP-1 / MAP-PICKUP-1: a durable item or eligible base-map entry into the carried
/// tree or Ground through the loop owner. Equipped sources name their exact slot
/// so the owner can detach them in the destination transaction.
#[allow(clippy::too_many_arguments)]
async fn loop_move<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    selection: ItemMoveSelection,
    source: ItemKey,
    target: LoopTarget,
    slot: Option<u32>,
    count: Option<u32>,
    house_capacity_v2: bool,
    binding: HouseMoveBinding<'_>,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    let supported = matches!(source, ItemKey::Instance(_))
        || matches!(
            (source, target),
            (ItemKey::InboxEntry(_), LoopTarget::MainBackpack)
        )
        || matches!(
            (source, target),
            (
                ItemKey::MapAdded(_),
                LoopTarget::MainBackpack | LoopTarget::Container(ItemKey::Instance(_))
            )
        )
        || matches!(
            (source, target),
            (
                ItemKey::MapBase { .. },
                LoopTarget::MainBackpack
                    | LoopTarget::Container(ItemKey::Instance(_))
                    | LoopTarget::Ground(_)
            )
        );
    if !supported || view.is_main_backpack(&source) {
        return ItemMoveStep::Result(ItemMoveOutcome::NotSupported, Vec::new());
    }
    let equipped_slot = match view.equipped_slot(&source) {
        Some(slot) => match oteryn_protocol_oteryn::item_view::durable_slot(slot) {
            Some(slot) => Some(slot),
            None => return ItemMoveStep::Result(ItemMoveOutcome::NotSupported, Vec::new()),
        },
        None => None,
    };
    let request = LoopMove {
        item: source,
        count,
        target,
        slot,
    };
    match authority
        .move_loop_item_with_source_from_wire(
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            equipped_slot,
        )
        .await
    {
        LoopMoveResult::Committed => committed(authority, actor, command, view).await,
        LoopMoveResult::TooFar => ItemMoveStep::Result(ItemMoveOutcome::TooFar, Vec::new()),
        // Command 9 already has a refresh-and-retry result for an attempt
        // that could not obtain current proof. Keep its negotiated wire shape.
        LoopMoveResult::Busy => ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new()),
        LoopMoveResult::HolderBusy(busy) => ItemMoveStep::HolderBusy(busy),
        LoopMoveResult::Unknown => ItemMoveStep::IssuedUnknown,
        LoopMoveResult::Retry => retry_sql_step(),
        LoopMoveResult::Refused(refusal) => refused_loop_move(refusal, selection),
    }
}

fn refused_loop_move(refusal: LoopMoveRefusal, selection: ItemMoveSelection) -> ItemMoveStep {
    let (outcome, detail) = (loop_outcome(refusal), loop_detail(refusal));
    // The client gets no cause here, so the log keeps it.
    if outcome == ItemMoveOutcome::Rejected && detail.is_none() {
        super::operator_event(&format!("event=item_move_refused cause={refusal:?}"));
    }
    refused(admitted(outcome, selection), detail)
}

/// The move that `intent` asks for, if it goes from the carried tree as `view` shows it into one
/// of its containers or to the Ground. An end that is stale is refused by the owner.
fn carried_move(
    intent: &oteryn_protocol_oteryn::item_view::ItemMoveIntent,
    count: Option<u32>,
    view: &SessionItemView,
) -> Option<LoopMove> {
    let item = view.resolve(intent.source)?;
    if !matches!(item, ItemKey::Instance(_))
        || view.is_main_backpack(&item)
        || view.equipped_slot(&item).is_some()
        || view.open_corpse_of(&item).is_some()
    {
        return None;
    }
    let (target, slot) = match intent.destination {
        ItemMoveDestination::MainBackpack => (LoopTarget::MainBackpack, None),
        ItemMoveDestination::Container(handle, slot) => match view.resolve(handle)? {
            container if view.is_main_backpack(&container) => (LoopTarget::MainBackpack, slot),
            container => (LoopTarget::Container(container), slot),
        },
        ItemMoveDestination::Ground(mut at) => {
            at.floor = at.floor.checked_neg()?;
            (LoopTarget::Ground(at), None)
        }
        ItemMoveDestination::Equipment(_) => return None,
    };
    Some(LoopMove {
        item,
        count,
        target,
        slot,
    })
}

/// The item that `intent` puts into a slot or takes off, if `view` shows it there. As
/// [`execute_move`] reads it.
fn worn_move(
    intent: &oteryn_protocol_oteryn::item_view::ItemMoveIntent,
    count: Option<u32>,
    view: &SessionItemView,
) -> Option<EquipmentMove> {
    let item = view.resolve(intent.source)?;
    if count.is_some() || !view.equip_drop() || view.is_main_backpack(&item) {
        return None;
    }
    match intent.destination {
        ItemMoveDestination::Equipment(to) => view
            .is_backpack_entry(&item)
            .then_some(EquipmentMove::Equip { item, to }),
        ItemMoveDestination::MainBackpack => view
            .equipped_slot(&item)
            .map(|from| EquipmentMove::Unequip { item, from }),
        ItemMoveDestination::Container(..) | ItemMoveDestination::Ground(_) => None,
    }
}

/// The corpse and its entry that `intent` takes whole into the main backpack, if the open corpse
/// of `view` shows that entry.
fn corpse_loot(
    intent: &oteryn_protocol_oteryn::item_view::ItemMoveIntent,
    count: Option<u32>,
    view: &SessionItemView,
) -> Option<(ItemKey, ItemKey)> {
    let entry = view.resolve(intent.source)?;
    if count.is_some()
        || !matches!(intent.destination, ItemMoveDestination::MainBackpack)
        || view.equipped_slot(&entry).is_some()
    {
        return None;
    }
    Some((view.open_corpse_of(&entry)?, entry))
}

/// Command 9 answered from the memory of the Channel, before every owner that asks the
/// database. `None`: nothing has happened, and the owners decide.
pub(super) async fn move_from_memory<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    selection: ItemMoveSelection,
    (intent, count): (
        &oteryn_protocol_oteryn::item_view::ItemMoveIntent,
        Option<u32>,
    ),
    view: &mut SessionItemView,
) -> Option<ItemMoveStep> {
    // The answer of the first send was lost. Its handles may be stale now.
    if authority.moved_from_memory(actor, command).await {
        return Some(moved_again(authority, actor, command, view).await);
    }
    let loot = corpse_loot(intent, count, view);
    let result = if let Some((corpse, entry)) = loot {
        authority
            .loot_from_memory(actor, command, corpse, entry)
            .await?
    } else if let Some(request) = worn_move(intent, count, view) {
        authority.equip_from_memory(actor, command, request).await?
    } else {
        let request = carried_move(intent, count, view)?;
        authority.move_from_memory(actor, command, request).await?
    };
    match result {
        LoopMoveResult::Committed if loot.is_some() => {
            Some(committed(authority, actor, command, view).await)
        }
        LoopMoveResult::Committed => Some(moved_inside(authority, actor, command, view).await),
        LoopMoveResult::Refused(refusal) => Some(refused_loop_move(refusal, selection)),
        LoopMoveResult::Busy
        | LoopMoveResult::HolderBusy(_)
        | LoopMoveResult::TooFar
        | LoopMoveResult::Retry
        | LoopMoveResult::Unknown => None,
    }
}

/// `MOVED` for a repeated command that memory answered before. It may have been loot, so an open
/// corpse is shown again as well.
pub(super) async fn moved_again<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    if view.continuity().open_corpse.is_some() {
        committed(authority, actor, command, view).await
    } else {
        moved_inside(authority, actor, command, view).await
    }
}

/// `MOVED` with the new inventory. A move inside the carried tree leaves an open corpse alone.
async fn moved_inside<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    super::record_committed();
    let delta = moved_inventory(authority, actor, command, view).await;
    ItemMoveStep::Result(
        ItemMoveOutcome::Moved,
        delta.flatten().into_iter().collect(),
    )
}

pub(super) fn retry_sql_step() -> ItemMoveStep {
    if crate::gameplay_transport::current_write()
        == crate::gameplay_transport::WriteState::not_issued()
    {
        ItemMoveStep::RetryPrecommitSql
    } else {
        ItemMoveStep::RetryReceiptSql
    }
}

/// ITEM-MOVE-1: an entry of the open corpse into the main backpack.
async fn take_from_corpse<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    entry: ItemKey,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    let Some(corpse) = view.open_corpse_of(&entry) else {
        return ItemMoveStep::Result(ItemMoveOutcome::NotSupported, Vec::new());
    };
    match authority.observe_item_target(actor, corpse).await {
        Some(ItemTargetObservation {
            actor: position,
            target:
                UseItemTarget::Corpse {
                    position: at,
                    contents,
                },
        }) if contents.iter().any(|item| item.key == entry) => {
            if !within_reach(position, at) {
                return ItemMoveStep::Result(ItemMoveOutcome::TooFar, Vec::new());
            }
        }
        _ => return ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new()),
    }
    let result = authority
        .take_corpse_entry(actor, command, corpse, entry)
        .await;
    if let Err(CorpsePickupError::Transfer(ItemTransferError::Unavailable(error))) = &result {
        return super::checkout_outcome(error)
            .map_or(ItemMoveStep::IssuedUnknown, ItemMoveStep::HolderBusy);
    }
    match outcome_of(&result) {
        ItemMoveOutcome::Moved => committed(authority, actor, command, view).await,
        outcome => {
            let detail = detail_of(&result);
            // As in `refused_loop_move`: the client gets no cause here, so the log keeps it.
            if outcome == ItemMoveOutcome::Rejected
                && detail.is_none()
                && let Err(error) = &result
            {
                super::operator_event(&format!("event=item_move_refused cause={error:?}"));
            }
            refused(outcome, detail)
        }
    }
}

/// `MOVED`, then the open corpse's domain 11 delta and the domain 9 delta. The backpack view is
/// updated first: an entry taken whole keeps its ItemKey, so it moves from the corpse view into
/// the backpack view and keeps its handle instead of leaving every view in between.
async fn committed<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
) -> ItemMoveStep {
    super::record_committed();
    ItemMoveStep::Result(
        ItemMoveOutcome::Moved,
        moved(authority, actor, command, view).await,
    )
}

pub(super) async fn moved<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
) -> Vec<ItemViewDelta> {
    view.corpse_refresh_pending = view.continuity().open_corpse.is_some();
    let Some(inventory_delta) = moved_inventory(authority, actor, command, view).await else {
        return Vec::new();
    };
    let corpse_delta = refresh_corpse_projection(authority, actor, view).await;
    corpse_delta.into_iter().chain(inventory_delta).collect()
}

/// The domain 9 delta after a move. `None` when the inventory cannot be shown yet.
async fn moved_inventory<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    view: &mut SessionItemView,
) -> Option<Option<ItemViewDelta>> {
    let Ok(Some(inventory)) = super::detect_parked_command(observe_inventory(
        authority,
        actor,
        command.game_session_id,
        view,
    ))
    .await
    else {
        view.inventory_refresh_pending = true;
        super::operator_event("event=item_move_projection_failed stage=inventory");
        return None;
    };
    let Ok(inventory_delta) = view.inventory_committed(inventory) else {
        view.inventory_refresh_pending = true;
        super::operator_event("event=item_move_projection_failed stage=inventory");
        return None;
    };
    Some(inventory_delta)
}

pub(super) async fn refresh_corpse_projection<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    view: &mut SessionItemView,
) -> Option<ItemViewDelta> {
    view.corpse_refresh_pending = false;
    let corpse = view.continuity().open_corpse?;
    match super::detect_parked_command(authority.observe_item_target(actor, corpse)).await {
        Ok(observation) => match view.open_corpse_committed(observation) {
            Ok(delta) => return delta,
            Err(_) => view.corpse_refresh_pending = true,
        },
        Err(_) => view.corpse_refresh_pending = true,
    }
    super::operator_event("event=item_move_projection_failed stage=corpse");
    None
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_move_tests.rs"]
mod tests;
