use super::TestResult;
use super::explorer_brooch_journey_fixtures::{
    chest, claims, open_edron_orc_cave, use_expect, walk_to,
};
use super::quest_catalogue_chests_fixtures::cases_including;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk_premium};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::time::Instant;

#[test]
fn shaman_treasure_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    // Fandom's Edron Orc Cave entrance (129.149, 124.156) is already open
    // on the retained map. Start one step west with Premium and a backpack.
    let place = Place {
        start: tile(33172, 31900, -7),
        from: tile(33120, 31884, -9),
        to: tile(33174, 31933, -7),
    };
    walk_premium("shaman-treasure", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED shaman_treasure_full_journey duration={:?}",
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
        .find(|q| q["identity"]["key"] == "oteryn:quest.shaman_treasure_quest")
        .ok_or("Shaman Treasure Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    assert!(
        w.owner
            .session_premium_gate(w.admitted.game_session_id)
            .await
            .premium_current()
    );
    let [claim] = quest["claims"].as_array().ok_or("quest claims")?.as_slice() else {
        return Err("expected a single skeleton reward".into());
    };
    let key = claim["key"].as_str().ok_or("claim key")?;
    let cases = cases_including(|k| k == key)?;
    let mut matches = cases.iter().filter(|case| case.claim == key);
    let case = matches.next().ok_or("skeleton placement")?;
    assert!(case.servable && matches.next().is_none());
    let (x, y, floor) = case.position;
    let skeleton = chest(w.owner, key)?;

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
    use_expect(w.owner, w.admitted, &skeleton, UseDisposition::TooFar).await?;
    claims(w.h, w.admitted, &[], 0).await?;
    assert!(loot(w).await?.is_empty());

    // The ramp lands east of the upward tile. Walk west and south to the second
    // drop (385). Each landing is on the next floor of region x129-y124.
    for landing in [tile(33174, 31900, -8), tile(33164, 31932, -9)] {
        walk_to(w.owner, w.admitted, landing).await?;
        if landing.floor == -8 {
            open_edron_orc_cave(w.owner, w.admitted).await?;
        }
        claims(w.h, w.admitted, &[], 0).await?;
    }
    walk_to(w.owner, w.admitted, tile(x - 1, y, floor)).await?;
    assert!(loot(w).await?.is_empty());

    // Refuse the same adjacent character without current Premium before minting.
    let premium = w.owner.premium_coordinator.take();
    use_expect(w.owner, w.admitted, &skeleton, UseDisposition::Rejected).await?;
    claims(w.h, w.admitted, &[], 0).await?;
    assert!(loot(w).await?.is_empty());
    w.owner.premium_coordinator = premium;

    use_expect(w.owner, w.admitted, &skeleton, UseDisposition::Committed).await?;
    claims(w.h, w.admitted, &[key], 0).await?;
    let awarded = loot(w).await?;
    let [(bag, quantity, _, rune, count, _)] = awarded.as_slice() else {
        return Err("expected one bag with one stack of blank runes".into());
    };
    assert_eq!((bag, *quantity), (&case.root, i64::from(case.quantity)));
    assert_eq!(case.contents, [(rune.clone(), *count, 0)]);
    let intent = &quest["oteryn_recipe"]["payload"]["recipe"]["reward_intents"][0];
    assert_eq!(intent["item"]["key"], rune.as_str());
    assert_eq!(intent["count"], *count);
    use_expect(w.owner, w.admitted, &skeleton, UseDisposition::NothingToUse).await?;
    claims(w.h, w.admitted, &[key], 0).await?;
    assert_eq!(loot(w).await?, awarded);
    Ok(())
}

type Loot = (String, i64, Vec<u8>, String, i64, Vec<u8>);

async fn loot(w: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<Loot>> {
    let fence = w.admitted.item_fence.ok_or("item fence")?;
    Ok(sqlx::query_as(
        "SELECT b.definition_production_key,b.quantity::bigint,uuid_send(b.item_instance_id),
                i.definition_production_key,i.quantity::bigint,uuid_send(i.item_instance_id)
         FROM game_item_container_entries e
         JOIN game_item_instances b USING(item_instance_id)
         LEFT JOIN game_item_nested_entries n ON n.parent_item_instance_id=b.item_instance_id
         LEFT JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
         WHERE e.character_id=encode($1,'hex')::uuid AND b.lifecycle=1 LIMIT 2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&w.h.pool)
    .await?)
}
