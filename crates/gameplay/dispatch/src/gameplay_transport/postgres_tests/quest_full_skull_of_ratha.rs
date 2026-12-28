//! Fandom 756266 / 749158, Crystal 201189f8 chest.lua 1216, 1225, 2057.
//! Start in Amazon Camp after swamp travel. Guards are ambient, not kill-credit
//! gates. The optional Society sale is separate from the three once-only bags.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, walk_to},
    explorer_brooch_journey_fixtures::{assert_progress, chest, claims, use_expect},
    quest_catalogue_chests_fixtures::{CatalogueChest, cases},
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, NothingToUse},
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use std::time::Instant;

const HILL: &str = "oteryn:reward-claim.quest.u7_6.explorer_society.skull_of_ratha.bag1";
const SECOND: &str = "oteryn:reward-claim.quest.u7_6.explorer_society.skull_of_ratha.bag2";
const BASEMENT: &str = "oteryn:reward-claim.kv.witch_house_quest";

#[test]
fn skull_of_ratha_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "skull_of_ratha_full_journey";
    // Amazon approach south of Witch Hill (world/spawns/spawns-10000-11999.json).
    let entry = tile(32843, 31932, -7);
    let place = Place {
        start: entry,
        from: tile(entry.x, 31909, -8),
        to: tile(32871, entry.y, -6),
    };
    let result = walk(name, place, |w| Box::pin(play(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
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
    .ok_or("journey capabilities")?;
    let catalogue = cases()?;
    let find = |key: &str| {
        catalogue
            .iter()
            .find(|c| c.claim == key && c.servable)
            .ok_or("missing Ratha chest")
    };
    let route = [find(HILL)?, find(SECOND)?, find(BASEMENT)?];
    let quest = w
        .owner
        .quest_catalogue
        .as_ref()
        .ok_or("quest catalogue")?
        .transition("oteryn:quest-transition/quest/u7_6/explorer_society/skull_of_ratha/bag1/chest")
        .ok_or("first bag transition")?
        .quest
        .clone();
    let mut claimed = Vec::new();
    let mut tracks = Vec::new();
    // The shared claim set appends /claimed. The Society offer reads the
    // unsuffixed storage instead, so report that value separately below.
    for reward in route {
        let marker = reward
            .claim
            .strip_prefix("oteryn:reward-claim.")
            .ok_or("claim prefix")?
            .replace('.', "/");
        tracks.push(format!("oteryn:quest-progress/{marker}/claimed"));
    }
    let mut progress: Vec<_> = tracks.iter().map(|t| (t.as_str(), None)).collect();
    for (index, reward) in route.iter().enumerate() {
        let target = chest(w.owner, &reward.claim)?;
        let (x, y, floor) = reward.position;
        let position = Position { x, y, floor };
        if index == 0 {
            // Reach the hill but stop outside USE range. Neither chest requires
            // the other, so proximity is the actual missing requirement.
            walk_to(w.owner, w.admitted, position, 2).await?;
            super::annihilator_route_fixtures::refuse_distant_use(w.owner, w.admitted, &target)
                .await?;
            claims(w.h, w.admitted, &[], 0).await?;
            assert_progress(w.owner, w.h, w.admitted, &quest, false, &progress).await?;
        }
        if reward.claim == BASEMENT {
            // Approach the east house from inside, south of its down stair
            // (region-z07-x128-y124.b3). Walk through the basement to the chest.
            walk_to(w.owner, w.admitted, p(32870, 31928, 7), 0).await?;
            walk_to(w.owner, w.admitted, p(32870, 31928, 8), 0).await?;
        }
        walk_to(w.owner, w.admitted, position, 1).await?;
        use_expect(w.owner, w.admitted, &target, Committed).await?;
        claimed.push(reward.claim.as_str());
        claimed.sort_unstable();
        let complete = index + 1 == route.len();
        if complete {
            use_expect(w.owner, w.admitted, &target, NothingToUse).await?;
        }
        claims(w.h, w.admitted, &claimed, i64::try_from(claimed.len())?).await?;
        progress[index].1 = Some(1);
        assert_progress(w.owner, w.h, w.admitted, &quest, complete, &progress).await?;
        let state =
            w.h.root
                .read_character_quest_state(
                    w.owner.character,
                    w.admitted.item_fence.ok_or("quest fence")?.character_id,
                )
                .await
                .map_err(super::fixture::debug)?;
        eprintln!(
            "{} completed={complete} definition={:?} society_bag1={:?}",
            quest,
            state
                .states()
                .get("oteryn:quest.skull_of_ratha")
                .map(|s| s.completed),
            state
                .tracks()
                .get("oteryn:quest-progress/quest/u7_6/explorer_society/skull_of_ratha/bag1")
        );
        check_bag(w, reward).await?;
    }
    Ok(())
}

async fn check_bag(w: &Walk<'_, '_, '_, '_>, reward: &CatalogueChest) -> TestResult {
    let fence = w.admitted.item_fence.ok_or("item fence")?;
    let contents: Vec<(String, i64, String, i64)> = sqlx::query_as(
        "SELECT bag.definition_production_key, bag.quantity::bigint,
                child.definition_production_key, child.quantity::bigint
           FROM game_reward_claims c
           JOIN game_reward_claim_mint_receipts r ON r.transaction_id = c.claimed_transaction_id
           JOIN game_item_instances bag ON bag.item_instance_id = r.item_instance_id
           JOIN game_item_nested_entries e ON e.parent_item_instance_id = bag.item_instance_id
           JOIN game_item_instances child ON child.item_instance_id = e.item_instance_id
          WHERE c.character_id = encode($1,'hex')::uuid AND c.claim_production_key = $2
          ORDER BY child.definition_production_key, child.quantity",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(&reward.claim)
    .fetch_all(&w.h.pool)
    .await?;
    let mut expected: Vec<_> = reward
        .contents
        .iter()
        .map(|(key, count, _)| {
            (
                reward.root.as_str(),
                i64::from(reward.quantity),
                key.as_str(),
                *count,
            )
        })
        .collect();
    expected.sort_unstable();
    assert!(!expected.is_empty());
    assert!(
        contents
            .iter()
            .map(|(bag, n, item, m)| (bag.as_str(), *n, item.as_str(), *m))
            .eq(expected),
        "{contents:?}"
    );
    Ok(())
}
