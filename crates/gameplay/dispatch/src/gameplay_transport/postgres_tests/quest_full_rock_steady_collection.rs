//! Fandom's purchased guardian treasures route. M36 documents which requests take items.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    fixture::Harness,
    qengine_outfit_stories_fixtures::{quantity, supply},
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

const NPC: &str = "oteryn:npc.rock_steady";

fn beach() -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(NPC)?.ok_or("Rock Steady placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

#[test]
fn collection_to_weapon() -> TestResult {
    scenario(false)
}

#[test]
fn collection_to_weapon_with_helmet() -> TestResult {
    scenario(true)
}

fn scenario(helmet: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = if helmet {
        "rock-steady-helmet"
    } else {
        "rock-steady-collection"
    };
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            let mut at = beach()?;
            at.y -= 1;
            // Start Premium on the adjacent tile with no quest progress.
            if helmet {
                quest_npc_scenario(at, None, true, 16, |owner, admitted, h| {
                    Box::pin(play(owner, admitted, h, true))
                })
            } else {
                quest_npc_scenario(at, None, true, 16, |owner, admitted, h| {
                    Box::pin(play(owner, admitted, h, false))
                })
            }
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn stage(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(track)
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn grants(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE unlock_key LIKE 'oteryn:outfit.deepling/%' ORDER BY unlock_key")
        .fetch_all(&h.pool).await?)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    helmet: bool,
) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    let rows = reward_callbacks::load()?;
    let step = |suffix: &str| {
        let key = format!("oteryn:quest-reward/m36-rock-steady-{suffix}");
        rows.iter()
            .find(|row| row.key == key && row.npc == NPC)
            .ok_or("Rock Steady stage")
    };
    let track = &step("start")?.storage[0].track;
    let mut nearby = beach()?;
    nearby.x += 1;
    let [npc, navigator] = install_positions(
        owner,
        admitted,
        [NPC, "oteryn:npc.navigator"],
        [beach()?, nearby],
    )
    .await?;
    let helmet_cost = &rows
        .iter()
        .find(|row| row.key.ends_with("/deepling-helmet"))
        .ok_or("helmet")?
        .take[0];
    let mut bags = Vec::new();
    let mut occurrence = 29000;
    if helmet {
        trade_helmet(owner, admitted, h, navigator, helmet_cost, 60).await?;
        super::qengine_voucher_stories_fixtures::mask(owner, admitted, "oteryn:outfit.deepling", 2)
            .await?;
    }
    let prior = grants(h).await?;
    assert_eq!(prior.len(), if helmet { 2 } else { 0 });
    assert_eq!(achievements(h).await?, 0);
    let greeting = talk(owner, admitted, npc, 101, "hi").await?;
    assert_eq!(
        greeting,
        ["Need {help}? Or are you only here for some {news}. Either way, make it short."]
    );
    talk(owner, admitted, npc, 102, "help").await?;
    assert_eq!(stage(h, track).await?, 1);
    talk(owner, admitted, npc, 103, "collect").await?;
    talk(owner, admitted, npc, 104, "yes").await?;
    assert_eq!(stage(h, track).await?, 2);
    talk(owner, admitted, npc, 105, "collect").await?;
    let refusal = talk_expecting(
        owner,
        admitted,
        npc,
        106,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage(h, track).await?, 2);

    assert_eq!(refusal, ["You dont have the required items!"]);
    for (id, suffix, item, next) in [
        (110, "first", 14022, 3),
        (120, "second", 14023, 4),
        (130, "weapon", 14021, 5),
    ] {
        let [cost] = step(suffix)?.take.as_slice() else {
            return Err("one guardian treasure".into());
        };
        assert_eq!(cost.item, format!("oteryn:item.tibia.i{item}"));
        assert_eq!(cost.count, 1);
        supply(owner, admitted, h, cost, &mut bags, &mut occurrence).await?;
        assert_eq!(quantity(h, &cost.item).await?, 1);
        assert_eq!(grants(h).await?, prior);
        if !helmet {
            assert!(grants(h).await?.is_empty());
        }
        // The failed first hand-in retains its confirmation topic.
        if next == 4 {
            talk(owner, admitted, npc, id, "collect").await?;
        }
        talk(
            owner,
            admitted,
            npc,
            id + 1,
            if next == 5 { "collect" } else { "yes" },
        )
        .await?;
        assert_eq!(stage(h, track).await?, next);
        assert_eq!(quantity(h, &cost.item).await?, 0);
    }
    let _replay =
        super::qengine_rewards_fixtures::talk_outcome(owner, admitted, npc, 131, "collect").await?;
    let mut expected = vec![
        "oteryn:outfit.deepling/quest-grant/0",
        "oteryn:outfit.deepling/quest-grant/1",
    ];
    if helmet {
        expected.push("oteryn:outfit.deepling/quest-grant/2");
    }
    assert_eq!(achievements(h).await?, i64::from(helmet));
    assert_eq!(grants(h).await?, expected);
    super::qengine_voucher_stories_fixtures::mask(
        owner,
        admitted,
        "oteryn:outfit.deepling",
        if helmet { 3 } else { 1 },
    )
    .await?;
    let pearl = &step("weapon")?.take[0];
    supply(owner, admitted, h, pearl, &mut bags, &mut occurrence).await?;
    talk_expecting(
        owner,
        admitted,
        npc,
        140,
        "collect",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage(h, track).await?, 5);
    assert_eq!(quantity(h, &pearl.item).await?, 1);
    assert_eq!(grants(h).await?, expected);
    assert_eq!(achievements(h).await?, i64::from(helmet));
    if !helmet {
        // The other NPC may complete the same account outfit in reverse order.
        trade_helmet(owner, admitted, h, navigator, helmet_cost, 150).await?;
        expected.push("oteryn:outfit.deepling/quest-grant/2");
        assert_eq!(grants(h).await?, expected);
        assert_eq!(achievements(h).await?, 1);
        super::qengine_voucher_stories_fixtures::mask(owner, admitted, "oteryn:outfit.deepling", 3)
            .await?;
    }
    Ok(())
}

async fn achievements(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/spolium_profundis'").fetch_one(&h.pool).await?)
}

async fn trade_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    navigator: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    cost: &reward_callbacks::ItemAmount,
    first: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let input = oteryn_gameplay_quests::quest::world_callbacks::Offering {
        position: beach()?,
        item: cost.item.clone(),
        count: cost.count,
    };
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &input,
        28000,
        true,
    )
    .await?;
    for (index, word) in [
        "hi", "flou", "explain", "yes", "no", "yes", "yes", "yes", "helmet", "yes", "bye",
    ]
    .into_iter()
    .enumerate()
    {
        talk(
            owner,
            admitted,
            navigator,
            first + u64::try_from(index)?,
            word,
        )
        .await?;
    }
    assert_eq!(quantity(h, &cost.item).await?, 0);
    Ok(())
}
