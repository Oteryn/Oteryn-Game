//! The existing World-change owner coordinates quest participation and native raid
//! placement. Callers own the surrounding Character or World transaction.
use super::*;
use crate::domain::CharacterId;
use oteryn_gameplay_world_change::owner::timed_hatch::{Event, Nest};

struct Season {
    year: i32,
    epoch: String,
    now_ms: i64,
}

async fn season(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: Option<u64>,
    event: &Event,
    now_ms: i64,
) -> Result<Option<Season>, DurabilityError> {
    // Both the active committed reset and the current server-save date must
    // admit the same season. A delayed reset cannot extend or start a season.
    let row = sqlx::query(
        "SELECT dates.*, a.reset_epoch::text AS epoch
         FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
         CROSS JOIN LATERAL (
            SELECT extract(year FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int AS ey,
                   extract(month FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int AS em,
                   extract(day FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int AS ed,
                   extract(year FROM local.save_day)::int AS ny,
                   extract(month FROM local.save_day)::int AS nm,
                   extract(day FROM local.save_day)::int AS nd
            FROM (SELECT game_server_save_day(to_timestamp($3::double precision / 1000.0)) AS save_day) local
         ) dates
         WHERE a.world_id=encode($1,'hex')::uuid
           AND ($2::text IS NULL OR a.reset_epoch=$2::text::numeric)
           AND game_world_reset_map_epoch_current(a.world_id,a.reset_epoch)
           AND e.calendar='TIBIA_SERVER_SAVE_BERLIN_06'",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.map(|epoch| epoch.to_string()))
    .bind(now_ms)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let byte = |name| {
        u8::try_from(row.try_get::<i32, _>(name)?).map_err(|_| DurabilityError::InvalidStoredState)
    };
    let active = event.season(row.try_get("ey")?, (byte("em")?, byte("ed")?));
    let current = event.season(row.try_get("ny")?, (byte("nm")?, byte("nd")?));
    let epoch = row.try_get("epoch")?;
    Ok(active
        .filter(|year| Some(*year) == current)
        .map(|year| Season {
            year,
            epoch,
            now_ms,
        }))
}

fn to_ms(now_seconds: i64) -> Result<i64, DurabilityError> {
    now_seconds
        .checked_mul(1000)
        .ok_or(DurabilityError::InvalidStoredState)
}

pub(crate) async fn join(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    character: CharacterId,
    event: &Event,
    nest: &Nest,
    now_seconds: i64,
) -> Result<bool, DurabilityError> {
    let now_ms = to_ms(now_seconds)?;
    let Some(season) = season(tx, world, Some(epoch), event, now_ms).await? else {
        return Ok(false);
    };
    let ready = event
        .ready_at(season.now_ms)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let world = world.as_bytes().as_slice();
    sqlx::query(
        "INSERT INTO game_world_change_hatches(world_id,event_key,season,reset_epoch,raid_key,ready_at_ms)
         VALUES(encode($1,'hex')::uuid,$2,$3,$4::text::numeric,$5,$6) ON CONFLICT DO NOTHING",
    )
    .bind(world).bind(&event.key).bind(season.year).bind(&season.epoch).bind(&nest.raid).bind(ready)
    .execute(&mut **tx).await?;
    // Freeze enrolment at the original deadline so after-the-fact visits
    // cannot inherit a successful placement. Later joins never rearm it.
    let inserted = sqlx::query(
        "INSERT INTO game_world_change_hatch_participants
             (world_id,event_key,season,reset_epoch,raid_key,character_id)
         SELECT world_id,event_key,season,reset_epoch,raid_key,encode($6,'hex')::uuid
         FROM game_world_change_hatches
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND season=$3
           AND reset_epoch=$4::text::numeric AND raid_key=$5 AND ready_at_ms>$7 ON CONFLICT DO NOTHING",
    )
    .bind(world).bind(&event.key).bind(season.year).bind(&season.epoch).bind(&nest.raid)
    .bind(character.as_bytes().as_slice()).bind(season.now_ms)
    .execute(&mut **tx).await?;
    Ok(inserted.rows_affected() == 1)
}

/// Runs under the raid scheduler's World lock. A successful native placement
/// ends scheduling for this nest and retains the proof across daily resets.
pub(crate) async fn due(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    event: &Event,
    raid: &str,
    now_ms: i64,
) -> Result<Option<i32>, DurabilityError> {
    let Some(season) = season(tx, world, Some(epoch), event, now_ms).await? else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar(
        "SELECT season FROM game_world_change_hatches h
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND season=$3
           AND reset_epoch=$4::text::numeric AND raid_key=$5 AND ready_at_ms<=$6
           AND NOT EXISTS (SELECT 1 FROM game_world_raid_creature_placements p
                           WHERE p.firing_id=h.firing_id AND p.placed)
         FOR UPDATE OF h",
    )
    .bind(world.as_bytes().as_slice())
    .bind(&event.key)
    .bind(season.year)
    .bind(&season.epoch)
    .bind(raid)
    .bind(season.now_ms)
    .fetch_optional(&mut **tx)
    .await?)
}

pub(crate) async fn fired(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    event: &Event,
    season: i32,
    epoch: u64,
    raid: &str,
    firing: [u8; 16],
) -> Result<(), DurabilityError> {
    let result = sqlx::query(
        "UPDATE game_world_change_hatches SET firing_id=encode($6,'hex')::uuid
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND season=$3
           AND reset_epoch=$4::text::numeric AND raid_key=$5",
    )
    .bind(world.as_bytes().as_slice())
    .bind(&event.key)
    .bind(season)
    .bind(epoch.to_string())
    .bind(raid)
    .bind(firing.as_slice())
    .execute(&mut **tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

pub(crate) async fn claim(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    character: CharacterId,
    event: &Event,
    now_seconds: i64,
) -> Result<bool, DurabilityError> {
    let now_ms = to_ms(now_seconds)?;
    let Some(season) = season(tx, world, None, event, now_ms).await? else {
        return Ok(false);
    };
    // Reservation, Quest receipt and MINT commit together. A full backpack
    // rolls all three back. The Character/season key also covers World transfer.
    let result = sqlx::query(
        "INSERT INTO game_world_change_hatch_claims(character_id,event_key,season)
         SELECT encode($1,'hex')::uuid,$2,$3
         WHERE EXISTS (
           SELECT 1 FROM game_world_change_hatch_participants j
           JOIN game_world_change_hatches h USING(world_id,event_key,season,reset_epoch,raid_key)
           JOIN game_world_raid_firings f USING(world_id,raid_key,reset_epoch,firing_id)
           JOIN game_world_raid_creature_placements p USING(firing_id)
           WHERE j.character_id=encode($1,'hex')::uuid AND j.event_key=$2 AND j.season=$3
             AND j.world_id=encode($4,'hex')::uuid AND p.placed
         ) ON CONFLICT DO NOTHING",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&event.key)
    .bind(season.year)
    .bind(world.as_bytes().as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(result.rows_affected() == 1)
}
