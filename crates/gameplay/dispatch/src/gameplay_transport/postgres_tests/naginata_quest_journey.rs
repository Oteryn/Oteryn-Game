use super::TestResult;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};
use std::time::Duration;

const MINIMUM_LEVEL: u32 = 40;
const ROCK: TilePos = cell(32356, 32074, -10);
const GATE: TilePos = cell(32353, 32073, -11);
const CHEST: TilePos = cell(32346, 32063, -12);
const PICK: &str = "oteryn:item.tibia.i3456";
const ROPE: &str = "oteryn:item.tibia.i3003";

#[test]
fn naginata_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("naginata-quest", || {
        run_journey(
            Route {
                name: "naginata_quest",
                quest: "oteryn:quest.naginata_quest",
                claim: "oteryn:reward-claim.kv.naginata",
                reward: ("oteryn:item.tibia.i3314", 1),
                bounds: [cell(32344, 32062, -12), cell(32358, 32076, -10)],
                start: cell(32355, 32073, -10),
                ground_loot: &[],
                level: Some(MINIMUM_LEVEL),
                tools: &[(PICK, 1), (ROPE, 1)],
            },
            play,
        )
    })
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let actor = j.admitted.runtime_actor.ok_or("admitted actor")?;
    let health = async |j: &Journey<'_, '_, '_>| {
        let runtime = j.owner.runtime.lock().await;
        let states = j.owner.states.spell_states.lock().await;
        states
            .get(&runtime, actor, j.admitted.game_session_id)
            .map(|state| state.vitals().health)
            .ok_or("live pick health")
    };

    j.walk(&[South]).await?;
    j.assert_at(cell(32355, 32074, -10)).await?;
    assert!(!j.world.enterable(ROCK));
    let mut before = health(j).await?;
    for revision in 1..=6 {
        use_tool(j, PICK, ROCK, 1).await?;
        let after = health(j).await?;
        assert!((31..=39).contains(&(before - after)));
        before = after;
        assert_eq!(j.target(ROCK, 1)?.expected_revision, revision);
        assert_eq!(j.world.enterable(ROCK), revision == 6);
    }
    j.checkpoint(false).await?;
    j.walk(&[East]).await?;
    let rope_spot = cell(32356, 32074, -11);
    j.assert_at(rope_spot).await?;
    j.checkpoint(false).await?;

    use_tool(j, ROPE, rope_spot, 0).await?;
    j.assert_at(cell(32356, 32075, -10)).await?;
    j.walk(&[North, West, West, North]).await?;
    j.assert_at(cell(32354, 32073, -11)).await?;
    let gate = crate::map::view::placement_key(GATE, 1).ok_or("level door placement")?;
    assert_eq!(
        j.world.facts().doors().opening_requirement(gate),
        Some(crate::map::door::DoorEntryRequirement::Level(MINIMUM_LEVEL))
    );
    assert!(!j.world.enterable(GATE));
    j.use_at(GATE, 1, UseDisposition::Committed).await?;
    j.assert_at(GATE).await?;
    j.checkpoint(false).await?;

    j.walk(&[West, West, West, South]).await?;
    j.assert_at(cell(32350, 32074, -12)).await?;
    j.checkpoint(false).await?;
    j.walk(&[North; 4]).await?;
    j.walk(&[West; 3]).await?;
    j.walk(&[North; 6]).await?;
    let approach = cell(32347, 32064, -12);
    j.assert_at(approach).await?;
    j.use_at(CHEST, 1, UseDisposition::Committed).await?;
    j.checkpoint(true).await?;

    j.reconnect().await?;
    j.assert_at(approach).await?;
    j.checkpoint(true).await?;
    j.use_at(CHEST, 1, UseDisposition::NothingToUse).await?;
    j.checkpoint(true).await
}

async fn use_tool(j: &mut Journey<'_, '_, '_>, key: &str, at: TilePos, ordinal: u8) -> TestResult {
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
        use_with_map_item: Some(MapUseTarget::Object(j.target(at, ordinal)?)),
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
    assert_eq!(result, UseDisposition::Committed, "{key} at {at:?}");
    j.admitted = admitted;
    Ok(())
}
