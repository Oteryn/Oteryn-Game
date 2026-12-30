//! Fandom Power Ring Quest/Spoiler and Crystal 201189f8 chest.lua:1754-1768.
//! Prepare a free character by the river with a backpack and a purchased rope.
//! The cave creatures are hazards, with no kill-credit requirement.
use super::{
    TestResult,
    classic_quest_native_fixtures::walk_to,
    explorer_brooch_journey_fixtures::{chest, claims, rewards, use_expect, walk_to as walk_exact},
    quest_catalogue_chests_fixtures::cases,
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, NothingToUse},
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use serde_json::Value;
use std::time::Instant;

const ROPE: &str = "oteryn:item.tibia.i3003";
// World placements region-z07-x127-y124.b3, rope spot i386 under i294.
const SPOT: crate::map::overlay::TilePos = tile(32576, 31797, -7);

#[test]
fn power_ring_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let place = Place {
        from: tile(32570, 31770, -9),
        to: tile(32615, 31810, -6),
        start: tile(SPOT.x, SPOT.y + 1, SPOT.floor),
    };
    let result = walk("power_ring_quest", place, |w| Box::pin(journey(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED power_ring_quest_full_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["wiki"]["title"] == "Power Ring Quest")
        .ok_or("Power Ring Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["requirements"]["premium"], false);
    assert_eq!(quest["requirements"]["min_level"], 0);
    let bindings = quest["claims"].as_array().ok_or("claims")?;
    assert_eq!(bindings.len(), 2);
    let cases = cases()?;

    w.owner.test_step_wait_receipts = Some(true);
    w.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        w.owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("cave movement capabilities")?;
    w.give(ROPE, tile(SPOT.x, SPOT.y + 1, SPOT.floor)).await?;
    assert_eq!(w.use_tool(ROPE, SPOT, 0).await?, Committed);
    assert!(w.is_at(tile(SPOT.x, SPOT.y + 1, SPOT.floor + 1)).await?);

    // Landings below the north ladder, northeast hole and southwest drop
    // in region-z06..09-x127-y124.b3. Each intervening STEP checks its landing.
    for landing in [
        tile(32593, 31782, -7),
        tile(32608, 31778, -8),
        tile(32602, 31782, -9),
    ] {
        walk_exact(w.owner, w.admitted, landing).await?;
        claims(w.h, w.admitted, &[], 0).await?;
    }

    let mut keys = Vec::new();
    let mut earned = Vec::new();
    for (binding, item) in bindings
        .iter()
        .zip(["oteryn:item.tibia.i3050", "oteryn:item.tibia.i3056"])
    {
        let key = binding["key"].as_str().ok_or("claim key")?;
        let mut matches = cases
            .iter()
            .filter(|case| case.servable && case.claim == key);
        let case = matches.next().ok_or("missing served chest")?;
        assert!(matches.next().is_none());
        assert_eq!((case.root.as_str(), case.quantity), (item, 1));
        let (x, y, floor) = case.position;
        let target = chest(w.owner, key)?;
        if keys.is_empty() {
            super::annihilator_route_fixtures::refuse_distant_use(w.owner, w.admitted, &target)
                .await?;
            claims(w.h, w.admitted, &[], 0).await?;
            assert!(rewards(w.h, w.admitted).await?.is_empty());
        }
        walk_to(w.owner, w.admitted, Position { x, y, floor }, 1).await?;
        use_expect(w.owner, w.admitted, &target, Committed).await?;
        keys.push(key);
        claims(w.h, w.admitted, &keys, 0).await?;
        let current = rewards(w.h, w.admitted).await?;
        assert_eq!(current.len(), keys.len());
        assert!(current.starts_with(&earned));
        let (claim, root, count, number, _) = current.last().ok_or("minted reward")?;
        assert_eq!(
            (claim.as_str(), root.as_str(), *count, *number),
            (key, item, 1, None)
        );
        earned = current;

        w.owner.admit_quest_session(w.admitted).await;
        use_expect(w.owner, w.admitted, &target, NothingToUse).await?;
        claims(w.h, w.admitted, &keys, 0).await?;
        assert_eq!(rewards(w.h, w.admitted).await?, earned);
    }
    Ok(())
}
