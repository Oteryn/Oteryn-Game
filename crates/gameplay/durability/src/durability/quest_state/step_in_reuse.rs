//! Character-scoped reuse for committed environmental StepIn effects.
use super::*;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_progression::assert_item_only_fence;
use crate::durability::item_transfer::CurrentCharacterItemFence;

impl DurabilityRoot {
    pub async fn claim_step_in_reuse(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        key: &'static str,
        reuse_seconds: u32,
    ) -> std::result::Result<bool, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        #[cfg(any(test, feature = "test-support"))]
        let test_clock = self.quest_test_clock_handle();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if assert_item_only_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            #[cfg(any(test, feature = "test-support"))]
            let override_second = test_clock
                .map(|clock| clock.load(std::sync::atomic::Ordering::Acquire))
                .filter(|second| *second >= 0);
            #[cfg(not(any(test, feature = "test-support")))]
            let override_second: Option<i64> = None;
            let claimed = sqlx::query(
                "INSERT INTO game_character_step_in_reuse AS prior (character_id, reuse_key, deadline_second)
                 VALUES (encode($1,'hex')::uuid, $2, COALESCE($3, floor(extract(epoch FROM statement_timestamp()))::bigint) + $4)
                 ON CONFLICT (character_id, reuse_key) DO UPDATE
                 SET deadline_second = EXCLUDED.deadline_second
                 WHERE prior.deadline_second < EXCLUDED.deadline_second - $4",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(key)
            .bind(override_second)
            .bind(i64::from(reuse_seconds))
            .execute(&mut *tx).await?.rows_affected() == 1;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(claimed))
        })).await?
    }
}
