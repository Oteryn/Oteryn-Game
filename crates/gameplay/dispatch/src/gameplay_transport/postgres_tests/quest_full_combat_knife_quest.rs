use super::{
    TestResult,
    annihilator_route_fixtures::refuse_distant_use,
    explorer_brooch_journey_fixtures::{chest, claims, rewards, use_expect, walk_to},
    quest_catalogue_chests_fixtures::cases,
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use serde_json::Value;
use std::time::Instant;

#[test]
fn combat_knife_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    // Fandom Combat Knife Quest/Spoiler, mapper 125.117 / 125.221.
    // The marker is on blocked terrain. Start south of the ramp without tools or Premium.
    let place = Place {
        from: tile(32097, 32209, -8),
        to: tile(32123, 32237, -7),
        start: tile(32117, 32223, -7),
    };
    walk("combat_knife_quest", place, |player| {
        Box::pin(journey(player))
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED combat_knife_quest_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn journey(player: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["display_name"] == "Combat Knife Quest")
        .ok_or("Combat Knife Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["requirements"]["premium"], false);
    assert_eq!(quest["requirements"]["min_level"], 0);
    let [binding] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected one Combat Knife chest".into());
    };
    let key = binding["key"].as_str().ok_or("claim key")?;
    let case = cases()?
        .into_iter()
        .find(|case| case.claim == key && case.servable)
        .ok_or("served Combat Knife chest")?;
    // Crystal 201189f8 data-global/startup/tables/chest.lua:563-570.
    assert_eq!(case.root, "oteryn:item.tibia.i3292");
    assert_eq!(case.quantity, 1);
    assert!(case.contents.is_empty());
    let target = chest(player.owner, key)?;
    let (x, y, floor) = case.position;
    player.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        player.owner.offered_capabilities(),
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
    .ok_or("sewer movement capabilities")?;

    // Descend the ramp, follow the north passage and turn west to the rat room.
    for waypoint in [
        tile(32118, 32222, -8),
        tile(32114, 32212, -8),
        tile(32107, 32216, -8),
        tile(x, y - 2, floor),
    ] {
        walk_to(player.owner, player.admitted, waypoint).await?;
        claims(player.h, player.admitted, &[], 0).await?;
    }
    refuse_distant_use(player.owner, player.admitted, &target).await?;
    claims(player.h, player.admitted, &[], 0).await?;
    assert!(rewards(player.h, player.admitted).await?.is_empty());

    walk_to(player.owner, player.admitted, tile(x, y - 1, floor)).await?;
    use_expect(
        player.owner,
        player.admitted,
        &target,
        UseDisposition::Committed,
    )
    .await?;
    claims(player.h, player.admitted, &[key], 0).await?;
    let granted = rewards(player.h, player.admitted).await?;
    let [(claim, item, quantity, None, _)] = granted.as_slice() else {
        return Err(format!("expected one carried Combat Knife, got {granted:?}").into());
    };
    assert_eq!(claim, key);
    assert_eq!(item, &case.root);
    assert_eq!(*quantity, i64::from(case.quantity));

    use_expect(
        player.owner,
        player.admitted,
        &target,
        UseDisposition::NothingToUse,
    )
    .await?;
    claims(player.h, player.admitted, &[key], 0).await?;
    assert_eq!(rewards(player.h, player.admitted).await?, granted);
    Ok(())
}
