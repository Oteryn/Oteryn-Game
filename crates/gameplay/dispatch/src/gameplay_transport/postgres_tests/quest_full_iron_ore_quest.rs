//! Fandom Iron Ore Quest/Spoiler, Crystal 201189f8 startup/tables/chest.lua:1696-1703.
use super::TestResult;
use super::annihilator_route_fixtures::refuse_distant_use;
use super::classic_quest_native_fixtures::walk_to;
use super::l6_paradox_native_fixtures::at;
use super::mintwallin_cyclops_quest_journey_fixtures::{Route, cell, run_journey};
use super::quest_catalogue_chests_fixtures::cases_including;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection,
};
use serde_json::Value;
use std::sync::OnceLock;

#[test]
fn iron_ore_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "iron-ore",
        256 << 20,
        journey,
    )?;
    println!(
        "POSTGRES_CASE_COMPLETED iron_ore duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn journey() -> TestResult {
    // Route borrows the embedded keys for the lifetime of the scenario thread.
    static SHARD: OnceLock<serde_json::Result<Value>> = OnceLock::new();
    let shard = SHARD
        .get_or_init(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/definitions/quests-00000-00099.json"
            )))
        })
        .as_ref()
        .map_err(|err| err.to_string())?;
    let quest = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|r| &r["definition"])
        .find(|q| q["display_name"] == "Iron Ore Quest")
        .ok_or("Iron Ore definition")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":false})
    );
    let [reference] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected one Iron Ore claim".into());
    };
    let claim = reference["key"].as_str().ok_or("claim key")?;
    let mut chests = cases_including(|k| k == claim)?
        .into_iter()
        .filter(|c| c.claim == claim);
    let chest = chests.next().ok_or("Iron Ore chest")?;
    assert!(chest.servable && chests.next().is_none());
    assert_eq!((chest.appearance, chest.unique), (2472, 6144));
    assert_eq!(
        (chest.root.as_str(), chest.quantity),
        ("oteryn:item.tibia.i5880", 1)
    );
    let (x, y, floor) = chest.position;
    let target = cell(x, y, floor);
    // Prepare only the surface approach east of the northern mine stairs.
    let start = cell(32546, 31908, -7);
    let route = Route {
        name: "iron_ore_quest",
        quest: quest["identity"]["key"].as_str().ok_or("quest key")?,
        claim,
        reward: ("oteryn:item.tibia.i5880", 1),
        bounds: [
            cell(x - 10, y - 10, floor),
            cell(start.x + 5, start.y + 2, start.floor),
        ],
        start,
        ground_loot: &[],
        level: None,
        tools: &[],
    };
    run_journey(route, async move |j| {
        let tile = j.world.base().tile(x, y, floor).ok_or("ore tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, chest.appearance, Some(chest.unique))?;
        j.walk(&[StepDirection::West; 2]).await?;
        let landing = at(&j.owner, &j.admitted).await?;
        assert_eq!(
            landing,
            Position {
                x: start.x - 3,
                y: start.y,
                floor
            }
        );
        let distant = j.target(target, ordinal)?;
        refuse_distant_use(&mut j.owner, &j.admitted, &distant).await?;
        j.checkpoint(false).await?;

        let original = j.admitted.continuity.selected_capabilities;
        j.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            j.owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                CAPABILITY_PACED_MOVEMENT_V1,
                15,
                16,
                18,
                CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("mine movement capabilities")?;
        walk_to(&mut j.owner, &mut j.admitted, Position { x, y, floor }, 1).await?;
        j.admitted.continuity.selected_capabilities = original;
        let beside = at(&j.owner, &j.admitted).await?;
        assert!(beside.x < landing.x && beside.y < landing.y);
        j.checkpoint(false).await?;
        j.use_at(target, ordinal, Committed).await?;
        j.checkpoint(true).await?;
        j.reconnect().await?;
        j.assert_at(cell(beside.x, beside.y, beside.floor)).await?;
        j.checkpoint(true).await?;
        j.use_at(target, ordinal, NothingToUse).await?;
        j.checkpoint(true).await
    })
}
