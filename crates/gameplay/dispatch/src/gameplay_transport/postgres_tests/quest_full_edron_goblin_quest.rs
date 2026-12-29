//! Fandom Edron Goblin Quest/Spoiler, plus Oteryn's separate cave survey.
//! Prepare Premium, a backpack and a bought rope. The map coordinates without
//! callbacks are the drain, rope spot and three holes in region x129-y124.
use super::{
    TestResult,
    creature_death_fixtures::death,
    explorer_brooch_journey_fixtures::{chest, claims, rewards, use_expect, walk_to},
    fixture::debug,
    quest_world_callbacks_fixtures::callback,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority,
};
use oteryn_gameplay_quests::quest::native_kills;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::time::Instant;

#[test]
fn edron_goblin_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let place = Place {
        from: tile(33070, 31790, -10),
        to: tile(33175, 31860, -7),
        start: tile(33165, 31826, -7),
    };
    walk_premium("edron-goblin", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED edron_goblin_full_journey duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let entry = callback("m01b/edron-goblin/s1/entry")?;
    let throne = callback("m01b/edron-goblin/s3/edrongoblin1")?;
    let hill = entry.selector.position.ok_or("hill")?;
    let approach = throne.selector.position.ok_or("throne approach")?;
    let survey = &throne
        .storage
        .iter()
        .find(|s| s.increment)
        .ok_or("survey")?
        .track;
    let counter = native_kills::COUNTERS
        .iter()
        .find(|c| c.quest == entry.quest)
        .ok_or("Goblin counter")?;
    assert_eq!(counter.creature, "oteryn:creature.goblin");
    assert_eq!(counter.maximum, 10);
    assert!(
        w.owner
            .session_premium_gate(w.admitted.game_session_id)
            .await
            .premium_current()
    );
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
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let definition = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|q| q["identity"]["key"] == entry.quest)
        .ok_or("Edron quest")?;
    assert_eq!(
        definition["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    let [first, second] = definition["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected two chests".into());
    };
    let keys = [
        first["key"].as_str().ok_or("amulet claim")?,
        second["key"].as_str().ok_or("shield claim")?,
    ];
    let amulet = chest(w.owner, keys[0])?;
    let shield = chest(w.owner, keys[1])?;
    use_expect(w.owner, w.admitted, &amulet, UseDisposition::TooFar).await?;
    claims(w.h, w.admitted, &[], 0).await?;

    let rope = "oteryn:item.tibia.i3003";
    w.give(rope, tile(33165, 31826, -7)).await?;
    walk_to(w.owner, w.admitted, tile(33165, 31827, -8)).await?;
    w.stand(tile(33129, 31810, -8)).await?;
    assert_eq!(
        w.use_tool(rope, tile(33128, 31810, -8), 0).await?,
        UseDisposition::Committed
    );
    assert!(w.is_at(tile(33128, 31811, -7)).await?);
    let beside = tile(hill.x + 1, hill.y, hill.floor);
    w.stand(beside).await?;
    // The step itself is public. Without current Premium it earns no survey credit.
    let premium = w
        .owner
        .premium_coordinator
        .take()
        .ok_or("Premium coordinator")?;
    walk_to(w.owner, w.admitted, tile(hill.x, hill.y, hill.floor)).await?;
    assert_eq!(w.track(counter.gate).await?.unwrap_or_default(), 0);
    w.owner.premium_coordinator = Some(premium);
    walk_to(w.owner, w.admitted, beside).await?;
    walk_to(w.owner, w.admitted, tile(hill.x, hill.y, hill.floor)).await?;
    assert_eq!(w.track(counter.gate).await?, Some(1));
    walk_to(w.owner, w.admitted, tile(33107, 31847, -8)).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(w.owner, w.admitted).await?;
    for n in 1..=counter.maximum {
        death(
            w.owner,
            w.admitted,
            counter.creature,
            70000 + u64::try_from(n)?,
        )
        .await?;
        assert_eq!(w.track(counter.track).await?, Some(n));
    }
    for landing in [
        tile(33092, 31837, -9),
        tile(33102, 31822, -10),
        tile(approach.x, approach.y, approach.floor),
    ] {
        walk_to(w.owner, w.admitted, landing).await?;
    }
    assert_eq!(w.track(survey).await?, Some(1));
    claims(w.h, w.admitted, &[], 0).await?;
    for (i, target) in [&amulet, &shield].into_iter().enumerate() {
        use_expect(w.owner, w.admitted, target, UseDisposition::Committed).await?;
        use_expect(w.owner, w.admitted, target, UseDisposition::NothingToUse).await?;
        claims(w.h, w.admitted, &keys[..=i], 0).await?;
        let fence = w.admitted.item_fence.ok_or("claim fence")?;
        let state = w
            .owner
            .root
            .read_character_quest_state(w.owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            state
                .states()
                .get(&entry.quest)
                .is_some_and(|s| s.completed),
            i == 1
        );
        let items = rewards(w.h, w.admitted).await?;
        assert_eq!(items.len(), i + 1);
        for (j, (claim, item, count, _, _)) in items.iter().enumerate() {
            assert_eq!(claim, keys[j]);
            assert_eq!(
                item,
                ["oteryn:item.tibia.i3054", "oteryn:item.tibia.i3409"][j]
            );
            assert_eq!(*count, 1);
        }
    }
    // Crystal chest.lua:839 gives one fully charged amulet. A partial charge
    // override would replace the 200 charges on its item definition.
    use crate::content::ReferenceItemField::Known;
    let native = w
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let amulet = native
        .item_policy("oteryn:item.tibia.i3054", "definition-r1")
        .ok_or("Silver Amulet")?;
    assert!(matches!(&amulet.record().semantics.charges, Known(c) if c.count == Known(200)));
    let partial: Option<i32> = sqlx::query_scalar(
        "SELECT t.charges FROM game_reward_claim_mint_receipts r
         LEFT JOIN game_item_timed_states t USING(item_instance_id)
         WHERE r.claim_production_key = $1 LIMIT 1",
    )
    .bind(keys[0])
    .fetch_one(&w.h.pool)
    .await?;
    assert_eq!(partial, None);
    Ok(())
}
