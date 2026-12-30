//! Core part of `gameplay_transport::use_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::command_write::current_write;
use super::connection::UseCommand;
use super::item_view::ItemKey;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseError;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::gameplay_transport::AdmissionOwners;
use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;

/// The command that no carried owner had answered when its attempt began.
#[derive(Clone, Copy)]
pub struct FreshUse {
    pub command: u64,
    pub torch: bool,
}

#[derive(Default)]
pub struct Attempt {
    pub inventory: Option<(CurrentCharacterItemFence, Arc<ItemUseInventory>)>,
    pub fresh: Option<FreshUse>,
}

tokio::task_local! {
    pub static ATTEMPT: RefCell<Attempt>;
}

/// Every attempt of a command starts without any knowledge.
pub(super) fn with_use_attempt<F: Future>(future: F) -> impl Future<Output = F::Output> {
    ATTEMPT.scope(RefCell::default(), future)
}

/// After a write of this command nothing that was read before it is served.
fn known<T>(read: impl FnOnce(&Attempt) -> Option<T>) -> Option<T> {
    if current_write().has_issued_write() {
        return None;
    }
    ATTEMPT
        .try_with(|attempt| read(&attempt.borrow()))
        .ok()
        .flatten()
}

pub fn known_inventory(fence: CurrentCharacterItemFence) -> Option<Arc<ItemUseInventory>> {
    known(|attempt| {
        let (read_under, inventory) = attempt.inventory.as_ref()?;
        (*read_under == fence).then(|| Arc::clone(inventory))
    })
}

fn fresh(command: UseCommand) -> Option<FreshUse> {
    known(|attempt| attempt.fresh).filter(|fresh| fresh.command == command.command_id)
}

/// No owner of a carried USE has a receipt of this command: its own receipt read is not needed.
pub fn is_fresh(command: UseCommand) -> bool {
    fresh(command).is_some()
}

/// The command is fresh and its item is no torch.
pub fn rules_out_torch(command: UseCommand) -> bool {
    fresh(command).is_some_and(|fresh| !fresh.torch)
}

/// The command is fresh and the character carries `item`, so no Ground holds it.
pub fn is_fresh_and_carried(command: UseCommand, item: [u8; 16]) -> bool {
    is_fresh(command)
        && command
            .item_fence
            .and_then(known_inventory)
            .is_some_and(|inventory| inventory.definition_of(item).is_some())
}

/// The command is fresh and the carried `item` is of a kind which this owner does not take. The
/// owner declines without a pass. An item that is not carried is never ruled out here.
pub fn rules_out(
    command: UseCommand,
    item: Option<ItemKey>,
    takes: impl FnOnce(&TypedDefinitionRef) -> bool,
) -> bool {
    let (Some(ItemKey::Instance(item)), true) = (item, is_fresh(command)) else {
        return false;
    };
    command
        .item_fence
        .and_then(known_inventory)
        .is_some_and(|inventory| {
            inventory
                .definition_of(item)
                .is_some_and(|definition| !takes(definition))
        })
}

impl AdmissionOwners<'_, '_, '_> {
    /// The carried tree as this attempt first read it, or a read that the next owner is handed.
    pub async fn use_inventory(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Arc<ItemUseInventory>, ItemUseError> {
        if let Some(inventory) = known_inventory(fence) {
            return Ok(inventory);
        }
        let inventory = Arc::new(
            self.root
                .read_item_use_inventory(self.character, self.holder, fence)
                .await
                .inspect_err(|error| {
                    // Nothing was issued: a busy or cancelled read is asked again, not refused.
                    match error {
                        ItemUseError::Unavailable(DurabilityError::Database(
                            SqlxFailureClass::RetryableStatement,
                        )) => super::flag_checkout(DurabilityError::RootNotReady),
                        ItemUseError::Unavailable(error) => super::flag_checkout_ref(error),
                        _ => {}
                    }
                })?,
        );
        let _ = ATTEMPT.try_with(|attempt| {
            attempt.borrow_mut().inventory = Some((fence, Arc::clone(&inventory)));
        });
        Ok(inventory)
    }
}
