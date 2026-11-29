use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn read_committed_item_move(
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
        use crate::durability::{DurabilityError, item_transfer::ItemTransferError};

        let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
        loop {
            let result = self
                .root
                .read_item_transfer_receipt(
                    self.character,
                    fence.character_id,
                    crate::foundation::CommandRef::new(command.game_session_id, command_id),
                )
                .await;
            let Err(ItemTransferError::Unavailable(error)) = &result else {
                return result;
            };
            let retry = matches!(error, DurabilityError::RootUnavailable)
                && budget
                    .retries_unavailable(connection::AdmissionRefusal::Unavailable)
                    .await;
            let state = if retry { "retry" } else { "unavailable" };
            crate::gameplay_transport::operator_event(&format!(
                "event=item_move_receipt state={state} command_id={} error={error:?} source={}:{}",
                command.command_id,
                file!(),
                line!(),
            ));
            if !retry {
                return result;
            }
        }
    }
}
