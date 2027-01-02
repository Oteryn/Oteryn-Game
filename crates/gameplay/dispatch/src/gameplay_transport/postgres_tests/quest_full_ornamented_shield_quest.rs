//! Plains of Havoc slice. A trained druid carries bought tools and Destroy Field runes.
//! Fire covers the corpse. The switch opens the partner passage only while occupied.
use super::TestResult;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_catalogue_chests_fixtures::{CatalogueChest, assert_charges, cases_including};
use super::quest_full_six_rubies_quest::{RUNE, destroy_field, prepare_field_journey};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};
use std::time::{Duration, Instant};

const START: TilePos = cell(32775, 32267, -7);
const QUEST: &str = "oteryn:quest.ornamented_shield_quest";
const BODY: &str = "oteryn:reward-claim.quest.pre_u6_0.ornamented_shield.rewards.ornamented_shield";
const RED: &str = "oteryn:reward-claim.kv.ornamentedshield";
const SHOVEL: &str = "oteryn:item.tibia.i3457";
const PICK: &str = "oteryn:item.tibia.i3456";
const ROPE: &str = "oteryn:item.tibia.i3003";
// Retained surface pile at the Fandom mapper entrance and Crystal tile_pick.lua:10.
const ENTRANCE: TilePos = cell(32775, 32268, -7);
const DIG: TilePos = cell(32774, 32289, -10);

#[test]
fn ornamented_shield_route() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(QUEST, 256 << 20, || {
            run_journey(
                Route {
                    name: "ornamented_shield",
                    quest: QUEST,
                    claim: BODY,
                    reward: ("oteryn:item.tibia.i2853", 1),
                    bounds: [cell(32769, 32265, -11), cell(32782, 32302, -7)],
                    start: START,
                    ground_loot: &[],
                    // Fandom recommends level 70 for the round trip through the fire fields.
                    level: Some(70),
                    tools: &[(SHOVEL, 1), (PICK, 1), (ROPE, 1), (RUNE, 3)],
                },
                play,
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    prepare_field_journey(j, 70).await?;
    let facts = super::quest_journey_document_fixtures::Facts::load()?;
    assert!(facts.owns(QUEST, BODY) && facts.owns(QUEST, RED));
    let cases = cases_including(|key| matches!(key, BODY | RED))?;
    let chest = |key| {
        cases
            .iter()
            .find(|c| c.claim == key && c.servable)
            .ok_or("missing claim")
    };
    let body = chest(BODY)?;
    let red = chest(RED)?;
    let (x, y, floor) = body.position;
    let corpse = cell(x, y, floor);
    use_tool(j, SHOVEL, ENTRANCE, UseDisposition::Committed).await?;
    assert_eq!(j.target(ENTRANCE, 0)?.expected_revision, 1);
    j.walk(&[South]).await?;
    j.assert_at(cell(32775, 32268, -8)).await?;
    j.walk(&[South, West, West, West, West, West, South])
        .await?;
    j.assert_at(cell(32771, 32270, -9)).await?;
    j.walk(&[North, North, North, East, East, East, North])
        .await?;
    j.walk(&[East; 7]).await?;
    j.walk(&[South, South]).await?;
    j.assert_at(cell(32781, 32269, -10)).await?;
    j.walk(&[South; 11]).await?;
    j.walk(&[West; 4]).await?;
    j.walk(&[South; 8]).await?;
    j.walk(&[West; 3]).await?;
    j.assert_at(cell(32774, 32288, -10)).await?;
    use_tool(j, SHOVEL, DIG, UseDisposition::NothingToUse).await?;
    assert_eq!(j.target(DIG, 0)?.expected_revision, 0);
    j.checkpoint(false).await?;
    use_tool(j, PICK, DIG, UseDisposition::Committed).await?;
    assert_eq!(j.target(DIG, 0)?.expected_revision, 1);
    j.walk(&[South]).await?;
    j.assert_at(cell(32774, 32289, -11)).await?;
    j.walk(&[North; 6]).await?;
    j.walk(&[East; 4]).await?;
    j.assert_at(cell(x, y + 1, floor)).await?;
    j.checkpoint(false).await?;
    // A direct USE of the corpse must fail while the fire still covers it.
    let tile = j.world.base().tile(x, y, floor).ok_or("corpse tile")?;
    assert_eq!(tile.appearance(1), Some(body.appearance));
    assert_eq!(tile.appearance(2), Some(2123));
    j.use_at(corpse, 1, UseDisposition::NothingToUse).await?;
    j.checkpoint(false).await?;
    destroy_field(j, corpse, START).await?;
    j.expect_tools(&[(SHOVEL, 1), (PICK, 1), (ROPE, 1), (RUNE, 2)]);
    j.checkpoint(false).await?;
    j.use_at(corpse, 1, UseDisposition::Committed).await?;
    verify_bag(j, body).await?;
    j.use_at(corpse, 1, UseDisposition::NothingToUse).await?;
    verify_bag(j, body).await?;
    j.walk(&[West; 4]).await?;
    j.walk(&[South; 6]).await?;
    use_tool(
        j,
        ROPE,
        cell(DIG.x, DIG.y, floor),
        UseDisposition::Committed,
    )
    .await?;
    j.assert_at(cell(32774, 32290, -10)).await?;
    j.walk(&[South, West, West, West]).await?;
    // Crystal tile.lua:2267 and remove-create_item.lua:11: any player
    // standing on the switch removes 389, and leaving it puts 389 back.
    let barrier = cell(32771, 32297, -10);
    assert!(!j.world.enterable(barrier));
    j.walk(&[North; 9]).await?;
    j.walk(&[West]).await?;
    j.assert_at(cell(32770, 32282, -10)).await?;
    assert!(
        j.world.enterable(barrier),
        "the occupied switch opens the passage"
    );
    j.walk(&[East]).await?;
    j.walk(&[South; 14]).await?;
    j.assert_at(cell(32771, 32296, -10)).await?;
    assert!(!j.world.enterable(barrier));
    let (x, y, floor) = red.position;
    j.use_at(cell(x, y, floor), 1, UseDisposition::TooFar)
        .await?;
    verify_bag(j, body).await
}

async fn verify_bag(j: &mut Journey<'_, '_, '_>, body: &CatalogueChest) -> TestResult {
    j.checkpoint(true).await?;
    let root: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_reward_claim_mint_receipts
         WHERE claim_production_key=$1",
    )
    .bind(&body.claim)
    .fetch_one(&j.h.pool)
    .await?;
    let children: Vec<(String, i64, i32)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint, COALESCE(k.key_number,0)
         FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
         LEFT JOIN game_item_keys k USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1
         ORDER BY i.definition_production_key",
    )
    .bind(&root)
    .fetch_all(&j.h.pool)
    .await?;
    let mut expected = body.contents.clone();
    expected.sort_unstable();
    assert_eq!(children, expected);
    assert_charges(&j.h.pool, root.try_into().map_err(|_| "bag id")?, body).await
}

async fn use_tool(
    j: &mut Journey<'_, '_, '_>,
    key: &str,
    at: TilePos,
    expected: UseDisposition,
) -> TestResult {
    let tool = j
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", key, "definition-r1"))
        .ok_or("native quest tool")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(tool),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(j.target(at, 0)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    j.owner.clock_origin = j
        .owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("item use clock")?;
    let (admitted, result, _) = super::item_craft_fixtures::exchange(
        &j.owner,
        j.admitted,
        j.admitted.continuity.next_command_id,
        &payload,
        None,
    )
    .await?;
    assert_eq!(result, expected, "{key} at {at:?}");
    j.admitted = admitted;
    Ok(())
}
