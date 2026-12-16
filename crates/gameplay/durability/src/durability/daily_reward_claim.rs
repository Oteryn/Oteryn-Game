//! Fenced DAILY state/receipt primitive, borrowed by the complete delivery owner.
//! The production entrypoint is `daily_reward_delivery`: this helper never
//! commits independently of the reward lines and available sinks.

use super::DurabilityError;
#[cfg(test)]
use super::DurabilityRoot;
#[cfg(test)]
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::daily_reward::{DailyRewardReceipt, load_receipt, load_state};
#[cfg(test)]
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use super::item_transfer::character_item_fence_is_current;
#[cfg(test)]
use super::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::CommandRef;
#[cfg(test)]
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_content::content::daily_reward::DailyRewardContent;
use oteryn_gameplay_foundation::scheduled_events::rates_at;
use oteryn_gameplay_progression::daily_reward::{
    DailyRewardSet, advance_daily_reward, daily_reward_reset_day,
};
use sqlx::Row;

/// Frozen by the source owner before the first attempt. No client-
/// supplied epoch, binding or transaction identity is current authority evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardClaimRequest {
    pub command: CommandRef,
    pub reset_epoch: u64,
    pub transaction_id: [u8; 16],
    pub request_binding: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DailyRewardClaimOutcome {
    Committed(DailyRewardReceipt),
    AlreadyClaimed(DailyRewardReceipt),
}

#[derive(Debug)]
pub enum DailyRewardClaimError {
    InvalidRequest,
    AuthorityRejected,
    ResetWindowUnavailable,
    InstantAccessUnavailable,
    BindingMismatch,
    Durability(DurabilityError),
}

impl From<DurabilityError> for DailyRewardClaimError {
    fn from(error: DurabilityError) -> Self {
        Self::Durability(error)
    }
}

#[cfg(test)]
impl DurabilityRoot {
    /// Atomically record a Free claim and its lane/streak projection. Run 1c
    /// deliberately supplies zero jokers until their native ledger is composed.
    /// Every refusal rolls back; reconnect retries recover the stored receipt.
    #[cfg(test)]
    async fn commit_daily_reward_core(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: DailyRewardClaimRequest,
    ) -> Result<DailyRewardClaimOutcome, DailyRewardClaimError> {
        use DailyRewardClaimError as Error;
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Err(Error::AuthorityRejected);
        };
        if request.reset_epoch == 0
            || request.transaction_id[6] >> 4 != 7
            || request.transaction_id[8] >> 6 != 2
        {
            return Err(Error::InvalidRequest);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| Error::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    // Current authority is required even for duplicate claims. The helper
                    // locks the native Character root and proves Account/World ownership.
                    if !character_item_fence_is_current(
                        &mut tx,
                        &node,
                        &fence,
                        request.command,
                        fence.character_id,
                        *world_id.as_bytes(),
                        *channel_id.as_bytes(),
                    )
                    .await?
                    {
                        return Ok(Err(Error::AuthorityRejected));
                    }
                    let result = write_claim(&mut tx, fence, request, 0, false)
                        .await
                        .map(|(outcome, _)| outcome);
                    if result.is_ok() {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(result)
                })
            })
            .await?
    }
}

pub(super) async fn write_claim(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterItemFence,
    request: DailyRewardClaimRequest,
    jokers: u8,
    premium: bool,
) -> Result<(DailyRewardClaimOutcome, Option<DailyRewardSet>), DailyRewardClaimError> {
    use DailyRewardClaimError as Error;
    let world_id = fence.runtime_scope.world_id();
    if let Some(receipt) = load_receipt(
        tx,
        fence.character_id.as_bytes(),
        world_id.as_bytes(),
        request.reset_epoch,
    )
    .await?
    {
        if receipt.request_binding != request.request_binding {
            return Err(Error::BindingMismatch);
        }
        // No new receipt, projection update, or commit is needed for a refusal.
        return Ok((DailyRewardClaimOutcome::AlreadyClaimed(receipt), None));
    }
    // Latest committed epoch, never wall-clock-derived. The World owner
    // will publish this history after its durable reset protocol commits.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:world-reset:' || (encode($1,'hex')::uuid)::text,0))")
                .bind(world_id.as_bytes().as_slice()).execute(&mut **tx).await?;
    let reset = sqlx::query("SELECT reset_epoch::text, reset_day, to_char(DATE '1970-01-01' + reset_day::integer, 'YYYYMMDD')::integer AS reset_date, reset_at_unix_ms, legacy_six_am, (local_time::date - DATE '1970-01-01')::bigint AS civil_day, floor(extract(epoch FROM local_time::time))::bigint AS local_seconds FROM (SELECT reset_epoch,reset_day,reset_at_unix_ms,legacy_six_am,to_timestamp(reset_at_unix_ms/1000.0) AT TIME ZONE 'Europe/Berlin' AS local_time FROM public.game_world_reset_history WHERE world_id=encode($1,'hex')::uuid ORDER BY reset_epoch DESC LIMIT 1) h")
                .bind(world_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(reset) = reset else {
        return Err(Error::ResetWindowUnavailable);
    };
    let epoch: u64 = reset
        .try_get::<String, _>("reset_epoch")?
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if epoch != request.reset_epoch {
        return Err(Error::ResetWindowUnavailable);
    }
    let day: i64 = reset.try_get("reset_day")?;
    let seconds = u32::try_from(reset.try_get::<i64, _>("local_seconds")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    // The database constraint retains the original 06:00 labels on legacy rows.
    if !reset.try_get::<bool, _>("legacy_six_am")?
        && daily_reward_reset_day(reset.try_get("civil_day")?, seconds)
            .map_err(|_| DurabilityError::InvalidStoredState)?
            != day
    {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    let before = load_state(tx, fence.character_id.as_bytes(), world_id.as_bytes()).await?;
    let advance = advance_daily_reward(before, epoch, jokers)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let receipt = DailyRewardReceipt {
        transaction_id: request.transaction_id,
        request_binding: request.request_binding,
        reset_epoch: epoch,
        reset_day: day,
        lane_day: advance.claimed_lane_day,
        streak_before: before.streak,
        streak_after: advance.next.streak,
        jokers_spent: advance.jokers_spent,
    };
    sqlx::query("INSERT INTO public.game_character_daily_rewards(character_id,world_id,lane_day,streak,last_claim_epoch,last_claim_day) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5::text::numeric(20,0),$6) ON CONFLICT(character_id,world_id) DO UPDATE SET lane_day=EXCLUDED.lane_day,streak=EXCLUDED.streak,last_claim_epoch=EXCLUDED.last_claim_epoch,last_claim_day=EXCLUDED.last_claim_day")
                .bind(fence.character_id.as_bytes().as_slice()).bind(world_id.as_bytes().as_slice())
                .bind(i16::from(advance.next.lane_day)).bind(i32::try_from(advance.next.streak).map_err(|_| DurabilityError::InvalidStoredState)?)
                .bind(epoch.to_string()).bind(day).execute(&mut **tx).await?;
    let reset_date: i32 = reset.try_get("reset_date")?;
    let reward = DailyRewardContent::catalogue()
        .and_then(|content| content.reward_on_reset(receipt.lane_day, premium, reset_date))
        .ok_or(DurabilityError::InvalidStoredState)?
        .with_promotion(
            rates_at(
                reset
                    .try_get::<i64, _>("reset_at_unix_ms")?
                    .div_euclid(1000),
            )
            .double_daily_rewards,
        );
    let specification = serde_json::to_string(&[
        reward.cosmetic_tokens,
        reward.prey_wildcards,
        reward.temple_teleport_scrolls,
        reward.xp_boost_percent,
        reward.xp_boost_minutes,
        reward.bounty_reroll_tokens,
    ])
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query("INSERT INTO public.game_character_daily_reward_claims(character_id,world_id,reset_epoch,reset_day,transaction_id,request_binding,lane_day,streak_before,streak_after,jokers_spent,premium,reward_version,reward_spec) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),$4,encode($5,'hex')::uuid,$6,$7,$8,$9,$10,$11,2,$12::jsonb)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(world_id.as_bytes().as_slice())
                .bind(epoch.to_string()).bind(day).bind(receipt.transaction_id.as_slice()).bind(receipt.request_binding.as_slice())
                .bind(i16::from(receipt.lane_day)).bind(i32::try_from(receipt.streak_before).map_err(|_| DurabilityError::InvalidStoredState)?).bind(i32::try_from(receipt.streak_after).map_err(|_| DurabilityError::InvalidStoredState)?)
                .bind(i16::from(receipt.jokers_spent)).bind(premium).bind(specification).execute(&mut **tx).await?;
    Ok((DailyRewardClaimOutcome::Committed(receipt), Some(reward)))
}

#[cfg(test)]
#[path = "daily_reward_tests.rs"]
mod tests;

impl From<sqlx::Error> for DailyRewardClaimError {
    fn from(error: sqlx::Error) -> Self {
        Self::Durability(error.into())
    }
}
