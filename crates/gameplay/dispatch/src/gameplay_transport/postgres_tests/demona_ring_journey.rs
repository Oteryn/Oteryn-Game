//! The Demona expertise door, the stairs to the ring room, and both native claims.

use super::explorer_brooch_journey_fixtures::{
    RewardRow, Route, assert_at, assert_progress, cell, chest, claims, hidden_log, relog, rewards,
    run, use_expect, walk_to,
};
use super::questpc6_fibula_route_fixtures::level;
use super::questpc8_authored_programmes_fixtures::object_target;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Locked, NothingToUse};

const QUEST: &str = "oteryn:quest.demona_ring_quest";
const START: TilePos = cell(32482, 31722, 15);
const GATE: TilePos = cell(32483, 31722, 15);
const LANDINGS: [TilePos; 3] = [
    cell(32500, 31676, 14),
    cell(32508, 31655, 15),
    cell(32504, 31576, 14),
];
const APPROACHES: [TilePos; 2] = [cell(32504, 31595, 14), cell(32515, 31595, 14)];
const CLAIMS: [&str; 2] = [
    "oteryn:reward-claim.kv.demonaring1",
    "oteryn:reward-claim.kv.demonaring2",
];
const TRACKS: [&str; 2] = [
    "oteryn:quest-progress/kv/demonaring1/claimed",
    "oteryn:quest-progress/kv/demonaring2/claimed",
];
const ITEMS: [&str; 2] = ["oteryn:item.tibia.i3049", "oteryn:item.tibia.i3051"];

#[test]
fn demona_ring_from_demona_gate_through_both_ring_chests() -> TestResult {
    run(
        "demona-ring-journey",
        Route {
            quest: QUEST,
            start: START,
            spawn: None,
        },
        play,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut player: AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    assert_state(owner, h, &mut player, index, 0).await?;
    let required = required_level()?;
    level(
        owner,
        &mut player,
        required.checked_sub(1).ok_or("Demona level gate")?,
    )
    .await?;
    let gate = object_target(owner, GATE, 1)?;
    use_expect(owner, &mut player, &gate, Locked).await?;
    assert_at(owner, &player, START).await?;
    assert_state(owner, h, &mut player, index, 0).await?;
    level(owner, &mut player, required).await?;
    let gate = object_target(owner, GATE, 1)?;
    use_expect(owner, &mut player, &gate, Committed).await?;
    assert_at(owner, &player, GATE).await?;
    assert_state(owner, h, &mut player, index, 0).await?;

    for landing in LANDINGS {
        walk_to(owner, &mut player, landing).await?;
        assert_state(owner, h, &mut player, index, 0).await?;
    }
    let mut inventory = Vec::new();
    for (offset, (approach, claim)) in APPROACHES.into_iter().zip(CLAIMS).enumerate() {
        walk_to(owner, &mut player, approach).await?;
        let target = chest(owner, claim)?;
        use_expect(owner, &mut player, &target, Committed).await?;
        let after = assert_state(owner, h, &mut player, index, offset + 1).await?;
        assert_eq!(&after[..offset], inventory.as_slice());
        inventory = after;
        let target = chest(owner, claim)?;
        use_expect(owner, &mut player, &target, NothingToUse).await?;
        assert_eq!(
            assert_state(owner, h, &mut player, index, offset + 1).await?,
            inventory
        );
    }

    let mut player = relog(owner, h, player, APPROACHES[1]).await?;
    assert_eq!(
        assert_state(owner, h, &mut player, index, CLAIMS.len()).await?,
        inventory
    );
    for (approach, claim) in APPROACHES.into_iter().zip(CLAIMS) {
        walk_to(owner, &mut player, approach).await?;
        let target = chest(owner, claim)?;
        use_expect(owner, &mut player, &target, NothingToUse).await?;
        assert_eq!(
            assert_state(owner, h, &mut player, index, CLAIMS.len()).await?,
            inventory
        );
    }
    Ok(())
}

fn required_level() -> TestResult<u32> {
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json",
    )))?;
    let row = shard["records"]
        .as_array()
        .ok_or("Demona definition shard")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == QUEST)
        .ok_or("Demona definition")?;
    assert_eq!(row["shown_in_quest_log"], false);
    assert_eq!(row["requirements"]["premium"], false);
    let declared_claims: Vec<_> = row["claims"]
        .as_array()
        .ok_or("Demona claims")?
        .iter()
        .map(|claim| claim["key"].as_str())
        .collect();
    assert_eq!(declared_claims, CLAIMS.map(Some));
    Ok(row["requirements"]["min_level"]
        .as_u64()
        .ok_or("Demona minimum level")?
        .try_into()?)
}

async fn assert_state(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    player: &mut AdmittedSession,
    index: Option<usize>,
    count: usize,
) -> TestResult<Vec<RewardRow>> {
    hidden_log(owner, player, index).await?;
    assert_progress(
        owner,
        h,
        player,
        QUEST,
        count == CLAIMS.len(),
        &[
            (TRACKS[0], (count > 0).then_some(1)),
            (TRACKS[1], (count > 1).then_some(1)),
        ],
    )
    .await?;
    claims(h, player, &CLAIMS[..count], count.try_into()?).await?;
    let inventory = rewards(h, player).await?;
    let actual: Vec<_> = inventory
        .iter()
        .map(|(claim, item, quantity, key, _)| (claim.as_str(), item.as_str(), *quantity, *key))
        .collect();
    let expected: Vec<_> = CLAIMS[..count]
        .iter()
        .copied()
        .zip(ITEMS)
        .map(|(claim, item)| (claim, item, 1, None))
        .collect();
    assert_eq!(actual, expected);
    Ok(inventory)
}
