use oteryn_gameplay_dispatch_core::connection::UseCommand;
use oteryn_gameplay_durability::durability::{
    DurabilityRoot,
    character_authority::ReconciledCharacterAuthority,
    item_transfer::{CommittedItemTransfer, ItemTransferError},
};
use oteryn_gameplay_entities::{CommandId, CommandRef};

pub async fn read_committed_item_move(
    root: &DurabilityRoot,
    character: &ReconciledCharacterAuthority<'_, '_>,
    command: UseCommand,
) -> Result<Option<CommittedItemTransfer>, ItemTransferError> {
    let Some(fence) = command.item_fence else {
        return Ok(None);
    };
    let command_id =
        CommandId::new(command.command_id).map_err(|_| ItemTransferError::InvalidInput)?;
    root.read_item_transfer_receipt(
        character,
        fence.character_id,
        CommandRef::new(command.game_session_id, command_id),
    )
    .await
}
