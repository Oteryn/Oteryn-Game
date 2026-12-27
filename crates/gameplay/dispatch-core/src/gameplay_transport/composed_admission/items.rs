//! Core part of `gameplay_transport::composed_admission::items`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::ConnectionIdentifiers;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn read_committed_item_move(
        &self,
        _actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Result<
        Option<crate::durability::item_transfer::CommittedItemTransfer>,
        crate::durability::item_transfer::ItemTransferError,
    > {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let command_id = crate::foundation::CommandId::new(command.command_id)
            .map_err(|_| crate::durability::item_transfer::ItemTransferError::InvalidInput)?;
        self.root
            .read_item_transfer_receipt(
                self.character,
                fence.character_id,
                crate::foundation::CommandRef::new(command.game_session_id, command_id),
            )
            .await
    }
}
