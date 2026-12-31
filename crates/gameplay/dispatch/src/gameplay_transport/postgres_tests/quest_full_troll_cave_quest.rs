//! Tibia Fandom Troll Cave Quest/Spoiler, Crystal 201189f8 chest.lua:873-886.
//! Prepare Premium, a backpack and a rope beside the Edron castle drain.
//! Each choice starts with a fresh character and walks the native map.
use super::{
    TestResult,
    explorer_brooch_journey_fixtures::{claims, rewards, walk_to},
    quest_catalogue_chests_fixtures::cases_including,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::content::ReferenceItemField::Known;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, NothingToUse, Rejected},
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use std::time::Instant;

#[test]
fn troll_cave_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let place = Place {
        from: tile(33100, 31710, -11),
        to: tile(33175, 31835, -7),
        start: tile(33165, 31828, -7),
    };
    walk_premium("troll-necklace", place, |w| Box::pin(play(w, 6039)))?;
    walk_premium("troll-legs", place, |w| Box::pin(play(w, 6040)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED troll_cave_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>, choice: u16) -> TestResult {
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = shard["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|row| &row["definition"])
        .find(|q| q["display_name"] == "Troll Cave Quest")
        .ok_or("Troll Cave Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":true})
    );
    let [binding] = quest["claims"].as_array().ok_or("claims")?.as_slice() else {
        return Err("expected a single shared claim".into());
    };
    let key = binding["key"].as_str().ok_or("claim key")?;
    let cases = cases_including(|claim| claim == key)?;
    let mut boxes: Vec<_> = cases.iter().filter(|c| c.claim == key).collect();
    boxes.sort_by_key(|c| c.unique);
    let [north, south] = boxes.as_slice() else {
        return Err("expected two eastern boxes".into());
    };
    assert_eq!((north.unique, south.unique), (6039, 6040));
    assert_eq!(north.root, "oteryn:item.tibia.i3083");
    assert_eq!(south.root, "oteryn:item.tibia.i3372");
    let native = w
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native items")?;
    let necklace = native
        .item_policy(&north.root, "definition-r1")
        .ok_or("garlic necklace")?;
    assert!(matches!(&necklace.record().semantics.charges, Known(c) if c.count == Known(150)));

    let rope = "oteryn:item.tibia.i3003";
    w.give(rope, tile(33165, 31828, -7)).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        w.owner,
        w.admitted,
        &[
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )?;

    // Map regions x129-y124 and x129-y123. The drain opens onto a sewer grate.
    walk_to(w.owner, w.admitted, tile(33165, 31827, -8)).await?;
    walk_to(w.owner, w.admitted, tile(33168, 31824, -8)).await?;
    assert_eq!(w.use_object(tile(33168, 31823, -8), 1).await?, Committed);
    assert!(w.is_at(tile(33168, 31823, -9)).await?);
    for landing in [tile(33151, 31820, -10), tile(33147, 31824, -11)] {
        walk_to(w.owner, w.admitted, landing).await?;
        claims(w.h, w.admitted, &[], 0).await?;
    }

    // Climb the western shaft to the grass outside town.
    for spot in [
        tile(33133, 31805, -11),
        tile(33130, 31809, -10),
        tile(33131, 31806, -9),
        tile(33128, 31810, -8),
    ] {
        walk_to(w.owner, w.admitted, spot).await?;
        assert_eq!(
            w.use_tool(rope, spot, 0).await?,
            Committed,
            "rope at {spot:?}"
        );
        assert!(w.is_at(tile(spot.x, spot.y + 1, spot.floor + 1)).await?);
    }
    // Cave entrance, north-east passage, then the northern room.
    for landing in [
        tile(33117, 31775, -8),
        tile(33119, 31740, -9),
        tile(33128, 31729, -10),
    ] {
        walk_to(w.owner, w.admitted, landing).await?;
        claims(w.h, w.admitted, &[], 0).await?;
    }

    let (chosen, other) = if choice == north.unique {
        (north, south)
    } else {
        (south, north)
    };
    for case in [chosen, other] {
        let (x, y, floor) = case.position;
        let at = tile(x, y, floor);
        assert!(case.servable);
        assert_eq!(w.shows(at, 1), Some(case.appearance));
        walk_to(w.owner, w.admitted, tile(x - 1, y, floor)).await?;
        if case.unique == choice {
            let premium = w.owner.premium_coordinator.take().ok_or("Premium")?;
            assert_eq!(w.use_object(at, 1).await?, Rejected);
            claims(w.h, w.admitted, &[], 0).await?;
            assert!(rewards(w.h, w.admitted).await?.is_empty());
            w.owner.premium_coordinator = Some(premium);
            assert_eq!(w.use_object(at, 1).await?, Committed);
        }
        assert_eq!(w.use_object(at, 1).await?, NothingToUse);
        claims(w.h, w.admitted, &[key], 0).await?;
        let loot = rewards(w.h, w.admitted).await?;
        let [(claim, item, quantity, None, _)] = loot.as_slice() else {
            return Err("expected one carried reward".into());
        };
        assert_eq!((claim.as_str(), item, *quantity), (key, &chosen.root, 1));
    }
    Ok(())
}
