//! Core part of `gameplay_transport::item_move`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::item_view::ItemKey;
use crate::durability::character_equipment::EquipmentMoveRefusal;
use crate::durability::item_loop_move::LoopMoveRefusal;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, WorldTilePosition};

/// What the loop owner did with one `LoopMove`.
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
