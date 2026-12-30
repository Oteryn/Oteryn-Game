use super::*;
use oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount;

/// The caller holds the character fence. Exact consumption rechecks the same
/// carried total before committing the input proof and all output stacks.
pub(super) async fn resolve(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    callback: &RewardCallback,
    size: u16,
) -> QuestRewardResult<RewardCallback> {
    let mut plan = callback.clone();
    let [input] = plan.take.as_mut_slice() else {
        return Err(DurabilityError::InvalidStoredState);
    };
    let units: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity), 0)::bigint
             FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
             JOIN game_item_instances i ON i.item_instance_id=c.item
             WHERE i.lifecycle=1 AND i.definition_production_key=$3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(&input.item)
    .fetch_one(&mut **tx)
    .await?;

    if units == 0 {
        return Ok(Err(QuestRefusal::SourceOfferingMissing));
    }
    let Ok(units) = u16::try_from(units) else {
        return Ok(Err(QuestRefusal::StageMismatch));
    };
    input.count = units;
    let reward = plan
        .give
        .as_mut()
        .ok_or(DurabilityError::InvalidStoredState)?;
    let total = u32::from(units) * u32::from(reward.count);
    let maximum = u32::from(size);
    if total.div_ceil(maximum) > GAMEITEM01_CONTAINER_ENTRIES_MAX {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    let stack =
        |n: u32| u16::try_from(n.min(maximum)).map_err(|_| DurabilityError::InvalidStoredState);
    reward.count = stack(total)?;
    let mut remaining = total - u32::from(reward.count);
    while remaining > 0 {
        let count = stack(remaining)?;
        reward.additional.push(ItemAmount {
            item: reward.item.clone(),
            count,
            fluid_subtype: None,
        });
        remaining -= u32::from(count);
    }
    Ok(Ok(plan))
}
