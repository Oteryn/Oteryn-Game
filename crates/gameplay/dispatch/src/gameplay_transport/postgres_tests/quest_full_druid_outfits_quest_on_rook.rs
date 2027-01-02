//! Crystal 201189f8 tom.lua:230-255 and Fandom's Druid Outfits Quest on Rook/Spoiler.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    fixture::Harness,
    qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities},
    qengine_rewards_fixtures::counts,
    quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario},
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, ItemAmount},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected;
use std::time::Instant;

const NAME: &str = "druid_outfits_quest_on_rook_full_journey";

fn shop() -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published("oteryn:npc.tom")?.ok_or("Tom")?;
    let mut cell: Position = serde_json::from_value(placement["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

async fn stage(h: &Harness, quest: &str, track: &str) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(quest)
    .bind(track)
    .fetch_optional(&h.pool)
    .await?)
}

#[test]
fn druid_outfits_quest_on_rook_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            quest_npc_scenario(shop()?, None, true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn carry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: &ItemAmount,
    occurrence: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("quest fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: shop()?,
            item: item.item.clone(),
            count: item.count,
        },
        occurrence,
        true,
    )
    .await
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let body = reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/l6-druid-rook-body")
        .ok_or("Rook paws exchange")?;
    assert_eq!(body.quest, "oteryn:quest.druid_outfits_quest_on_rook");
    let [state] = body.storage.as_slice() else {
        return Err("one body track".into());
    };
    let progress = || stage(h, &body.quest, &state.track);
    let [bear, wolf] = body.take.as_slice() else {
        return Err("two paw stacks".into());
    };
    assert_eq!(
        (bear.item.as_str(), bear.count),
        ("oteryn:item.tibia.i5896", 50)
    );
    assert_eq!(
        (wolf.item.as_str(), wolf.count),
        ("oteryn:item.tibia.i5897", 50)
    );
    let [tom] = install_positions(owner, a, [&body.npc], [shop()?]).await?;
    select_outfit_capabilities(owner, a)?;
    assert!(
        owner
            .session_premium_gate(a.game_session_id)
            .await
            .premium_current()
    );
    assert_eq!(progress().await?, None);
    talk(owner, a, tom, 601, "hi").await?;
    assert_eq!(
        talk(owner, a, tom, 602, "addon").await?,
        [
            "Would you like to wear bear paws like I do? No problem, just bring me 50 bear paws and 50 wolf paws and I'll fit them on."
        ]
    );
    assert_eq!(progress().await?, Some(1));

    // Prepare purchased paws, withholding the wolves' stack for the first attempt.
    carry(owner, a, bear, 80).await?;
    let before = counts(h).await?;
    let question = ["Have you brought 50 bear paws and 50 wolf paws?"];
    assert_eq!(talk(owner, a, tom, 603, "paws").await?, question);
    assert_eq!(progress().await?, Some(1));
    assert_eq!(
        talk_expecting(owner, a, tom, 604, "yes", Rejected).await?,
        ["You don't have all items."]
    );
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(a.game_session_id)?,
        0
    );
    assert_eq!(progress().await?, Some(1));
    assert_eq!(counts(h).await?, before);
    assert_eq!(quantity(h, &bear.item).await?, i64::from(bear.count));

    carry(owner, a, wolf, 81).await?;
    assert_eq!(talk(owner, a, tom, 605, "bear paws").await?, question);
    assert_eq!(
        talk(owner, a, tom, 606, "yes").await?,
        ["Excellent! Like promised, here are your bear paws."]
    );
    assert_eq!(progress().await?, Some(2));
    assert_eq!(quantity(h, &bear.item).await?, 0);
    assert_eq!(quantity(h, &wolf.item).await?, 0);
    let after = counts(h).await?;
    assert_eq!(after, (before.0 + 1, before.1 + 2, before.2, before.3 + 2));
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        keys,
        [
            "oteryn:outfit.druid/quest-grant/0",
            "oteryn:outfit.druid/quest-grant/1"
        ]
    );
    talk(owner, a, tom, 607, "bye").await?;

    // New commands with a full second payment distinguish closure from deduplication.
    carry(owner, a, bear, 82).await?;
    carry(owner, a, wolf, 83).await?;
    talk(owner, a, tom, 608, "hi").await?;
    // The keyword is ordinary chat at stage 2. It must not reopen the payment topic.
    let reply = talk(owner, a, tom, 609, "paws").await?;
    assert!(!reply.iter().any(|line| line == question[0]));
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(a.game_session_id)?,
        0
    );
    talk_expecting(owner, a, tom, 610, "yes", Rejected).await?;
    assert_eq!(progress().await?, Some(2));
    assert_eq!(counts(h).await?, after);
    for item in &body.take {
        assert_eq!(quantity(h, &item.item).await?, i64::from(item.count));
    }
    Ok(())
}
