//! Carried input proofs and the reward receipt must bind the same selected bundle.
use super::{DurabilityError, RewardCallback};
use oteryn_gameplay_quests::quest::reward_callbacks::{ItemReward, durable_plan};
use sqlx::PgConnection;

pub(super) async fn resolve<'a>(
    tx: &mut PgConnection,
    callback: &'a RewardCallback,
) -> Result<(serde_json::Value, Option<&'a ItemReward>), DurabilityError> {
    let mut plan = durable_plan(callback).map_err(|_| DurabilityError::InvalidStoredState)?;
    if callback.weighted_rewards.is_empty() {
        return Ok((plan, None));
    }
    let draws =
        i32::try_from(callback.reward_draws()).map_err(|_| DurabilityError::InvalidStoredState)?;
    let draw: i16 = sqlx::query_scalar("SELECT floor(random() * $1::int4)::smallint")
        .bind(draws)
        .fetch_one(tx)
        .await?;
    let percentile = u8::try_from(draw).map_err(|_| DurabilityError::InvalidStoredState)?;
    let selected = callback
        .reward_for_percentile(percentile)
        .ok_or(DurabilityError::InvalidStoredState)?;
    plan["give"] =
        serde_json::to_value(selected).map_err(|_| DurabilityError::InvalidStoredState)?;
    plan["reward_percentile"] = percentile.into();
    Ok((plan, Some(selected)))
}
