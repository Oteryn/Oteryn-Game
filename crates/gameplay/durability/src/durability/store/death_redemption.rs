//! The Store's Death Redemption: it gives back the experience of the last death that all
//! regular blessings would have saved. Skills and magic lose nothing at a death (D58), so
//! there is nothing of them to give back.
use super::super::{
    DurabilityError,
    character_experience_transaction::commit_in_transaction,
    character_progression::{
        CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceAwardRequest,
        ExperienceCommitOutcome, ExperienceRewardOccurrence,
    },
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::domain::progression::FiniteProgressionPolicy;
use oteryn_simulation_determinism::ExactI64;
use sqlx::{Postgres, Transaction, types::Uuid};
use std::{future::Future, pin::Pin};

/// TibiaWiki, Death Redemption: only within 24 hours after the death.
const WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// The progression policy of the buyer's session, without its table length.
pub trait ExperienceRedemption: std::fmt::Debug + Send + Sync {
    /// Award the experience in the transaction of the service decision. `false` when
    /// another session or another policy has to apply it.
    fn redeem<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        node: &'a NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        operation: [u8; 16],
        experience: i64,
    ) -> RedemptionAward<'a>;
}

pub type RedemptionAward<'a> =
    Pin<Box<dyn Future<Output = Result<bool, DurabilityError>> + Send + 'a>>;

impl<const N: usize> ExperienceRedemption for FiniteProgressionPolicy<String, N> {
    fn redeem<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        node: &'a NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        operation: [u8; 16],
        experience: i64,
    ) -> RedemptionAward<'a> {
        Box::pin(async move {
            let request = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(operation)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                amount: ExactI64::new(experience),
                context: self.context.clone(),
                policy_revision: self.policy_revision.clone(),
                reward_revision: self.reward_revision.clone(),
                policy: self.clone(),
            };
            match commit_in_transaction(tx, node, fence, &request, false, None).await? {
                Ok(ExperienceCommitOutcome::Committed(_)) => Ok(true),
                Err(
                    CharacterProgressionError::AuthorityRejected
                    | CharacterProgressionError::CharacterRevisionMismatch
                    | CharacterProgressionError::MissingProgressionState
                    | CharacterProgressionError::ProgressionContextMismatch
                    | CharacterProgressionError::RespawnPending,
                ) => Ok(false),
                Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                _ => Err(DurabilityError::InvalidStoredState),
            }
        })
    }
}

pub(super) struct RedeemableDeath {
    pub(super) occurrence: Uuid,
    pub(super) experience: i64,
}

/// The last death of the Character that is not redeemed yet. An earlier one becomes
/// available after it. The caller holds the account guard, so no other purchase of the
/// Character redeems it meanwhile.
pub(super) async fn last(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
) -> Result<Option<RedeemableDeath>, sqlx::Error> {
    let row: Option<(Uuid, i64)> = sqlx::query_as(
        "SELECT d.death_occurrence_id,d.redeemable_experience
         FROM game_character_death_redemptions d
         WHERE d.character_id=$1
           AND d.died_at_ms>floor(extract(epoch FROM statement_timestamp())*1000)::bigint-$2
           AND NOT EXISTS (SELECT 1 FROM game_store_death_redemption_uses u
                           WHERE u.death_occurrence_id=d.death_occurrence_id)
         ORDER BY d.died_at_ms DESC,d.death_occurrence_id DESC LIMIT 1",
    )
    .bind(Uuid::from_bytes(*character))
    .bind(WINDOW_MS)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|(occurrence, experience)| RedeemableDeath {
        occurrence,
        experience,
    }))
}

/// Close the death for every later purchase.
pub(super) async fn redeemed(
    tx: &mut Transaction<'_, Postgres>,
    death: Uuid,
    purchase: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO game_store_death_redemption_uses(death_occurrence_id,purchase_id)
         VALUES($1,$2)",
    )
    .bind(death)
    .bind(purchase)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
