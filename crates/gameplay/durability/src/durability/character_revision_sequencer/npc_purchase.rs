use super::*;
use crate::durability::npc_purchase::{NpcPurchaseGate, NpcPurchaseRequest, PurchaseOutcome};

impl RevisionSlot {
    pub async fn commit_npc_purchase<G: NpcPurchaseGate>(
        &mut self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        mut fence: CurrentCharacterGameplayFence,
        request: NpcPurchaseRequest,
        gate: &G,
    ) -> Result<PurchaseOutcome, CharacterProgressionError> {
        if self.character_id != fence.character_id {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        fence.expected_character_revision = self
            .write_cursor(root, authority)
            .await
            .map_err(CharacterProgressionError::from_authority)?;
        let expected = fence.expected_character_revision;
        let result = root
            .commit_npc_purchase(authority, node, fence, request, gate)
            .await;
        match &result {
            Ok(PurchaseOutcome::Committed(receipt)) => {
                // A replayed historical receipt never moves the cursor back.
                *self.cursor = Some(expected.max(receipt.committed_revision))
            }
            // A refused checkout sent nothing, so the repeated attempt needs no second read.
            Err(CharacterProgressionError::Unavailable(DurabilityError::HolderBusy(_))) => {
                *self.cursor = Some(expected);
            }
            Err(_) => *self.cursor = None,
            Ok(PurchaseOutcome::Refused(_)) => *self.cursor = Some(expected),
        }
        result
    }
}
