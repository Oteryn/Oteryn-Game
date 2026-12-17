use super::explorer_brooch_journey_fixtures::{
    Route, assert_at, assert_progress, cell, chest, claims, hidden_log, relog, rewards, run,
    step_expect, use_expect, use_key, walk_to,
};
use super::questpc8_authored_programmes_fixtures::object_target;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse};
use oteryn_protocol_oteryn::world_spatial::{
    StepDirection::{North, South, West},
    StepDisposition::{Blocked, Moved},
};

const QUEST: &str = "oteryn:quest.fanfare_quest";
const KEY: &str = "oteryn:reward-claim.quest.key.id3520";
const FANFARE: &str = "oteryn:reward-claim.kv.fanfare";
const KEY_ITEM: &str = "oteryn:item.tibia.i2973";
const FANFARE_ITEM: &str = "oteryn:item.tibia.i2955";
const ROUTE: &str = "oteryn:quest-progress/m01c-fanfare-route";
const REWARD: &str = "oteryn:quest-progress/kv/fanfare/claimed";

#[test]
fn fanfare_runs_from_the_carlin_key_through_the_crypt_to_the_reward() -> TestResult {
    run(
        "fanfare-journey",
        Route {
            quest: QUEST,
            start: cell(32375, 31811, 7),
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
    let key_box = chest(owner, KEY)?;
    let final_chest = chest(owner, FANFARE)?;
    let boat_building = object_target(owner, cell(32375, 31810, 7), 1)?;
    let crypt_entrance = object_target(owner, cell(32408, 31785, 7), 1)?;
    hidden_log(owner, &mut player, index).await?;
    assert_progress(
        owner,
        h,
        &player,
        QUEST,
        false,
        &[(ROUTE, None), (REWARD, None)],
    )
    .await?;
    claims(h, &player, &[], 0).await?;
    assert!(rewards(h, &player).await?.is_empty());

    step_expect(owner, &mut player, North, Blocked).await?;
    use_expect(owner, &mut player, &boat_building, Committed).await?;
    step_expect(owner, &mut player, North, Moved).await?;
    assert_at(owner, &player, cell(32375, 31810, 7)).await?;
    walk_to(owner, &mut player, cell(32375, 31803, 7)).await?;
    use_expect(owner, &mut player, &key_box, Committed).await?;
    use_expect(owner, &mut player, &key_box, NothingToUse).await?;
    hidden_log(owner, &mut player, index).await?;
    assert_progress(
        owner,
        h,
        &player,
        QUEST,
        false,
        &[(ROUTE, Some(1)), (REWARD, None)],
    )
    .await?;
    claims(h, &player, &[KEY], 0).await?;
    let key = rewards(h, &player).await?;
    let [(claim, item, quantity, number, _)] = key.as_slice() else {
        return Err("expected exactly one carried Carlin key".into());
    };
    assert_eq!(
        (claim.as_str(), item.as_str(), *quantity, *number),
        (KEY, KEY_ITEM, 1, Some(3520))
    );

    // Leave the boat-side building, then enter the cemetery from the north.
    walk_to(owner, &mut player, cell(32408, 31784, 7)).await?;
    step_expect(owner, &mut player, South, Blocked).await?;
    use_expect(owner, &mut player, &crypt_entrance, Committed).await?;
    step_expect(owner, &mut player, South, Moved).await?;
    assert_at(owner, &player, cell(32408, 31785, 7)).await?;
    walk_to(owner, &mut player, cell(32404, 31789, 7)).await?;
    step_expect(owner, &mut player, South, Moved).await?;
    assert_at(owner, &player, cell(32404, 31791, 8)).await?;
    hidden_log(owner, &mut player, index).await?;
    assert_progress(
        owner,
        h,
        &player,
        QUEST,
        false,
        &[(ROUTE, Some(1)), (REWARD, None)],
    )
    .await?;

    walk_to(owner, &mut player, cell(32401, 31788, 8)).await?;
    step_expect(owner, &mut player, West, Blocked).await?;
    use_key(owner, &mut player, cell(32400, 31788, 8), KEY_ITEM).await?;
    step_expect(owner, &mut player, West, Moved).await?;
    assert_at(owner, &player, cell(32400, 31788, 8)).await?;
    walk_to(owner, &mut player, cell(32393, 31787, 8)).await?;
    step_expect(owner, &mut player, West, Moved).await?;
    assert_at(owner, &player, cell(32392, 31787, 9)).await?;
    hidden_log(owner, &mut player, index).await?;
    assert_progress(
        owner,
        h,
        &player,
        QUEST,
        false,
        &[(ROUTE, Some(1)), (REWARD, None)],
    )
    .await?;
    claims(h, &player, &[KEY], 0).await?;
    assert_eq!(rewards(h, &player).await?, key);

    let finish = cell(32390, 31770, 9);
    walk_to(owner, &mut player, finish).await?;
    use_expect(owner, &mut player, &final_chest, Committed).await?;
    let inventory = verify_finished(owner, h, &mut player, index).await?;
    assert_eq!(&inventory[1..], key.as_slice());

    use_expect(owner, &mut player, &final_chest, NothingToUse).await?;
    assert_eq!(
        verify_finished(owner, h, &mut player, index).await?,
        inventory
    );
    let mut player = relog(owner, h, player, finish).await?;
    assert_eq!(
        verify_finished(owner, h, &mut player, index).await?,
        inventory
    );
    use_expect(owner, &mut player, &final_chest, NothingToUse).await?;
    assert_eq!(
        verify_finished(owner, h, &mut player, index).await?,
        inventory
    );
    Ok(())
}

async fn verify_finished(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    player: &mut AdmittedSession,
    index: Option<usize>,
) -> TestResult<Vec<super::explorer_brooch_journey_fixtures::RewardRow>> {
    hidden_log(owner, player, index).await?;
    assert_progress(
        owner,
        h,
        player,
        QUEST,
        true,
        &[(ROUTE, Some(1)), (REWARD, Some(1))],
    )
    .await?;
    claims(h, player, &[FANFARE, KEY], 1).await?;
    let inventory = rewards(h, player).await?;
    let actual: Vec<_> = inventory
        .iter()
        .map(|(claim, item, count, key, _)| (claim.as_str(), item.as_str(), *count, *key))
        .collect();
    assert_eq!(
        actual,
        [
            (FANFARE, FANFARE_ITEM, 1, None),
            (KEY, KEY_ITEM, 1, Some(3520))
        ]
    );
    Ok(inventory)
}
