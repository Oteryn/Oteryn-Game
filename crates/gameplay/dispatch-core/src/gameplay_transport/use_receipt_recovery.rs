//! Receipts of the House and Guild routes.
pub mod house_command;
pub mod house_guild_command;

use super::connection::UseCommand;
use super::session_ingress::ItemMutationReceipt;
use super::session_ingress::UseReceipt;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl AdmissionOwners<'_, '_, '_> {
    pub fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        if let Ok(id) = CommandId::new(command.command_id) {
            let reference = CommandRef::new(command.game_session_id, id);
            if let Some(receipt) = receipt {
                if let Some(wire) = super::connection::probed_wire(reference) {
                    return self
                        .states
                        .command_ingress
                        .bind_use_receipt(reference, &wire, receipt)
                        .is_some();
                }
                self.states
                    .command_ingress
                    .set_use_receipt(reference, Some(receipt));
                return true;
            }
            self.states.command_ingress.set_use_receipt(reference, None);
            return true;
        }
        false
    }

    pub fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        self.bind_use_receipt_owner(command, receipt);
    }

    pub fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        self.states.command_ingress.set_use_receipt(
            command,
            Some(UseReceipt::ItemMutation(std::sync::Arc::new(receipt))),
        );
    }

    pub fn record_crystal_outcome(&self, command: UseCommand, disposition: UseDisposition) {
        self.mark_use_receipt(command, Some(UseReceipt::CrystalOutcome(disposition)));
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static MOVE_RECOVERY_TERMINAL_BUSY: std::cell::Cell<Option<super::HolderBusy>>;
}
