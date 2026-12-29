//! Fandom Throwing Star Quest/Spoiler. Start with a purchased pick and rope.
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
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
        StepDirection::{North, South},
    },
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
        bounds: if floor == -14 {
            [cell(32350, 32100, -14), cell(32583, 32223, -7)]
        } else {
            [
                cell(DIG.0 - 1, DIG.1 - 1, -15),
                cell(DIG.0 + 7, DIG.1 + 6, -15),
            ]
        },
        start: if floor == -14 {
            // Fandom's Ancient Temple entrance, Mapper 126.100,125.171.
            cell(32356, 32171, -7)
        } else {
            cell(DIG.0, DIG.1, -15)
        },
        ground_loot: &[],
        level: None,
        tools: &[
            ("oteryn:item.tibia.i3456", 1),
            ("oteryn:item.tibia.i3003", 1),
        ],
    })
}

fn enable_walking(j: &mut Journey<'_, '_, '_>) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(
        &j.owner,
        &mut j.admitted,
        &[
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
}

async fn park(j: &mut Journey<'_, '_, '_>) -> TestResult {
    enable_walking(j)?;
    let (x, y) = DIG;
    // Native landings along the Fandom route. Walk through the poison fields.
    for (tx, ty, z) in [
        (32356, 32171, 8),
        (32356, 32174, 9),
        (32355, 32143, 9),
        (32354, 32138, 10),
        (32355, 32138, 11), // Rotworms
        (32502, 32217, 12),
        (32499, 32217, 12), // Poison field
        (32493, 32215, 13), // Minotaurs
        (32577, 32179, 14), // Cyclopes
        (x, y - 1, 14),
    ] {
        walk_to(&mut j.owner, &mut j.admitted, p(tx, ty, z), 0).await?;
        j.assert_at(cell(tx, ty, -z)).await?;
        if z == 9 && ty == 32143 {
            // The north corridor ends at an ordinary closed castle door.
            j.use_at(cell(tx, ty - 1, -z), 1, Committed).await?;
            j.walk(&[North, North]).await?;
            j.assert_at(cell(tx, ty - 2, -z)).await?;
        }
    }
    j.checkpoint(false).await?;

    let ground = j.world.base().tile(x, y, -14).ok_or("park ground")?;
    assert_eq!(ground.appearance(0), Some(355));
    let key = crate::map::view::placement_key(cell(x, y, -14), 0).ok_or("pick ground")?;
    assert_eq!(j.world.facts().terrain_tool_action(key), Some(None));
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
    enable_walking(j)?;
    let mut chests = cases_including(|key| key == CLAIM)?;
    chests.retain(|c| c.claim == CLAIM);
    let [chest] = chests.as_slice() else {
        return Err("expected one throwing star box".into());
    };
    assert_eq!(chest.unique, 6159);
    assert_eq!(
        j.world
            .base()
            .tile(DIG.0, DIG.1, -15)
            .ok_or("ladder")?
            .appearance(1),
        Some(1948)
    );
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
