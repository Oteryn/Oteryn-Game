//! Core part of `gameplay_transport::appearance_change::familiar`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::character_familiar::FamiliarLifecycleWriter;
use crate::durability::character_familiar::FamiliarStateOccurrence;
use crate::durability::character_familiar::FamiliarStateOutcome;
use crate::durability::character_familiar::FamiliarStateRequest;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn select_familiar_appearance(
        &self,
        fence: &CurrentCharacterGameplayFence,
        projection: &crate::durability::character_familiar::DurableFamiliarProjection,
        progression: crate::durability::character_progression::CharacterProgressionState,
        policy_digest: [u8; 32],
        look_type: u32,
    ) -> Option<u64> {
        let writer = FamiliarLifecycleWriter::from_fence(fence).ok()?;
        let before = projection.state();
        let mut after = before
            .for_next_write(projection.checkpoint_committed_at_ms(), &writer)
            .ok()?;
        after.selected_look = look_type;
        after.lifecycle.as_mut()?.writer = writer;
        let occurrence =
            FamiliarStateOccurrence::from_bytes(crate::operator_files::uuid_v7().ok()?).ok()?;
        let request = FamiliarStateRequest {
            occurrence,
            before: before.clone(),
            after,
            content_revision: progression.context.content,
            policy_revision: progression.policy_revision,
            policy_digest,
        };
        match self
            .root
            .commit_character_familiar_state(self.character, self.holder, *fence, request)
            .await
            .ok()?
        {
            FamiliarStateOutcome::Committed(receipt)
            | FamiliarStateOutcome::AlreadyCommitted(receipt) => {
                Some(receipt.committed_character_revision().get())
            }
        }
    }
}
