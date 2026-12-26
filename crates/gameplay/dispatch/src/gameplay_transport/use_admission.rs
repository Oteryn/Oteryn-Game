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
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory, UseQuestion};
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};
use std::sync::Arc;

use oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::{
    ATTEMPT, Attempt, FreshUse, known_inventory,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::{
    is_fresh, is_fresh_and_carried, rules_out, rules_out_torch,
};

/// A write of the owner that calls this can change what the character carries.
pub(super) fn forget_use_inventory() {
    let _ = ATTEMPT.try_with(|attempt| attempt.borrow_mut().inventory = None);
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
