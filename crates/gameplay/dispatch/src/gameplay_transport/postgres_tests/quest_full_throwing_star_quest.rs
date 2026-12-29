//! Fandom Throwing Star Quest/Spoiler. Prepare outside-bought pick and rope.
//! Crystal 201189f8 data-global/startup/tables/tile_pick.lua:24 marks this
//! ground with action 101. The pinned map lacks it, so the ladder below is
//! a separate fresh admission, never a simulated successful descent.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, use_tool, walk_to},
    mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey},
    quest_catalogue_chests_fixtures::cases_including,
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, NothingToUse, TooFar},
    world_spatial::StepDirection::South,
};
use std::{sync::LazyLock, time::Instant};

const DIG: (u16, u16) = (32517, 32107);
const CLAIM: &str = "oteryn:reward-claim.kv.throwingstar";

#[test]
fn park_pick_and_ladder_to_reward_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "throwing-star",
        256 << 20,
        || {
            run_journey(route("throwing_star_park", -14)?, park)?;
            run_journey(route("throwing_star_ladder", -15)?, ladder)
        },
    )?;
    println!(
        "POSTGRES_CASE_COMPLETED throwing_star_slice duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn route(name: &'static str, floor: i8) -> TestResult<Route> {
    static DEFINITIONS: LazyLock<serde_json::Result<serde_json::Value>> = LazyLock::new(|| {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/definitions/quests-00000-00099.json"
        )))
    });
    let definitions = DEFINITIONS.as_ref().map_err(|e| e.to_string())?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|r| &r["definition"])
        .find(|d| d["claims"][0]["key"] == CLAIM)
        .ok_or("throwing star definition")?;
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":false})
    );
    assert_eq!(quest["claims"].as_array().map(Vec::len), Some(1));
    Ok(Route {
        name,
        quest: quest["identity"]["key"].as_str().ok_or("quest identity")?,
        claim: CLAIM,
        reward: ("oteryn:item.tibia.i3287", 10),
        bounds: [
            cell(DIG.0 - 1, DIG.1 - 6, -15),
            cell(DIG.0 + 7, DIG.1 + 6, -14),
        ],
        start: cell(DIG.0, if floor == -14 { DIG.1 - 5 } else { DIG.1 }, floor),
        ground_loot: &[],
        level: None,
        tools: &[
            ("oteryn:item.tibia.i3456", 1),
            ("oteryn:item.tibia.i3003", 1),
        ],
    })
}

async fn park(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let (x, y) = DIG;
    j.walk(&[South; 4]).await?;
    j.assert_at(cell(x, y - 1, -14)).await?;
    let ground = j.world.base().tile(x, y, -14).ok_or("park ground")?;
    assert_eq!(ground.appearance(0), Some(355));
    // Crystal register_actions.lua:611-613 would transform this to hole 394.
    assert_eq!(
        use_tool(&mut j.owner, &mut j.admitted, 3456, p(x, y, 14), 0, 0).await?,
        NothingToUse
    );
    assert_eq!(j.target(cell(x, y, -14), 0)?.expected_revision, 0);
    j.walk(&[South]).await?;
    j.assert_at(cell(x, y, -14)).await?;
    j.checkpoint(false).await
}

async fn ladder(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let chests = cases_including(|key| key == CLAIM)?;
    let [chest] = chests.as_slice() else {
        return Err("expected one throwing star box".into());
    };
    assert_eq!(chest.unique, 6159);
    let (x, y, floor) = chest.position;
    let at = cell(x, y, floor);
    j.use_at(at, 1, TooFar).await?;
    j.checkpoint(false).await?;
    walk_to(&mut j.owner, &mut j.admitted, p(x, y, -floor), 1).await?;
    j.use_at(at, 1, Committed).await?;
    j.checkpoint(true).await?;
    j.reconnect().await?;
    j.use_at(at, 1, NothingToUse).await?;
    j.checkpoint(true).await
}
