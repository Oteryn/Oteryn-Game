//! Core part of `gameplay_transport::actor_spell::native_combat_cast::native_world_item_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::spell_item_transaction as item_tx;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedTargetBinding {
    pub instance: [u8; 16],
    pub revision: u64,
    pub definition: crate::durability::item_mint::TypedDefinitionRef,
    pub custody: crate::durability::spell_items_abi::InventoryCustody,
}

impl CarriedTargetBinding {
    pub fn from_current(target: &item_tx::CarriedSpellTarget) -> Self {
        Self {
            instance: target.item_instance(),
            revision: target.state_revision(),
            definition: target.definition().clone(),
            custody: target.custody().clone(),
        }
    }
}
