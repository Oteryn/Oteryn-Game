//! Fandom Double Hero Quest and Crystal 201189f8 chest.lua, UIDs 6032 and 6033.
//! Prepare Premium, a backpack and the Hero Cave room approach. Neither kill
//! credit nor a rope is checked by the chests.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, walk_to},
    explorer_brooch_journey_fixtures::{assert_progress, chest, claims, rewards, use_expect},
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
fn double_hero_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let cases = cases_including(|_| false)?;
    let (x, y, floor) = cases
        .iter()
        .find(|c| c.unique == 6032)
        .ok_or("Red Gem chest")?
        .position;
    let place = Place {
        from: tile(x - 3, y - 8, floor),
        to: tile(x + 9, y + 3, floor),
        start: tile(x + 6, y - 5, floor),
    };
    walk_premium("double-hero-full", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED double_hero_full_journey duration={:?}",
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
        .find(|q| q["display_name"] == "Double Hero Quest")
        .ok_or("Double Hero Quest")?;
    let key = quest["identity"]["key"].as_str().ok_or("quest key")?;
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    let [first, second] = quest["claims"].as_array().ok_or("quest claims")?.as_slice() else {
        return Err("expected two Hero Cave chests".into());
    };
    let keys = [
        first["key"].as_str().ok_or("gem claim")?,
        second["key"].as_str().ok_or("ring claim")?,
    ];
    let cases = cases_including(|claim| keys.contains(&claim))?;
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
    let mut earned = rewards(w.h, w.admitted).await?;
    assert!(earned.is_empty());
    for (index, item) in ["oteryn:item.tibia.i3039", "oteryn:item.tibia.i3093"]
        .iter()
        .enumerate()
    {
        let claim = keys[index];
        let case = cases
            .iter()
            .find(|c| c.claim == claim)
            .ok_or("chest placement")?;
        let (x, y, floor) = case.position;
        let target = chest(w.owner, claim)?;
        walk_to(w.owner, w.admitted, p(x, y, -floor), 1).await?;
        let premium = w.owner.premium_coordinator.take();
        use_expect(w.owner, w.admitted, &target, UseDisposition::Rejected).await?;
        w.owner.premium_coordinator = premium;
        claims(w.h, w.admitted, &keys[..index], i64::try_from(index)?).await?;
        assert_eq!(rewards(w.h, w.admitted).await?, earned);
        assert_progress(w.owner, w.h, w.admitted, key, false, &[]).await?;

        use_expect(w.owner, w.admitted, &target, UseDisposition::Committed).await?;
        earned = rewards(w.h, w.admitted).await?;
        assert_eq!(earned.len(), index + 1);
        let (source, minted, quantity, _, _) = &earned[index];
        assert_eq!(
            (source.as_str(), minted.as_str(), *quantity),
            (claim, *item, 1)
        );
        use_expect(w.owner, w.admitted, &target, UseDisposition::NothingToUse).await?;
        assert_eq!(rewards(w.h, w.admitted).await?, earned);
        claims(w.h, w.admitted, &keys[..=index], i64::try_from(index + 1)?).await?;
        assert_progress(w.owner, w.h, w.admitted, key, index + 1 == keys.len(), &[]).await?;
    }
    Ok(())
}
