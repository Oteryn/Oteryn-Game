//! What one attempt of a USE has already read, handed from owner to owner.
//!
//! A USE walks a chain of owners until one takes it. Each owner needs the carried tree, and each
//! asks whether an earlier attempt of the command was answered. One attempt asks both once.
//! Nothing here admits a write: every owner proves its source again in its own transaction.

use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use super::item_view::ItemKey;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::{
    is_fresh, rules_out,
};
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::use_admission::forget_use_inventory;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_inventory(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Arc<ItemUseInventory>, ItemUseError> {
        self.owners.use_inventory(fence).await
    }

    pub(super) async fn admit_carried_use(
        &self,
        command: UseCommand,
        source: Option<ItemKey>,
    ) -> Result<(), DurabilityError> {
        self.items().admit_carried_use(command, source).await
    }
}
