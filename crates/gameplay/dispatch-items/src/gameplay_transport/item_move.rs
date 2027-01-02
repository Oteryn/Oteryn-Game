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

use crate::durability::character_equipment::EquipmentMoveRefusal;
use crate::durability::item_loop_move::LoopMoveRefusal;
use crate::durability::item_transfer::{
    ItemTransferError, ItemTransferOutcome, ItemTransferRefusal,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    EquipmentMove, LoopMove, LoopTarget,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    ItemKey, ItemViewDelta, SessionItemView,
};
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveOutcome, ItemMoveSelection, decode_item_move_intent_for,
    decode_item_move_intent_with_count_for,
};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

/// The §4 result of one refused loop move. The wire has no weight result: an overweight or
/// unknown-weight pickup is `REJECTED`.
pub const fn loop_outcome(refusal: LoopMoveRefusal) -> ItemMoveOutcome {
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
pub const fn loop_detail(refusal: LoopMoveRefusal) -> Option<RefusalDetail> {
    match refusal {
        LoopMoveRefusal::Overweight => Some(RefusalDetail::NotEnoughCapacity),
        LoopMoveRefusal::NotPickupable => Some(RefusalDetail::CannotPickup),
        LoopMoveRefusal::HouseAccess => Some(RefusalDetail::HouseItemMoveDenied),
        _ => None,
    }
}

/// The §4 result of one refused equipment move.
pub const fn equipment_outcome(refusal: EquipmentMoveRefusal) -> ItemMoveOutcome {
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
pub const INVENTORY_SNAPSHOT_ATTEMPTS: usize = 3;

/// What the connection does with one command 9.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum ItemMoveStep {
    /// The result, then the view deltas in order.
    Result(ItemMoveOutcome, Vec<ItemViewDelta>),
    /// PARITY-REFUSAL-DETAIL-1: a refusal without deltas whose cause its outcome folds; the
    /// detail reaches only a session that selected capability 66.
    Refused(ItemMoveOutcome, RefusalDetail),
    HolderBusy(crate::durability::HolderBusy),
    /// The receipt probe needs another holder turn before dispatch can continue.
    ReceiptHolderBusy(crate::durability::HolderBusy),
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
pub fn outcome_of(result: &Result<ItemTransferOutcome, CorpsePickupError>) -> ItemMoveOutcome {
    use crate::durability::item_transfer::ItemTransferRefusal as Refusal;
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
pub const fn detail_of(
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
pub fn refused(outcome: ItemMoveOutcome, detail: Option<RefusalDetail>) -> ItemMoveStep {
    match detail {
        Some(detail) => ItemMoveStep::Refused(outcome, detail),
        None => ItemMoveStep::Result(outcome, Vec::new()),
    }
}

pub fn decode_move(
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

/// `outcome`, or `REJECTED` when the session's selection does not admit it: the results 10 to
/// 12 are never sent without capability 12 (`BLOCKED` also with capability 11).
pub fn admitted(outcome: ItemMoveOutcome, selection: ItemMoveSelection) -> ItemMoveOutcome {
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

pub fn refused_loop_move(refusal: LoopMoveRefusal, selection: ItemMoveSelection) -> ItemMoveStep {
    let (outcome, detail) = (loop_outcome(refusal), loop_detail(refusal));
    // The client gets no cause here, so the log keeps it.
    if outcome == ItemMoveOutcome::Rejected && detail.is_none() {
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=item_move_refused cause={refusal:?}"
        ));
    }
    refused(admitted(outcome, selection), detail)
}

/// The move that `intent` asks for, if it goes from the carried tree as `view` shows it into one
/// of its containers or to the Ground. An end that is stale is refused by the owner.
pub fn carried_move(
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
pub fn worn_move(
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
pub fn corpse_loot(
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

pub fn retry_sql_step() -> ItemMoveStep {
    if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::current_write()
        == oteryn_gameplay_dispatch_core::gameplay_transport::command_write::WriteState::not_issued(
        )
    {
        ItemMoveStep::RetryPrecommitSql
    } else {
        ItemMoveStep::RetryReceiptSql
    }
}
