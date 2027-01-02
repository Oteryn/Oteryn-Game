//! Core part of `gameplay_transport::actor_spell::native_combat_cast::from_memory`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::spell_items_abi::InventoryCustody;
use crate::durability::spell_items_abi::SpellItemOperation;

impl PreparedNativeCombatCast {
    /// Nothing stored belongs to this cast but its receipt.
    pub fn stores_nothing(&self) -> bool {
        self.timers.is_none()
            && self.training_request().is_none()
            && self.corpse_companion.is_none()
            && self.direct_companion.is_none()
            && self.carried_target.is_none()
            && self.field_policy_revision.is_none()
            && self.item_operations.is_empty()
            && self.field_removal.is_none()
            && self.item_creations.is_empty()
    }
}

impl PendingNativeCast {
    /// Whether what the cast read about its caster is still stored after its COMMIT. A rune out of
    /// a bag is nothing that a cast reads.
    pub fn writes_only_its_receipt(&self) -> bool {
        let from_a_bag = |operation: &SpellItemOperation| {
            matches!(operation, SpellItemOperation::ConsumeInventory(source)
                if matches!(source.custody, InventoryCustody::Container { .. }))
        };
        (self.request.operations.is_empty()
            || (self.legacy.is_some() && self.request.operations.iter().all(from_a_bag)))
            && self.prepared.training_request().is_none()
            && self.prepared.corpse_companion.is_none()
            && self.prepared.direct_companion.is_none()
    }
}
