//! One free-account walker. The shared rental is optional. The separate personal
//! pasture has no live taming transition yet (world_change_journals::parse).
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use super::{TestResult, fixture::debug, quest_world_callbacks_fixtures as callbacks};
use oteryn_gameplay_quests::quest::{
    authored_bindings::{
        HORSE_RENTAL_CALLBACKS, HORSE_RENTAL_MOUNTS, HORSE_RENTAL_TRACK, HORSE_STATION_QUEST,
    },
    reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};
use std::time::Instant;

const ENTRY: &str = "m01b/horse-station-world-change/s1/entry";

fn pasture() -> TestResult<(Position, String, String)> {
    let journals: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/world-change-journals.json"
    )))?;
    let program = journals["programs"]
        .as_array()
        .ok_or("programs")?
        .iter()
        .find(|p| p["quest"] == HORSE_STATION_QUEST)
        .ok_or("station journal")?;
    Ok((
        serde_json::from_value(program["world_callbacks"][0]["selector"]["position"].clone())?,
        serde_json::from_value(program["taming"]["item"].clone())?,
        serde_json::from_value(program["phase_track"].clone())?,
    ))
}

#[test]
fn pasture_rental_and_taming_boundary() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let station = callbacks::callback(ENTRY)?
        .selector
        .position
        .ok_or("station")?;
    let (field, _, _) = pasture()?;
    let place = Place {
        from: tile(station.x - 1, field.y - 1, field.floor),
        to: tile(field.x + 1, station.y + 2, station.floor),
        start: tile(station.x, station.y - 1, station.floor),
    };
    walk("horse-station-journey", place, |player| {
        Box::pin(play(player))
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED pasture_rental_and_taming_boundary duration={:?}",
        start.elapsed()
    );
    eprintln!("Horse Station PostgreSQL assertions reached on the same character");
    Ok(())
}

async fn play(player: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let entry = callbacks::callback(ENTRY)?;
    assert_eq!(entry.quest, HORSE_STATION_QUEST);
    assert_eq!(entry.storage.len(), 2);
    for change in &entry.storage {
        assert_eq!(player.track(&change.track).await?, None);
    }
    player.step(South).await?;
    for change in &entry.storage {
        assert_eq!(player.track(&change.track).await?, Some(change.set));
    }
    player.step(North).await?;
    player.step(South).await?;
    let visits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&entry.key)
    .fetch_one(&player.h.pool)
    .await?;
    assert_eq!(visits, 1);

    // Prepare the server-save epoch and Palomino. The fixture tries without
    // money, supplies the exact fee in platinum, pays once and retries.
    super::horse_station_rental_fixtures::exercise(player.owner, player.admitted, player.h).await?;
    let rental = reward_callbacks::load()?
        .into_iter()
        .find(|r| r.key == HORSE_RENTAL_CALLBACKS[1])
        .ok_or("station rental")?;
    let achievement = rental.achievement.ok_or("rental achievement")?;
    let awards: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(achievement)
    .fetch_one(&player.h.pool)
    .await?;
    assert_eq!(awards, 1);
    let fence = super::quest_collect_owed_fixtures::gameplay_fence(
        player.owner,
        player.admitted.game_session_id,
    )
    .await?;
    let clock = "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint";
    let before: i64 = sqlx::query_scalar(clock).fetch_one(&player.h.pool).await?;
    let (variant, remaining) = player
        .h
        .root
        .station_horse_rental(player.owner.character, player.owner.holder, fence)
        .await
        .map_err(debug)?
        .ok_or("live rental")?;
    assert!(HORSE_RENTAL_MOUNTS.get(usize::from(variant)).is_some());
    let [stamp] = rental.state_ops.as_slice() else {
        return Err("rental stamp".into());
    };
    assert_eq!(stamp.track, HORSE_RENTAL_TRACK);
    let reward_callbacks::StateCondition::ElapsedAtLeast { seconds } = stamp.from else {
        return Err("lease duration".into());
    };
    let after: i64 = sqlx::query_scalar(clock).fetch_one(&player.h.pool).await?;
    let started = player
        .track(&stamp.track)
        .await?
        .ok_or("rental timestamp")?;
    let expires = started + i64::from(seconds);
    assert!(remaining > 0);
    assert!((before..=after).contains(&(expires - i64::try_from(remaining)?)));

    // Bring one externally acquired Sugar Oat and walk onto the authored trigger.
    let (field, oat, phase) = pasture()?;
    callbacks::input_item(
        player.owner,
        fence.item_fence(),
        &Offering {
            position: field,
            item: oat,
            count: 1,
        },
        702,
        true,
    )
    .await?;
    player
        .stand(tile(field.x, field.y - 1, field.floor))
        .await?;
    player.step(South).await?;
    assert!(player.is_at(tile(field.x, field.y, field.floor)).await?);
    assert_eq!(player.track(&phase).await?, None);
    let completed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)")
        .bind(HORSE_STATION_QUEST).fetch_one(&player.h.pool).await?;
    assert!(!completed, "a lease and a visit cannot count as taming");
    eprintln!("Horse Station PostgreSQL assertions reached on the same character");
    Ok(())
}
