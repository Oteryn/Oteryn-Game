//! Fandom's hat-first route. Prepare Premium, the tile beside Irmana and carried
//! crystal coins. All orders and payments go through NPC talk.
use super::fixture::Harness;
use super::qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities};
use super::qengine_rewards_fixtures::wire_conversation;
use super::qengine_voucher_stories_fixtures::mask;
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::domain::currency::Coin;
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{RewardCallback, offered_for},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

const NPC: &str = "oteryn:npc.irmana";

fn irmana() -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(NPC)?.ok_or("Venore placement")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("Irmana coordinate");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

#[test]
fn nobleman_hat_first_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    const NAME: &str = "nobleman_hat_first_full_journey";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let at = irmana()?;
            quest_npc_scenario(
                Position { x: at.x + 1, ..at },
                None,
                true,
                16,
                |owner, admitted, h| Box::pin(play(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    select_outfit_capabilities(owner, admitted)?;
    let rows = offered_for(owner.quest_catalogue.as_ref().ok_or("quest catalogue")?)?;
    let find = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l4-nobleman-{suffix}");
        rows.iter()
            .find(|row| row.key == key && row.npc == NPC)
            .ok_or("Irmana callback")
    };
    let hat = find("second-start")?;
    let collect_hat = find("second-hat-first-complete")?;
    let dress = find("first-start")?;
    let collect_dress = find("first-hat-first-complete")?;
    let at = irmana()?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [NPC], [at]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(super::fixture::debug)?
        .ok_or("quest fence")?;
    let check = |stage| verify(h, [hat, dress], stage);
    check(0).await?;
    let order_hat = vec![
        "hi",
        "addons",
        "yes",
        "top hat",
        "yes",
        "yes",
        "paying 150000 at once",
    ];
    assert_eq!(
        wire_conversation(owner, admitted, npc, hat, false, order_hat)
            .await?
            .0,
        NpcIntentDisposition::Ok
    );
    check(1).await?;
    // No cash yet. A refused pickup must leave the order pending.
    let pickup = || vec!["hi", "addon", "yes"];
    assert_eq!(
        wire_conversation(owner, admitted, npc, collect_hat, false, pickup())
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    check(1).await?;
    let fee = collect_hat.fee.as_ref().ok_or("hat fee")?.gold;
    assert_eq!(fee, 150_000);
    assert_eq!(collect_dress.fee.as_ref().ok_or("dress fee")?.gold, fee);
    let coins = u16::try_from(fee / Coin::Crystal.worth())?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: at,
            item: Coin::Crystal.production_key().into(),
            count: 3 * coins,
        },
        1,
        true,
    )
    .await?;
    let dress_pickup = || vec!["hi", "accessory", "yes"];
    for (row, words, stage, addons, remaining) in [
        (collect_hat, pickup(), 2, 2, 2),
        (
            dress,
            vec!["hello", "addon", "yes", "dress", "yes", "yes", "150000"],
            3,
            2,
            2,
        ),
        (collect_dress, dress_pickup(), 4, 3, 1),
    ] {
        let result = wire_conversation(owner, admitted, npc, row, row.outfit.is_some(), words)
            .await?
            .0;
        assert_eq!(result, NpcIntentDisposition::Ok, "{}", row.key);
        check(stage).await?;
        mask(owner, admitted, "oteryn:outfit.nobleman", addons).await?;
        assert_eq!(
            quantity(h, Coin::Crystal.production_key()).await?,
            i64::from(coins) * remaining
        );
    }
    // Enough money remains to pay again, but both orders are complete.
    assert_eq!(
        wire_conversation(owner, admitted, npc, collect_dress, false, dress_pickup())
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    check(4).await?;
    assert_eq!(
        quantity(h, Coin::Crystal.production_key()).await?,
        i64::from(coins)
    );
    mask(owner, admitted, "oteryn:outfit.nobleman", 3).await
}

async fn verify(h: &Harness, orders: [&RewardCallback; 2], stage: usize) -> TestResult {
    let expected = [
        [None, None],
        [Some(1), None],
        [Some(2), None],
        [Some(2), Some(1)],
        [Some(2), Some(2)],
    ];
    for (order, value) in orders.iter().zip(expected[stage]) {
        let track = order
            .storage
            .iter()
            .find(|s| !s.preserve)
            .ok_or("order track")?;
        let actual: Option<i64> = sqlx::query_scalar(
            "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
        )
        .bind(&order.quest)
        .bind(&track.track)
        .fetch_optional(&h.pool)
        .await?;
        assert_eq!(actual, value, "{} at {stage}", track.track);
    }
    let fees: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(fee_gold_units),0)::bigint,
                coalesce(sum(bank_debit_gold_units),0)::bigint
         FROM game_item_fee_burns WHERE cause_kind=18",
    )
    .fetch_one(&h.pool)
    .await?;
    let payments = i64::try_from(stage / 2)?;
    assert_eq!(fees, (payments, 150_000 * payments, 0));
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests
         WHERE achievement_key='oteryn:achievement/aristocrat'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, i64::from(stage == 4));
    Ok(())
}
