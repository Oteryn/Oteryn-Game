//! PARITY-ITEM-TRANSFORMS-1: fixed, unbound map furniture rotates through ordinary USE.
//! Durable instances and house interiors remain with their existing custody owners.

pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_transform::plan_rotation;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_transform::{
    explicit_rotation_plan, rotate,
};
