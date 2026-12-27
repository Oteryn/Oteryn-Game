//! What one attempt of a USE has already read, handed from owner to owner.
//!
//! A USE walks a chain of owners until one takes it. Each owner needs the carried tree, and each
//! asks whether an earlier attempt of the command was answered. One attempt asks both once.
//! Nothing here admits a write: every owner proves its source again in its own transaction.

use super::ComposedFreshAdmission;
use super::command_write::current_write;
use super::connection::UseCommand;
use super::item_view::ItemKey;
use crate::durability::DurabilityError;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory, UseQuestion};
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};
use std::{cell::RefCell, future::Future, sync::Arc};

/// The command that no carried owner had answered when its attempt began.
#[derive(Clone, Copy)]
struct FreshUse {
    command: u64,
    torch: bool,
}

#[derive(Default)]
struct Attempt {
    inventory: Option<(CurrentCharacterItemFence, Arc<ItemUseInventory>)>,
    fresh: Option<FreshUse>,
}

tokio::task_local! {
    static ATTEMPT: RefCell<Attempt>;
}

/// Every attempt of a command starts without any knowledge.
pub(super) fn with_use_attempt<F: Future>(future: F) -> impl Future<Output = F::Output> {
    ATTEMPT.scope(RefCell::default(), future)
}

/// A write of the owner that calls this can change what the character carries.
pub(super) fn forget_use_inventory() {
    let _ = ATTEMPT.try_with(|attempt| attempt.borrow_mut().inventory = None);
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

fn known_inventory(fence: CurrentCharacterItemFence) -> Option<Arc<ItemUseInventory>> {
    known(|attempt| {
        let (read_under, inventory) = attempt.inventory.as_ref()?;
        (*read_under == fence).then(|| Arc::clone(inventory))
    })
}

fn fresh(command: UseCommand) -> Option<FreshUse> {
    known(|attempt| attempt.fresh).filter(|fresh| fresh.command == command.command_id)
}

/// No owner of a carried USE has a receipt of this command: its own receipt read is not needed.
pub(super) fn is_fresh(command: UseCommand) -> bool {
    fresh(command).is_some()
}

/// The command is fresh and its item is no torch.
pub(super) fn rules_out_torch(command: UseCommand) -> bool {
    fresh(command).is_some_and(|fresh| !fresh.torch)
}

/// The command is fresh and the character carries `item`, so no Ground holds it.
pub(super) fn is_fresh_and_carried(command: UseCommand, item: [u8; 16]) -> bool {
    is_fresh(command)
        && command
            .item_fence
            .and_then(known_inventory)
            .is_some_and(|inventory| inventory.definition_of(item).is_some())
}

/// The command is fresh and the carried `item` is of a kind which this owner does not take. The
/// owner declines without a pass. An item that is not carried is never ruled out here.
pub(super) fn rules_out(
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

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The carried tree as this attempt first read it, or a read that the next owner is handed.
    pub(super) async fn use_inventory(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Arc<ItemUseInventory>, ItemUseError> {
        if let Some(inventory) = known_inventory(fence) {
            return Ok(inventory);
        }
        let inventory = Arc::new(
            self.root
                .read_item_use_inventory(self.character, self.holder, fence)
                .await?,
        );
        let _ = ATTEMPT.try_with(|attempt| {
            attempt.borrow_mut().inventory = Some((fence, Arc::clone(&inventory)));
        });
        Ok(inventory)
    }

    /// The one pass before the owners of a carried USE. An attempt that follows a write of
    /// unknown outcome, and a fence that no longer holds, leave the owners their own reads: a
    /// receipt has to answer such a command although the inventory cannot be read. The error is
    /// a holder that was not free.
    pub(super) async fn admit_carried_use(
        &self,
        command: UseCommand,
        source: Option<ItemKey>,
    ) -> Result<(), DurabilityError> {
        let Some(fence) = command.item_fence.filter(|fence| {
            matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                && fence.game_session_id == command.game_session_id
        }) else {
            return Ok(());
        };
        let Ok(command_id) = CommandId::new(command.command_id) else {
            return Ok(());
        };
        if !current_write().is_not_issued() || ATTEMPT.try_with(|_| ()).is_err() {
            return Ok(());
        }
        let question = UseQuestion {
            command: CommandRef::new(command.game_session_id, command_id),
            source: match source {
                Some(ItemKey::Instance(item)) => Some(item),
                _ => None,
            },
            timed_transaction: super::timed_item_use::standard_use_transaction(command),
        };
        let admission = match self
            .root
            .read_use_admission(self.character, self.holder, fence, question)
            .await
        {
            Ok(admission) => admission,
            Err(ItemUseError::Unavailable(error)) if error.is_holder_unavailable() => {
                return Err(error);
            }
            Err(_) => return Ok(()),
        };
        let _ = ATTEMPT.try_with(|attempt| {
            *attempt.borrow_mut() = Attempt {
                inventory: Some((fence, Arc::new(admission.inventory))),
                fresh: (!admission.answered_before).then_some(FreshUse {
                    command: command.command_id,
                    torch: admission.torch,
                }),
            };
        });
        Ok(())
    }
}
