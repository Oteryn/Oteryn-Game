//! Give back the cooldown of an entry that led nobody into the fight.
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::{assert_item_only_fence, assert_runtime_scope_fence};
use super::super::db::{
    begin_semantic_transaction, bound_periodic_lock_wait, commit_semantic_transaction,
    try_lock_admission_relations,
};
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::super::{DurabilityError, DurabilityRoot};
use super::SourceBossReservation;
use super::cooldown_storage::{self, BossRewardKey};

impl DurabilityRoot {
    /// Take back only the cooldowns that this very admission wrote; a later one stays. The
    /// receipt of the admission stays too, so the same entry cannot be paid again.
    pub async fn refund_source_boss_admission(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reservation: SourceBossReservation,
    ) -> Result<(), DurabilityError> {
        let SourceBossReservation {
            id: admission,
            lever,
            mut party,
        } = reservation;
        party.sort_by_key(|fence| *fence.character_id.as_bytes());
        let Some(first) = party.first() else {
            return Ok(());
        };
        let (scope, generation) = (first.runtime_scope, first.scope_ownership_generation);
        if party.iter().any(|fence| {
            fence.runtime_scope != scope || fence.scope_ownership_generation != generation
        }) {
            return Err(DurabilityError::CommitRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    bound_periodic_lock_wait(&mut tx).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    try_lock_admission_relations(&mut tx).await?;
                    if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                        return Err(DurabilityError::CommitRejected);
                    }
                    let mut keys = Vec::with_capacity(party.len());
                    for fence in &party {
                        if assert_item_only_fence(&mut tx, fence, &node)
                            .await?
                            .is_err()
                        {
                            return Err(DurabilityError::CommitRejected);
                        }
                        keys.push(
                            BossRewardKey::new(fence.character_id, lever.boss_key())
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                        );
                    }
                    cooldown_storage::lock_reward_roots(&mut tx, &keys)
                        .await
                        .map_err(super::court_warlock::cooldown_error)?;
                    for key in &keys {
                        sqlx::query(
                            "DELETE FROM game_character_boss_cooldowns
                              WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2
                                AND admission=encode($3,'hex')::uuid",
                        )
                        .bind(key.character.as_bytes().as_slice())
                        .bind(key.boss.as_str())
                        .bind(admission.as_slice())
                        .execute(&mut *tx)
                        .await?;
                    }
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}
