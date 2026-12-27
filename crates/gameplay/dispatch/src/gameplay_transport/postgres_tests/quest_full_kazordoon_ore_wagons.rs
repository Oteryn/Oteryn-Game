//! The city requires a stamp. The Lost Cavern entrance and return count without one.
use super::TestResult;
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_world_callbacks_fixtures::wire;
use crate::map::overlay::TilePos;
use oteryn_gameplay_progression::achievement_catalogue::{SHARDS, parse_shards};
use oteryn_gameplay_quests::quest::reward_callbacks::StateCondition;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, embedded_callbacks};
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
    replay: bool,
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
    let target = j.target(tile(at), ordinal)?;
    let command = j.admitted.continuity.next_command_id;
    j.use_at(tile(at), ordinal, expected).await?;
    if replay {
        // The wire returns the retained success. The ledger below must show no second ride or grant.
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
    }
    Ok(())
}

#[test]
fn kazordoon_ore_wagons_journey() -> TestResult {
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
            tools: &[],
        };
        run_journey(route, async move |j| {
            use_wagon(j, paid, UseDisposition::Rejected, false).await?;
            j.assert_at(start).await?;
            let untouched: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_tracks WHERE track_key IN ($1,$2)",
            )
            .bind(&ticket.track)
            .bind(&guard.track)
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!(untouched, 0);
            // Only the approach from the northern station to Lost Cavern is prepared.
            relocate(&j.owner, &j.admitted, outside).await?;
            for n in 1..=guard.minimum + 1 {
                let (row, destination) = if n % 2 == 1 {
                    (enter, inside)
                } else {
                    (leave, outside)
                };
                use_wagon(j, row, UseDisposition::Committed, n == guard.minimum).await?;
                j.assert_at(tile(destination)).await?;
                let (rides, grants, attempts): (i64, i64, i64) = sqlx::query_as(
                    "SELECT value,
                       (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$2),
                       (SELECT count(*) FROM game_account_achievement_grant_requests
                         WHERE achievement_key=$2)
                     FROM game_character_quest_tracks WHERE track_key=$1",
                )
                .bind(&guard.track)
                .bind(reward)
                .fetch_one(&j.h.pool)
                .await?;
                let earned = i64::from(n >= guard.minimum);
                assert_eq!((rides, grants, attempts), (n, earned, earned), "ride {n}");
            }
            eprintln!(
                "POSTGRES_WAGONS ticket refused, {} rides, one Rollercoaster grant",
                guard.minimum + 1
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
