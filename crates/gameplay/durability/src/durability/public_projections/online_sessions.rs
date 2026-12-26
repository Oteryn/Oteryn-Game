//! Retention source work is independent of Platform publication configuration.
use super::*;

/// The rows that `game_public_online_maintain` would erase.
const INTERVALS_EXPIRED: &str = "SELECT EXISTS(SELECT 1 FROM game_character_online_intervals \
    WHERE state<>3 AND expires_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint)";

impl DurabilityRoot {
    /// Erase one bounded interval batch and queue its tombstones under current
    /// reconciled Character authority, even when publication is disabled.
    pub async fn maintain_public_online_statistics(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> Result<u32> {
        let recovery = authority.record_for(self)?;
        if !self.finds_work(recovery.clone(), INTERVALS_EXPIRED).await? {
            return Ok(0);
        }
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let changed: i32 = sqlx::query_scalar("SELECT game_public_online_maintain(32)")
                        .fetch_one(&mut *tx)
                        .await?;
                    let changed = u32::try_from(changed)
                        .map_err(|_| super::super::DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(changed))
                })
            })
            .await?
    }
}
