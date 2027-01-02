//! The paid dialogue is playable independently of the unbound fake spider encounter.
use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::talk_outcome;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    authored_bindings::Bindings,
    loader::load_embedded_quest_state,
    world_callbacks::{Offering, Position},
};
use oteryn_gameplay_world_change::{daily::roll_calendar, rules::Catalogue};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};

#[test]
fn wyda_active_day_herb_exchange() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "wyda_active_day",
        256 << 20,
        || {
            super::full_world_support::world_scenario!(
                "wyda_active_day",
                |h,
                 _request,
                 seal,
                 authority,
                 world_id,
                 _native,
                 _world,
                 _cells,
                 _room,
                 _pin,
                 _deps,
                 actor,
                 session,
                 owner,
                 fence,
                 admitted| {
                    let result = exercise(&mut owner, &mut admitted, &h, fence).await;
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    h.cleanup().await?;
                    result
                }
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED wyda_active_day duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
        WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&h.pool)
    .await?)
}

async fn plans(h: &Harness, key: &str) -> TestResult<Vec<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT plan FROM game_quest_reward_sources WHERE transition_key=$1 ORDER BY cause_ordinal",
    )
    .bind(key)
    .fetch_all(&h.pool)
    .await?)
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    let bindings = Bindings::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/r4_d06_bored_mini_world_change.json"
    )))?;

    let find = |word: &str| {
        bindings
            .reward_callbacks()
            .find(|r| r.keywords.iter().any(|k| k == word))
            .ok_or("Wyda callback")
    };
    let opening = find("quest")?;
    let prompt = find("blood herb")?;
    let decline = find("no")?;
    let exchange = find("yes")?;
    let [herb] = exchange.take.as_slice() else {
        return Err("expected one herb cost".into());
    };
    let weighted = exchange
        .weighted_exchange
        .as_ref()
        .ok_or("weighted exchange")?;
    let gate = weighted.world_change.as_deref().ok_or("event gate")?;
    let [broom, teddy] = weighted.outcomes.as_slice() else {
        return Err("expected broom and teddy".into());
    };
    // Crystal 201189f8, data-global/npc/wyda.lua:104-116.
    assert_eq!(herb.item, "oteryn:item.tibia.i3734");
    assert_eq!(broom.give.item, "oteryn:item.tibia.i3454");
    assert_eq!(teddy.give.item, "oteryn:item.tibia.i12617");
    assert_eq!((broom.weight, teddy.weight), (70, 30));
    assert_eq!((herb.count, broom.give.count, teddy.give.count), (1, 1, 1));

    // Select an actual active January 1 reset using world_journey_day's calendar.
    let world = admitted.world_id;
    let calendar = Catalogue::embedded().map_err(debug)?;
    let rule = calendar
        .definitions()
        .iter()
        .find(|r| r.key == gate)
        .ok_or("Bored rule")?;
    let epoch = (1..1000)
        .find(|&e| {
            rule.selected(
                world.as_bytes(),
                e,
                1,
                1,
                &roll_calendar(world.as_bytes(), e, 1, 1),
            )
        })
        .ok_or("active reset")?;
    super::world_journey_day::publish(h, world, epoch).await?;
    assert!(h.root.world_change_active(world, gate).await?);
    owner.reset_epoch = epoch;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.admit_quest_session(admitted).await;
    let [wyda] = super::classic_quests_fixtures::install(owner, admitted, [&opening.npc]).await?;
    let say = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                     admitted: &mut AdmittedSession,
                     id,
                     word: &str| {
        let outcome = talk_outcome(owner, admitted, wyda, id, word).await?;
        assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{id} {word}");
        TestResult::Ok(outcome.conversation.ok_or("Wyda reply")?.lines)
    };
    say(owner, admitted, 1, "hi").await?;
    assert_eq!(say(owner, admitted, 2, "quest").await?, opening.reply);
    let progress = async || -> TestResult<(i64, i64, bool)> {
        Ok(sqlx::query_as("SELECT (SELECT value FROM game_character_quest_tracks WHERE track_key=$1),
            (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$2),
            EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$3 AND completed_character_revision IS NOT NULL)")
            .bind(&opening.storage[0].track).bind(&opening.key).bind(&opening.quest).fetch_one(&h.pool).await?)
    };
    assert_eq!(progress().await?, (1, 1, false));
    assert_eq!(say(owner, admitted, 3, "blood herb").await?, prompt.reply);
    assert_eq!(say(owner, admitted, 4, "no").await?, decline.reply);
    assert_eq!(say(owner, admitted, 5, "blood herb").await?, prompt.reply);
    assert_eq!(quantity(h, &herb.item).await?, 0);
    let missing = talk_outcome(owner, admitted, wyda, 6, "yes").await?;
    assert_eq!(missing.disposition, NpcIntentDisposition::Rejected);
    assert_eq!(
        missing.conversation.ok_or("missing herb reply")?.lines,
        exchange.failure_reply
    );
    assert!(plans(h, &exchange.key).await?.is_empty());
    assert_eq!(progress().await?, (1, 1, false));

    // Bring two externally acquired herbs so a second payment would be possible.
    let at =
        super::full_world_support::position(owner, admitted.runtime_actor.ok_or("actor")?).await?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence,
        &Offering {
            position: Position {
                x: at.x.try_into()?,
                y: at.y.try_into()?,
                floor: -i8::try_from(at.floor)?,
            },
            item: herb.item.clone(),
            count: 2 * herb.count,
        },
        6282,
        true,
    )
    .await?;
    assert_eq!(quantity(h, &herb.item).await?, 2);
    assert_eq!(say(owner, admitted, 7, "blood herb").await?, prompt.reply);
    let reply = say(owner, admitted, 8, "yes").await?;
    let committed = plans(h, &exchange.key).await?;
    let [plan] = committed.as_slice() else {
        return Err("expected one exchange".into());
    };
    let (paid, other) = match plan["weighted_outcome"]["draw"].as_i64() {
        Some(1..=70) => (broom, teddy),
        Some(71..=100) => (teddy, broom),
        _ => return Err("invalid draw".into()),
    };
    assert_eq!(plan["give"]["item"], paid.give.item);
    assert_eq!(plan["weighted_outcome"]["reply"], json!(paid.reply));
    assert_eq!(reply, paid.reply);
    let check_payment = async || -> TestResult {
        assert_eq!(quantity(h, &herb.item).await?, 1);
        assert_eq!(
            quantity(h, &paid.give.item).await?,
            i64::from(paid.give.count)
        );
        assert_eq!(quantity(h, &other.give.item).await?, 0);
        assert_eq!(plans(h, &exchange.key).await?, committed);
        assert_eq!(progress().await?, (1, 1, false));
        Ok(())
    };
    check_payment().await?;
    assert_eq!(say(owner, admitted, 9, "blood herb").await?, prompt.reply);
    let replay = talk_outcome(owner, admitted, wyda, 10, "yes").await?;
    assert_eq!(replay.disposition, NpcIntentDisposition::Rejected);
    check_payment().await
}
