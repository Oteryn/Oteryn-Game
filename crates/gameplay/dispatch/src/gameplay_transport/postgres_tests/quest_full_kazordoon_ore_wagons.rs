//! Slice through both blocked starts. No NPC grants the city stamp, and the
//! native house guard excludes the Lost Cavern entrance from quest USE.
use super::TestResult;
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_world_callbacks_fixtures::wire;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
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
    // Replaying the refused command must not create a ride or achievement.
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
            tools: &[],
        };
        run_journey(route, async move |j| {
            use_wagon(j, paid, UseDisposition::Rejected, false).await?;
            j.assert_at(start).await?;
            // Only the approach from the northern station to Lost Cavern is prepared.
            relocate(&j.owner, &j.admitted, outside).await?;
            assert!(enter.state_ops.is_empty());
            // quest_callback_matches rejects house tiles before checking the selector.
            use_wagon(j, enter, UseDisposition::NothingToUse, true).await?;
            j.assert_at(tile(outside)).await?;
            let (tracks, grants, requests): (i64, i64, i64) = sqlx::query_as(
                "SELECT
                   (SELECT count(*) FROM game_character_quest_tracks WHERE track_key IN ($1,$2)),
                   (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$3),
                   (SELECT count(*) FROM game_account_achievement_grant_requests
                     WHERE achievement_key=$3)",
            )
            .bind(&ticket.track)
            .bind(&guard.track)
            .bind(reward)
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!((tracks, grants, requests), (0, 0, 0));
            eprintln!(
                "POSTGRES_WAGONS_SLICE city and house refused, replays inert, no credit or achievement"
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
