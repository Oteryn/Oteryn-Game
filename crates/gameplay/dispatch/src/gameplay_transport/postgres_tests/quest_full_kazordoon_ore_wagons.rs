//! Ticketless city refusal, a free Lost Cavern ride, then a weekly stamp and the first paid ride.
use super::TestResult;
use super::classic_quests_fixtures::install;
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::qd_world_fixtures::select_talk_capabilities;

use super::quest_world_callbacks_fixtures::{wire, wire_npc_commands};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_progression::achievement_catalogue::{SHARDS, parse_shards};
use oteryn_gameplay_quests::quest::reward_callbacks::{self, StateCondition};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, embedded_callbacks};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
    decode_npc_intent_result, encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_intent,
};
use std::time::Instant;

fn wagon(key: &str) -> TestResult<&'static Callback> {
    embedded_callbacks()?
        .iter()
        .find(|row| row.key == key)
        .ok_or_else(|| format!("missing wagon {key}").into())
}

fn tile(p: Position) -> TilePos {
    cell(p.x, p.y, p.floor)
}

async fn use_wagon(
    j: &mut Journey<'_, '_, '_>,
    row: &Callback,
    expected: UseDisposition,
    house: bool,
) -> TestResult {
    let at = row.selector.position.ok_or("wagon location")?;
    let ordinal = u8::try_from(row.selector.ordinal.ok_or("wagon ordinal")?)?;
    let source = j
        .world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("wagon tile")?;
    let appearance = row.selector.appearance.ok_or("wagon appearance")?;
    assert_eq!(source.appearance(ordinal), Some(appearance), "{}", row.key);
    assert_eq!(j.world.facts().house_tile(tile(at)), house);
    let target = j.target(tile(at), ordinal)?;
    let command = j.admitted.continuity.next_command_id;
    j.use_at(tile(at), ordinal, expected).await?;
    // Replaying a command must not double count a ride.
    let payload = encode_use_intent(&target).map_err(debug)?;
    let reply = wire(
        &j.owner,
        &mut j.admitted,
        command,
        COMMAND_TYPE_USE_INTENT,
        payload,
    )
    .await?;
    assert_eq!(decode_use_result(&reply).map_err(debug)?, expected);
    Ok(())
}

#[test]
fn kazordoon_ore_wagons_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let name = "kazordoon_ore_wagons";
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, move || {
        let paid = wagon("oteryn:quest-callback/travel/ore-wagon-50138")?;
        let start = tile(
            wagon("oteryn:quest-callback/travel/ore-wagon-50230")?
                .teleport
                .ok_or("north approach")?,
        );
        let enter = wagon("oteryn:quest-callback/travel/ore-wagon-50245")?;
        let leave = wagon("oteryn:quest-callback/travel/ore-wagon-50246")?;
        let outside = leave.teleport.ok_or("surface")?;
        let inside = enter.teleport.ok_or("cavern")?;
        let guard = enter
            .effects
            .achievement_at
            .as_ref()
            .ok_or("ride threshold")?;
        let [reward] = enter.achievements.as_slice() else {
            return Err("one achievement".into());
        };
        let [ticket] = paid.state_ops.as_slice() else {
            return Err("ticket guard".into());
        };
        assert_eq!(
            ticket.from,
            StateCondition::ElapsedLessThan {
                seconds: 7 * 24 * 60 * 60
            }
        );
        assert_eq!(paid.quest, enter.quest);
        assert_eq!(leave.quest, enter.quest);
        assert_eq!(reward, "oteryn:achievement/rollercoaster");
        let catalogue = parse_shards(&SHARDS).map_err(debug)?;
        let achievement = catalogue
            .get(reward)
            .ok_or("Rollercoaster catalogue entry")?;
        assert_eq!(achievement.points, 1);
        assert!(!achievement.retired);
        assert_eq!(guard.minimum, 100);
        assert_eq!(guard.minimum, guard.maximum);
        let route = Route {
            name,
            quest: &paid.quest,
            claim: reward,
            reward: (reward, i64::from(achievement.points)),
            // The compiler loads the entire region, including the north station.
            // Check the cavern corridor here and each used placement in use_wagon.
            bounds: [tile(inside), tile(outside)],
            start,
            ground_loot: &[],
            level: None,
            // Five platinum coins cover two purchases, so funds cannot explain a refusal.
            tools: &[("oteryn:item.tibia.i3035", 5)],
        };
        run_journey(route, async move |j| {
            use_wagon(j, paid, UseDisposition::Rejected, false).await?;
            j.assert_at(start).await?;
            // Only the approach from the northern station to Lost Cavern is prepared.
            relocate(&j.owner, &j.admitted, outside).await?;
            assert!(enter.state_ops.is_empty());
            j.assert_at(tile(outside)).await?;
            // Crystal ore_wagons.lua exempts Lost Cavern from tickets. The wagon
            // transports its user without changing the house tile.
            use_wagon(j, enter, UseDisposition::Committed, true).await?;
            j.assert_at(tile(inside)).await?;
            let (tickets, rides, grants, requests): (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT
                   (SELECT count(*) FROM game_character_quest_tracks WHERE track_key=$1),
                   (SELECT value FROM game_character_quest_tracks WHERE track_key=$2),
                   (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$3),
                   (SELECT count(*) FROM game_account_achievement_grant_requests
                     WHERE achievement_key=$3)",
            )
            .bind(&ticket.track)
            .bind(&guard.track)
            .bind(reward)
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!((tickets, rides, grants, requests), (0, 1, 0, 0));
            let sale = reward_callbacks::load()?
                .into_iter()
                .find(|row| row.quest == paid.quest && row.npc == "oteryn:npc.dukosch")
                .ok_or("Dukosch wagon stamp")?;
            select_talk_capabilities(&j.owner, &mut j.admitted, &[CAPABILITY_NPC_SERVICE_V1])?;
            relocate(
                &j.owner,
                &j.admitted,
                Position {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .await?;
            let [seller] = install(&j.owner, &j.admitted, [&sale.npc]).await?;
            // Ask again while the ticket is active. The fee ledger must show one sale.
            let first = j.admitted.continuity.next_command_id;
            let mut commands = Vec::new();
            for text in ["hi", "ticket", "yes", "ticket", "yes"] {
                let payload = encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: seller,
                    text: text.into(),
                })
                .map_err(debug)?;
                commands.push((
                    first + u64::try_from(commands.len())?,
                    COMMAND_TYPE_NPC_TALK_INTENT,
                    payload,
                ));
            }
            let answers = wire_npc_commands(&mut j.owner, &mut j.admitted, commands).await?;
            assert_eq!(answers.len(), 5);
            for reply in &answers[..3] {
                assert_eq!(
                    decode_npc_intent_result(reply).map_err(debug)?,
                    NpcIntentDisposition::Ok
                );
            }
            let harness = j.h;
            let pool = &harness.pool;
            let stamp = async || -> TestResult<i64> {
                Ok(sqlx::query_scalar(
                    "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
                )
                .bind(&ticket.track)
                .fetch_one(pool)
                .await?)
            };
            let purchased = stamp().await?;
            assert!(purchased > 0);
            use_wagon(j, paid, UseDisposition::Committed, false).await?;
            j.assert_at(tile(paid.teleport.ok_or("paid destination")?))
                .await?;
            assert_eq!(stamp().await?, purchased);
            let (rides, fees, gold): (i64, i64, i64) = sqlx::query_as(
                "SELECT value, (SELECT count(*) FROM game_item_fee_burns),
                 (SELECT sum(fee_gold_units)::bigint FROM game_item_fee_burns)
                 FROM game_character_quest_tracks WHERE track_key=$1",
            )
            .bind(&guard.track)
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!((rides, fees, gold), (2, 1, 250));
            eprintln!(
                "POSTGRES_WAGONS_SLICE city refused, one free ride, one stamp, one paid ride including replay"
            );
            Ok(())
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?}",
        started.elapsed()
    );
    Ok(())
}
