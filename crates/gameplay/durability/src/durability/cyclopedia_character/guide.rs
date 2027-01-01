//! One monotonic bitset per character. No rewards or gameplay state change.
use super::{
    CharacterAuthorityError, CurrentCharacterItemFence, DurabilityRoot, NodeIncarnationProof,
    ReconciledCharacterAuthority,
};
use crate::durability::{
    DurabilityError,
    character_authority::assert_recovery_fence,
    character_progression::{lock_and_assert_session_fence, observe_session_fence},
    db::{begin_semantic_transaction, commit_semantic_transaction},
};
use oteryn_protocol_oteryn::cyclopedia_character::guide::Progress;

impl DurabilityRoot {
    pub async fn character_guide_progress(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        unlocked: u16,
        mark: u16,
    ) -> Result<Progress, CharacterAuthorityError> {
        if mark & !unlocked != 0 {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let session = if mark == 0 {
                observe_session_fence(&mut tx, &fence, &node).await?
            } else {
                lock_and_assert_session_fence(&mut tx, &fence, &node).await?
            };
            if session.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            let character = fence.character_id.as_bytes().as_slice();
            let mask: i32 = if mark == 0 {
                sqlx::query_scalar("SELECT read_mask FROM game_character_guide_progress WHERE character_id=encode($1,'hex')::uuid")
                    .bind(character).fetch_optional(&mut *tx).await?.unwrap_or(0)
            } else {
                sqlx::query_scalar("INSERT INTO game_character_guide_progress(character_id,read_mask)
                    VALUES (encode($1,'hex')::uuid,$2)
                    ON CONFLICT (character_id) DO UPDATE SET read_mask=game_character_guide_progress.read_mask | EXCLUDED.read_mask
                    RETURNING read_mask")
                    .bind(character).bind(i32::from(mark)).fetch_one(&mut *tx).await?
            };
            let read=u16::try_from(mask).map_err(|_| DurabilityError::InvalidStoredState)? & unlocked;
            commit_semantic_transaction(tx,deadline).await?;
            Ok(Ok(Progress{unlocked,read}))
        })).await?
    }
}
