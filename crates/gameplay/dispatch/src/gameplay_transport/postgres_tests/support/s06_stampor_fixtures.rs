//! Chondur's exchange through NPC talk, carried custody and appearance projection.
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const NPC: &str = "oteryn:npc.chondur";
const MOUNT: &str = "oteryn:content.mount.stampor_mount";
const REWARD: &str = "oteryn:quest-reward/chondur-stampor";
const START: Position = Position { x: 33294, y: 31677, floor: -15 };

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
) -> TestResult {
    use super::qengine_rewards_fixtures::talk;
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [NPC]).await?;
    let callback = reward_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key == REWARD)
        .ok_or("Stampor reward")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let item_fence = fence.item_fence();
    for (index, input) in callback.take.iter().enumerate() {
        let count = if index + 1 == callback.take.len() { input.count - 1 } else { input.count };
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            item_fence,
            &Offering { position: START, item: input.item.clone(), count },
            8100 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    assert_eq!(talk(owner, admitted, npc, 100, "hi").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 101, "stampor").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 102, "yes").await?, NpcIntentDisposition::Rejected);
    assert_eq!(counts(harness).await?, (0, 0));
    for input in &callback.take[..callback.take.len() - 1] {
        assert_eq!(quantity(harness, &input.item).await?, i64::from(input.count));
    }

    let last = callback.take.last().ok_or("last payment")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        item_fence,
        &Offering { position: START, item: last.item.clone(), count: 1 },
        8110,
        true,
    )
    .await?;
    assert_eq!(talk(owner, admitted, npc, 103, "mount").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 104, "yes").await?, NpcIntentDisposition::Ok);
    assert_eq!(counts(harness).await?, (1, 1));
    for input in &callback.take {
        assert_eq!(quantity(harness, &input.item).await?, 0);
    }
    let observation = owner
        .appearance_observation(admitted.runtime_actor.ok_or("actor")?, admitted.game_session_id, vec![])
        .await
        .ok_or("appearance after Stampor hand-in")?;
    assert!(observation.catalogue.mounts.iter().any(|mount| mount == MOUNT));

    for (index, input) in callback.take.iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            item_fence,
            &Offering { position: START, item: input.item.clone(), count: input.count },
            8120 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    assert_eq!(talk(owner, admitted, npc, 105, "stampor").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 106, "yes").await?, NpcIntentDisposition::Rejected);
    assert_eq!(counts(harness).await?, (1, 1));
    for input in &callback.take {
        assert_eq!(quantity(harness, &input.item).await?, i64::from(input.count));
    }
    Ok(())
}

async fn counts(harness: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$1),
          (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$2)",
    )
    .bind(REWARD)
    .bind(reward_callbacks::mount_grant_key(MOUNT))
    .fetch_one(&harness.pool)
    .await?)
}

async fn quantity(harness: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&harness.pool)
    .await?)
}
