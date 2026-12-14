use super::{CutoverError, lookup_cutover};
use crate::durability::{
    DurabilityRoot,
    character_authority::{CharacterAuthorityError, ReconciledCharacterAuthority},
};
use oteryn_gameplay_native_admission_source::{
    TransientCapacity,
    restore_notice::{self, Ack, NotDelivered, RestoreNoticeDescriptor},
};
use sqlx::PgPool;
use tokio::time::Instant;

#[derive(Debug)]
pub enum CutoverNoticeError {
    ReceiptRead(CutoverError),
    ReceiptMissing,
    GameIntegrity(CharacterAuthorityError),
    Transport(NotDelivered),
}

/// Attempt the authenticated Platform handoff only after the restored database
/// has admitted and passed integrity checks for this exact recovery fence.
/// The receipt is outside Game backup coverage and supplies the original bytes
/// on every attempt, including after an uncertain transport reply.
pub async fn publish_reconciled_cutover_notice(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    control: &PgPool,
    operation_id: &[u8; 16],
    intent_digest: &[u8; 32],
    descriptor: &RestoreNoticeDescriptor,
    deadline: Instant,
) -> Result<Ack, CutoverNoticeError> {
    let receipt = lookup_cutover(control, operation_id, intent_digest, deadline)
        .await
        .map_err(CutoverNoticeError::ReceiptRead)?
        .ok_or(CutoverNoticeError::ReceiptMissing)?;
    root.verify_cutover_authority(authority, &receipt)
        .await
        .map_err(CutoverNoticeError::GameIntegrity)?;
    let capacity = TransientCapacity::new();
    restore_notice::deliver(
        descriptor,
        &capacity,
        &receipt.restore_notice,
        &receipt.restore_event_id,
    )
    .await
    .map_err(CutoverNoticeError::Transport)
}
