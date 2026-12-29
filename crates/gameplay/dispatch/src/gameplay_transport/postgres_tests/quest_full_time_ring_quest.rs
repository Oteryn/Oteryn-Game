//! Fandom Time Ring Quest/Spoiler and Crystal 201189f8 chest.lua:948-968.
//! Prepare only a backpack and a bought machete at the open Shadowthorn hole.
use super::TestResult;
use super::classic_quest_native_fixtures::reload_reward;
use super::explorer_brooch_journey_fixtures::{chest, claims, use_expect, walk_to};
use super::fixture::debug;
use super::quest_catalogue_chests_fixtures::cases_including;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::time::Instant;

// Fandom marks (129.36,125.182). The B3 hole (412) is one tile north-west.
const START: TilePos = tile(33059, 32182, -7);

#[test]
fn shadowthorn_hole_to_three_rewards() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let place = Place {
        start: START,
        from: tile(33035, 32170, -9),
        to: tile(33062, 32185, -7),
    };
    walk("time-ring", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED shadowthorn_hole_to_three_rewards duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let shard: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00000-00099.json"
    ))?;
    let quest = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|q| q["display_name"] == "Time Ring Quest")
        .ok_or("Time Ring Quest")?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":false})
    );
    let keys = quest["claims"]
        .as_array()
        .ok_or("claims")?
        .iter()
        .map(|c| c["key"].as_str().ok_or("claim key"))
        .collect::<Result<Vec<_>, _>>()?;
    let belongs = |key: &str| keys.contains(&key);
    let mut boxes = cases_including(belongs)?;
    boxes.retain(|c| belongs(&c.claim));
    boxes.sort_by_key(|c| c.unique);
    assert_eq!(keys.len(), 3);
    assert_eq!(boxes.len(), 3);

    w.give("oteryn:item.tibia.i3308", START).await?;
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
    assert_eq!(w.shows(tile(33059, 32181, -7), 0), Some(412));
    walk_to(w.owner, w.admitted, tile(33059, 32181, -8)).await?;
    // The west ramp drops onto the lower stair, one square west of the top.
    assert_eq!(w.shows(tile(33047, 32177, -8), 0), Some(469));
    walk_to(w.owner, w.admitted, tile(33046, 32177, -9)).await?;
    let first = chest(w.owner, &boxes[0].claim)?;
    // Wire USE would auto-walk to the chest. Check reach before that walk.
    super::annihilator_route_fixtures::refuse_distant_use(w.owner, w.admitted, &first).await?;
    claims(w.h, w.admitted, &[], 0).await?;

    let mut earned = Vec::new();
    for (c, (uid, item)) in boxes.iter().zip([(6049, 3076), (6050, 3053), (6051, 3082)]) {
        assert_eq!((c.unique, c.quantity), (uid, 1));
        assert_eq!(c.root, format!("oteryn:item.tibia.i{item}"));
        let (x, y, floor) = c.position;
        walk_to(w.owner, w.admitted, tile(x, y + 1, floor)).await?;
        let target = chest(w.owner, &c.claim)?;
        use_expect(w.owner, w.admitted, &target, Committed).await?;
        earned.push(c.claim.as_str());
        claims(w.h, w.admitted, &earned, 0).await?;
        use_expect(w.owner, w.admitted, &target, NothingToUse).await?;
        reload_reward(w.owner, w.admitted, w.h, &c.claim, &c.root).await?;
    }
    let fence = w.admitted.item_fence.ok_or("item fence")?;
    let bag = w
        .owner
        .root
        .read_character_backpack(w.owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?;
    let amulet = &bag
        .entries
        .iter()
        .find(|e| e.item.definition.production_key == boxes[2].root)
        .ok_or("Elven Amulet")?
        .item;
    let native = w
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native items")?;
    let (timed, _) =
        crate::gameplay_transport::timed_item_content::facts(native, &amulet.definition)
            .ok_or("amulet definition")?;
    assert_eq!(timed.full.charges(), Some(50));
    let partial: Option<i32> = sqlx::query_scalar(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(amulet.item_instance_id.as_slice())
    .fetch_optional(&w.h.pool)
    .await?;
    assert_eq!(partial, None);
    Ok(())
}
