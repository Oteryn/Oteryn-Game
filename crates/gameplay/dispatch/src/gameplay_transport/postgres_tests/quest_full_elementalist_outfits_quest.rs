//! Farmine purchase route. Their Master's Voice and the Raging Mage are independent
//! sources of tradable inputs. Neither requires progress on this outfit.
use super::fixture::Harness;
use super::qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities};
use super::qengine_rewards_fixtures::wire_reward;
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{RewardCallback, offered_for},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

fn sentry() -> TestResult<Position> {
    let record =
        super::npc_placement_fixtures::published_on("oteryn:npc.broken_servant_sentry", Some(10))?
            .ok_or("Farmine sentry")?;
    let cell = &record["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
    })
}

#[test]
fn elementalist_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    const NAME: &str = "elementalist_outfits_full_journey";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let at = sentry()?;
            quest_npc_scenario(
                Position { y: at.y + 1, ..at },
                Some(8),
                true,
                16,
                |owner, admitted, h| Box::pin(play(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    select_outfit_capabilities(owner, admitted)?;
    let rows = offered_for(owner.quest_catalogue.as_ref().ok_or("quest catalogue")?)?;
    let find = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l2-elementalist-{suffix}");
        rows.iter()
            .find(|row| row.key == key)
            .ok_or("missing Elementalist callback")
    };
    let steps = [
        find("start")?,
        find("base")?,
        find("cap")?,
        find("staff-full-outfit")?,
    ];
    let first = steps[0];
    assert!(
        steps
            .iter()
            .all(|row| row.quest == first.quest && row.npc == first.npc)
    );
    let at = sentry()?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [&first.npc], [at])
            .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    // Buy all three hand-ins and an extra set of spikes to test a fully funded replay.
    for (i, row) in [steps[1], steps[2], steps[3], steps[3]]
        .into_iter()
        .enumerate()
    {
        let [item] = row.take.as_slice() else {
            return Err("one hand-in per reward".into());
        };
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: at,
                item: item.item.clone(),
                count: item.count,
            },
            500 + u64::try_from(i)?,
            true,
        )
        .await?;
    }
    verify(h, steps, 0).await?;
    // The cap is in the bag but there is no base outfit yet.
    assert_eq!(
        wire_reward(owner, admitted, npc, steps[2], false).await?.0,
        NpcIntentDisposition::Rejected
    );
    verify(h, steps, 0).await?;
    for (i, row) in steps.iter().enumerate() {
        let (result, catalogues, _) = wire_reward(owner, admitted, npc, row, i != 0).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{}", row.key);
        if let Some(mask) = [None, Some(0), Some(1), Some(3)][i] {
            assert!(
                catalogues
                    .iter()
                    .any(|c| c.outfits.iter().any(
                        |o| o.key == "oteryn:outfit.elementalist" && o.permitted_addons == mask
                    )),
                "mask after {}",
                row.key
            );
        }
        verify(h, steps, i + 1).await?;
    }
    assert_eq!(
        wire_reward(owner, admitted, npc, steps[3], false).await?.0,
        NpcIntentDisposition::Rejected
    );
    verify(h, steps, steps.len()).await
}

async fn verify(h: &Harness, steps: [&RewardCallback; 4], done: usize) -> TestResult {
    let tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key, value FROM game_character_quest_tracks
         WHERE quest_key=$1 ORDER BY track_key LIMIT 5",
    )
    .bind(&steps[0].quest)
    .fetch_all(&h.pool)
    .await?;
    let mut expected = std::collections::BTreeMap::new();
    let mut grants = Vec::new();
    for row in &steps[..done] {
        for state in &row.storage {
            if !state.preserve {
                expected.insert(state.track.clone(), state.set);
            }
        }
        if let Some(outfit) = &row.outfit {
            grants.push(outfit.grant_key(outfit.addons));
        }
    }
    assert_eq!(tracks, expected.into_iter().collect::<Vec<_>>());
    grants.sort_unstable();
    let actual: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key LIMIT 4",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(actual, grants);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 2",
    )
    .fetch_all(&h.pool)
    .await?;
    if done == steps.len() {
        assert_eq!(achievements, ["oteryn:achievement/mystic_fabric_magic"]);
    } else {
        assert!(achievements.is_empty());
    }
    for (i, row) in steps.iter().enumerate().skip(1) {
        let item = &row.take[0];
        let remaining = i64::from(item.count) * (i64::from(i >= done) + i64::from(i == 3));
        assert_eq!(
            quantity(h, &item.item).await?,
            remaining,
            "{} after {done}",
            item.item
        );
    }
    Ok(())
}
