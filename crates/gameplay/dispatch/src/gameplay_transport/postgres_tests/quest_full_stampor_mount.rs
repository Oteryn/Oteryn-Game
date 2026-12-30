//! Stage Premium, travel to Meriana and tradeable drops. All progress comes from Chondur.
use super::fixture::Harness;
use super::qengine_rewards_fixtures::{talk, talk_outcome};
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
use std::time::Instant;

const NAME: &str = "stampor_mount_full_journey";
const NPC: &str = "oteryn:npc.chondur";
const MOUNT: &str = "oteryn:content.mount.stampor_mount";

fn approach() -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(NPC)?.ok_or("Chondur placement")?;
    let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
    at.floor = -at.floor;
    // install() places the speaker one tile south of the player.
    at.y = at.y.checked_sub(1).ok_or("north of Chondur")?;
    Ok(at)
}

#[test]
fn stampor_mount_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            quest_npc_scenario(approach()?, None, true, 16, |owner, admitted, h| {
                Box::pin(play(owner, admitted, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn rewards(h: &Harness, row: &RewardCallback) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT count(*) FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2 AND value=1),
          (SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$3),
          (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$4),
          (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$5)"
    )
    .bind(&row.quest)
    .bind("oteryn:quest-progress/stampor/received")
    .bind(&row.key)
    .bind(reward_callbacks::mount_grant_key(MOUNT))
    .bind("oteryn:achievement/thick_skinned")
    .fetch_one(&h.pool).await?)
}

async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&h.pool)
    .await?)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [NPC]).await?;
    let row = reward_callbacks::load()?
        .into_iter()
        .find(|r| r.npc == NPC && r.mount.as_deref() == Some(MOUNT))
        .ok_or("Stampor exchange")?;
    let position = approach()?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?
        .item_fence();
    let hoof = row
        .take
        .iter()
        .find(|i| i.item == "oteryn:item.tibia.i12314")
        .ok_or("hollow hoof")?;
    let short = |item: &str| u16::from(item == hoof.item);
    for (i, input) in row.take.iter().enumerate() {
        let offering = Offering {
            position,
            item: input.item.clone(),
            count: input.count - short(&input.item),
        };
        input_item(owner, fence, &offering, 8100 + u64::try_from(i)?, true).await?;
    }

    // Crystal 201189f8 data-global/npc/chondur.lua:140-142 and 151-182.
    assert_eq!(talk(owner, admitted, npc, 100, "hi").await?, Accepted);
    let offer = talk_outcome(owner, admitted, npc, 101, "stampor").await?;
    assert_eq!(offer.disposition, Accepted);
    let prompt = offer.conversation.ok_or("ritual offer")?.lines;
    assert!(prompt.iter().any(|line| line.contains("stampor companion")));
    let decline = talk_outcome(owner, admitted, npc, 102, "no").await?;
    assert_eq!(
        decline.conversation.ok_or("decline")?.lines,
        ["Maybe next time."]
    );
    assert_eq!(rewards(h, &row).await?, (0, 0, 0, 0));

    let retry = talk_outcome(owner, admitted, npc, 103, "mount").await?;
    assert_eq!(retry.conversation.ok_or("mount alias")?.lines, prompt);
    let refused = talk_outcome(owner, admitted, npc, 104, "yes").await?;
    assert_eq!(refused.disposition, Rejected);
    assert_eq!(
        refused.conversation.ok_or("missing hoof")?.lines,
        row.failure_reply
    );
    assert_eq!(rewards(h, &row).await?, (0, 0, 0, 0));
    for input in &row.take {
        assert_eq!(
            quantity(h, &input.item).await?,
            i64::from(input.count - short(&input.item))
        );
    }

    input_item(
        owner,
        fence,
        &Offering {
            position,
            item: hoof.item.clone(),
            count: 1,
        },
        8110,
        true,
    )
    .await?;
    assert_eq!(talk(owner, admitted, npc, 105, "stampor").await?, Accepted);
    let grant = talk_outcome(owner, admitted, npc, 106, "yes").await?;
    assert_eq!(grant.disposition, Accepted);
    assert_eq!(grant.conversation.ok_or("ritual")?.lines, row.reply);
    assert_eq!(rewards(h, &row).await?, (1, 1, 1, 1));
    let appearance = owner
        .appearance_observation(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            vec![],
        )
        .await
        .ok_or("appearance")?;
    assert!(appearance.catalogue.mounts.iter().any(|m| m == MOUNT));

    for (i, input) in row.take.iter().enumerate() {
        assert_eq!(quantity(h, &input.item).await?, 0);
        let offering = Offering {
            position,
            item: input.item.clone(),
            count: input.count,
        };
        input_item(owner, fence, &offering, 8120 + u64::try_from(i)?, true).await?;
    }
    let owned = talk_outcome(owner, admitted, npc, 107, "stampor").await?;
    assert_eq!(owned.disposition, Accepted);
    assert_eq!(
        owned.conversation.ok_or("owned Stampor")?.lines,
        ["You already have stampor mount."]
    );
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(admitted.game_session_id)?,
        0
    );
    assert_eq!(talk(owner, admitted, npc, 108, "yes").await?, Rejected);
    assert_eq!(rewards(h, &row).await?, (1, 1, 1, 1));
    for input in &row.take {
        assert_eq!(quantity(h, &input.item).await?, i64::from(input.count));
    }
    Ok(())
}

#[test]
fn stampor_owned_by_another_character() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "stampor-account",
        256 << 20,
        || {
            quest_npc_scenario(approach()?, None, true, 16, |owner, admitted, h| {
                Box::pin(account_owner(owner, admitted, h))
            })
        },
    )
}

async fn account_owner(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [NPC]).await?;
    let row = reward_callbacks::load()?
        .into_iter()
        .find(|r| r.npc == NPC && r.mount.as_deref() == Some(MOUNT))
        .ok_or("exchange")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?
        .item_fence();
    // Only the other character owns a prior receipt. The speaker has no quest progress.
    sqlx::query("WITH alt AS (
        INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
            profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
        SELECT uuidv7(),account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,
            starter_template_revision,'Stampor Rider',sex,creation_vocation
        FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
        RETURNING account_id,character_id
    ), receipt AS (
        INSERT INTO game_account_appearance_unlock_receipts(grant_occurrence_id,account_id,unlock_key,
            content_revision,granting_character_id,source_kind,source_event_id)
        SELECT uuidv7(),account_id,$2,$3,character_id,'quest','stampor-alt'::bytea FROM alt
        RETURNING account_id,unlock_key,grant_occurrence_id
    ) INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id)
        SELECT account_id,unlock_key,grant_occurrence_id FROM receipt")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(reward_callbacks::mount_grant_key(MOUNT))
        .bind(reward_callbacks::PROVENANCE).execute(&h.pool).await?;
    for (i, input) in row.take.iter().enumerate() {
        let offering = Offering {
            position: approach()?,
            item: input.item.clone(),
            count: input.count,
        };
        input_item(owner, fence, &offering, 8200 + u64::try_from(i)?, true).await?;
    }
    assert_eq!(talk(owner, admitted, npc, 100, "hi").await?, Accepted);
    let answer = talk_outcome(owner, admitted, npc, 101, "mount").await?;
    assert_eq!(answer.disposition, Accepted);
    assert_eq!(
        answer.conversation.ok_or("owned")?.lines,
        ["You already have stampor mount."]
    );
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(admitted.game_session_id)?,
        0
    );
    for _ in 0..2 {
        assert_eq!(talk(owner, admitted, npc, 102, "yes").await?, Rejected);
        assert_eq!(rewards(h, &row).await?, (0, 0, 1, 0));
    }
    for input in &row.take {
        assert_eq!(quantity(h, &input.item).await?, i64::from(input.count));
    }
    Ok(())
}
