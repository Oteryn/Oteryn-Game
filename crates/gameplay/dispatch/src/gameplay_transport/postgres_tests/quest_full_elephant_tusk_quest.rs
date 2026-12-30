//! Fandom Elephant Tusk Quest/Spoiler, Crystal 201189f8 data-global/startup/tables/chest.lua:2033.
use super::{
    TestResult,
    explorer_brooch_journey_fixtures::{chest, claims, rewards, use_expect, walk_to},
    quest_catalogue_chests_fixtures::cases_including,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};

use std::time::Instant;

#[test]
fn elephant_tusk_from_poacher_camp_to_both_tusks() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    // Prepare Premium and a backpack at Fandom's surface camp marker (128.157, 127.242).
    let start = tile(32925, 32754, -7);
    let place = Place {
        start,
        from: tile(start.x - 7, start.y - 5, start.floor),
        to: tile(start.x + 4, start.y + 5, start.floor),
    };
    walk_premium("elephant_tusk", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED elephant_tusk duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|q| q["display_name"] == "Elephant Tusk Quest")
        .ok_or("Elephant Tusk Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    let [claim] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected a single tusk claim".into());
    };
    let key = claim["key"].as_str().ok_or("claim key")?;
    let cases = cases_including(|k| k == key)?;
    let mut matches = cases.iter().filter(|c| c.claim == key);
    let case = matches.next().ok_or("tusk chest")?;
    assert!(case.servable && matches.next().is_none());
    assert_eq!((case.unique, case.appearance), (6185, 2472));
    assert_eq!(
        (case.root.as_str(), case.quantity),
        ("oteryn:item.tibia.i3044", 2)
    );
    assert!(case.contents.is_empty());
    let target = chest(w.owner, key)?;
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
    .ok_or("camp movement capabilities")?;
    super::annihilator_route_fixtures::refuse_distant_use(w.owner, w.admitted, &target).await?;
    claims(w.h, w.admitted, &[], 0).await?;
    assert!(rewards(w.h, w.admitted).await?.is_empty());

    let (x, y, floor) = case.position;
    walk_to(w.owner, w.admitted, tile(x, y + 1, floor)).await?;
    let premium = w
        .owner
        .premium_coordinator
        .take()
        .ok_or("Premium fixture")?;
    use_expect(w.owner, w.admitted, &target, UseDisposition::Rejected).await?;
    claims(w.h, w.admitted, &[], 0).await?;
    assert!(rewards(w.h, w.admitted).await?.is_empty());
    w.owner.premium_coordinator = Some(premium);

    use_expect(w.owner, w.admitted, &target, UseDisposition::Committed).await?;
    claims(w.h, w.admitted, &[key], 0).await?;
    let awarded = rewards(w.h, w.admitted).await?;
    let [(source, item, quantity, None, _)] = awarded.as_slice() else {
        return Err("expected one stack of tusks".into());
    };
    assert_eq!(source, key);
    assert_eq!(item, &case.root);
    assert_eq!(*quantity, i64::from(case.quantity));
    use_expect(w.owner, w.admitted, &target, UseDisposition::NothingToUse).await?;
    claims(w.h, w.admitted, &[key], 0).await?;
    assert_eq!(rewards(w.h, w.admitted).await?, awarded);
    Ok(())
}
