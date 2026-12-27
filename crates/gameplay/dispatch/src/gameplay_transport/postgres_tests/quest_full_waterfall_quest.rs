//! Fandom Waterfall Quest/Spoiler, Crystal 201189f8 movements_waterfall.lua and chest.lua:2591.
use super::TestResult;
use super::classic_quest_native_fixtures::expect_step;
use super::desert_earned_route_fixtures::{walk_to, walk_to_adjacent};
use super::fixture::id;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_world_callbacks_fixtures::callback;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse, TooFar};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
    StepDirection::{East, North, South, West},
    StepDisposition,
};
use std::time::Instant;

const ROPE: &str = "oteryn:item.tibia.i3003";
const CLAIM: &str = "oteryn:reward-claim.quest.u8_1.waterfall_quest";

#[test]
fn waterfall_from_hidden_hole() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "waterfall",
        256 << 20,
        || {
            // Fandom's marker is near the hole. The actual opening and rope spots are
            // in content/world/placements/region-z04..08-x128-y127.b3 (1066 over 386).
            let route = |start| Route {
                name: "waterfall_quest",
                quest: "oteryn:quest.waterfall_quest",
                claim: CLAIM,
                reward: ("oteryn:item.tibia.i5926", 1),
                // The region compiler loads every floor. Check the western route
                // as a rectangle and the entrance separately below, since the
                // vegetation north and south of the hole is provisional.
                bounds: [cell(32958, 32604, -8), cell(32992, 32650, -4)],
                start,
                ground_loot: &[],
                level: None,
                tools: &[(ROPE, 1)],
            };
            run_journey(route(cell(32996, 32610, -7)), approach_cliff)?;
            // Independent water-side control, as in train5_stateless_step_portal.
            // No progress or inventory is carried across the blocked descent.
            let lip = callback("waterfall-cliff")?
                .selector
                .position
                .ok_or("cliff")?;
            run_journey(route(cell(lip.x + 1, lip.y, lip.floor)), water_side)
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED waterfall_from_hidden_hole duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    cell(p.x, p.y, p.floor)
}

fn prepare(j: &mut Journey<'_, '_, '_>) -> TestResult {
    j.owner.admit_premium(id(40), j.admitted.game_session_id);
    super::qd_world_fixtures::select_talk_capabilities(
        &j.owner,
        &mut j.admitted,
        &[
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
}

async fn approach_cliff(j: &mut Journey<'_, '_, '_>) -> TestResult {
    prepare(j)?;
    // Approach from the open ground east of the fern. Check all three entry tiles
    // on the compiled map, including the hole and its rope spot below.
    let map = j.owner.bundle_map().ok_or("entrance map")?;
    for (at, ids) in [
        (cell(32996, 32610, -7), &[1020][..]),
        (cell(32994, 32610, -7), &[1020, 1066][..]),
        (cell(32994, 32610, -8), &[386][..]),
    ] {
        let stack = crate::map::view::compose_tile(&map.overlay, &map.facts, at)
            .map_err(super::fixture::debug)?
            .ok_or("entrance tile")?;
        assert_eq!(
            stack
                .entries
                .iter()
                .map(|e| e.facts.appearance_id)
                .collect::<Vec<_>>(),
            ids
        );
    }
    // Find a legal walk through the actual opening, including the floor change.
    super::classic_quest_native_fixtures::walk_to(
        &mut j.owner,
        &mut j.admitted,
        Position {
            x: 32994,
            y: 32610,
            floor: -8,
        },
        0,
    )
    .await?;
    j.assert_at(cell(32994, 32610, -8)).await?;
    j.checkpoint(false).await?;
    for (x, y, floor) in [
        (32973, 32620, -8),
        (32971, 32619, -7),
        (32970, 32618, -6),
        (32969, 32619, -5),
    ] {
        let spot = Position { x, y, floor };
        super::classic_quest_native_fixtures::walk_to(&mut j.owner, &mut j.admitted, spot, 0)
            .await?;
        j.assert_at(tile(spot)).await?;
        assert_eq!(
            super::classic_quest_native_fixtures::use_tool(
                &mut j.owner,
                &mut j.admitted,
                3003,
                spot,
                0,
                0
            )
            .await?,
            Committed,
            "rope at {spot:?}"
        );
        j.assert_at(cell(x, y + 1, floor + 1)).await?;
        j.checkpoint(false).await?;
    }
    let cliff = callback("waterfall-cliff")?;
    let lip = cliff.selector.position.ok_or("cliff")?;
    let approach = Position {
        x: lip.x - 1,
        floor: lip.floor + 1,
        ..lip
    };
    walk_to(&mut j.owner, &mut j.admitted, approach).await?;
    j.assert_at(tile(approach)).await?;
    // Terrain 469 drops onto the blocked cliff. paced_movement checks for
    // a blocked portal only on the starting floor, before floor::follow.
    expect_step(
        &mut j.owner,
        &mut j.admitted,
        East,
        StepDisposition::Blocked,
    )
    .await?;
    j.assert_at(tile(approach)).await?;
    j.checkpoint(false).await
}

async fn water_side(j: &mut Journey<'_, '_, '_>) -> TestResult {
    prepare(j)?;
    let cliff = callback("waterfall-cliff")?;
    expect_step(&mut j.owner, &mut j.admitted, West, StepDisposition::Moved).await?;
    let pool = cliff.teleport.ok_or("pool")?;
    j.assert_at(tile(pool)).await?;
    let splash = callback("waterfall-splash")?
        .selector
        .position
        .ok_or("splash")?;
    for _ in pool.y..splash.y {
        expect_step(&mut j.owner, &mut j.admitted, South, StepDisposition::Moved).await?;
    }
    j.assert_at(tile(splash)).await?;
    let entry = callback("waterfall-cave-entry")?;
    expect_step(&mut j.owner, &mut j.admitted, North, StepDisposition::Moved).await?;
    j.assert_at(tile(entry.teleport.ok_or("cave")?)).await?;
    j.checkpoint(false).await?;
    let chest = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|c| c.claim == CLAIM && c.servable)
        .ok_or("pirate chest")?;
    let (x, y, floor) = chest.position;
    let beach = cell(x, y, floor);
    j.use_at(beach, 1, TooFar).await?;
    j.checkpoint(false).await?;
    walk_to_adjacent(
        &mut j.owner,
        &mut j.admitted,
        super::quest_world_callbacks_fixtures::local(Position { x, y, floor }),
    )
    .await?;
    for expected in [Committed, NothingToUse] {
        j.use_at(beach, 1, expected).await?;
        j.checkpoint(true).await?;
        let contents: Vec<(String, i64)> = sqlx::query_as(
            "SELECT child.definition_production_key, child.quantity
             FROM game_reward_claim_mint_receipts r
             JOIN game_item_instances bag USING (item_instance_id)
             JOIN game_item_nested_entries e ON e.parent_item_instance_id=bag.item_instance_id
             JOIN game_item_instances child ON child.item_instance_id=e.item_instance_id
             WHERE bag.definition_production_key=$1 ORDER BY child.definition_production_key LIMIT 3",
        )
        .bind(&chest.root)
        .fetch_all(&j.h.pool)
        .await?;
        assert_eq!(
            contents,
            [
                ("oteryn:item.tibia.i3097".into(), 1),
                ("oteryn:item.tibia.i6096".into(), 1)
            ]
        );
    }
    let exit = callback("waterfall-cave-exit")?;
    let p = exit.selector.position.ok_or("exit")?;
    walk_to(&mut j.owner, &mut j.admitted, Position { y: p.y + 1, ..p }).await?;
    expect_step(&mut j.owner, &mut j.admitted, North, StepDisposition::Moved).await?;
    j.assert_at(tile(exit.teleport.ok_or("return")?)).await?;
    j.checkpoint(true).await
}
