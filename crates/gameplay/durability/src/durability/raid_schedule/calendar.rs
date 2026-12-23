use super::WorldId;
use crate::durability::DurabilityError;
use oteryn_gameplay_encounter_rules::raid::RaidCalendarWindow;
use sqlx::{Postgres, Row, Transaction};

#[derive(Debug, Clone)]
pub struct CalendarRaidScheduleCandidate {
    pub window: RaidCalendarWindow,
    pub cadence: CalendarRaidCadence,
}

#[derive(Debug, Clone, Copy)]
pub enum CalendarRaidCadence {
    Interval {
        interval_ms: u32,
        /// A sourced recurring cycle keeps ordinary creatures while admitting the next firing.
        repeat: bool,
    },
    PostSave,
}

#[derive(Clone, Copy)]
pub(super) struct RaidCalendarClock {
    pub day: i64,
    pub civil_day: i64,
    pub minute_of_day: u16,
    pub minute_started_at_ms: i64,
    pub weekday: u8,
    pub month: u8,
    pub month_day: u8,
    pub epoch_month: u8,
    pub epoch_month_day: u8,
    pub server_save_at_ms: i64,
    pub save_month: u8,
    pub save_month_day: u8,
    pub activated_save_start_ms: Option<i64>,
}

/// The clock of one scheduler pass. World, instant and active reset are the same for
/// every raid of the pass, so the first raid that needs the clock reads it for all.
pub(super) async fn pass_clock(
    tx: &mut Transaction<'_, Postgres>,
    read: &mut Option<RaidCalendarClock>,
    world: WorldId,
    now_ms: i64,
) -> Result<RaidCalendarClock, DurabilityError> {
    if let Some(clock) = read {
        return Ok(*clock);
    }
    let clock = clock(tx, world, now_ms).await?;
    *read = Some(clock);
    Ok(clock)
}

/// Calendar conversion belongs to the existing reset policy. The explicit
/// clock keeps coordinator cases deterministic without a process timezone.
async fn clock(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    now_ms: i64,
) -> Result<RaidCalendarClock, DurabilityError> {
    let row = sqlx::query(
        "WITH instant AS (SELECT to_timestamp($2::double precision/1000.0) AS now), \
         local AS (SELECT now, now AT TIME ZONE 'Europe/Berlin' AS t FROM instant), \
         c AS (SELECT *, game_server_save_day(now) AS save_day FROM local) \
         SELECT (c.save_day-DATE '1970-01-01')::bigint AS day, \
                (c.t::date-DATE '1970-01-01')::bigint AS civil_day, \
                (extract(hour FROM c.t)::int*60+extract(minute FROM c.t)::int)::int AS minute_of_day, \
                floor(extract(epoch FROM date_trunc('minute',c.now))*1000)::bigint AS minute_started_at_ms, \
                extract(isodow FROM c.save_day)::smallint AS weekday, \
                extract(month FROM c.t)::smallint AS month, extract(day FROM c.t)::smallint AS month_day, \
                extract(month FROM game_server_save_event_day(e.activated_at,e.legacy_six_am))::smallint AS epoch_month, \
                extract(day FROM game_server_save_event_day(e.activated_at,e.legacy_six_am))::smallint AS epoch_month_day, \
                floor(extract(epoch FROM game_server_save_next(c.now,game_server_save_day(e.activated_at,e.legacy_six_am)))*1000)::bigint AS server_save, \
                extract(month FROM c.save_day)::smallint AS save_month, \
                extract(day FROM c.save_day)::smallint AS save_month_day, \
                CASE WHEN e.activated_at BETWEEN game_server_save_at(c.save_day) AND c.now \
                     THEN (extract(epoch FROM game_server_save_at(c.save_day))*1000)::bigint END AS activated_save_start_ms \
         FROM c,game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) \
         WHERE a.world_id=encode($1,'hex')::uuid AND e.calendar='TIBIA_SERVER_SAVE_BERLIN_06'",
    )
        .bind(world.as_bytes().as_slice()).bind(now_ms).fetch_optional(&mut **tx).await?
        .ok_or(DurabilityError::InvalidStoredState)?;
    let byte = |name| -> Result<u8, DurabilityError> {
        u8::try_from(row.try_get::<i16, _>(name)?).map_err(|_| DurabilityError::InvalidStoredState)
    };
    Ok(RaidCalendarClock {
        day: row.try_get("day")?,
        civil_day: row.try_get("civil_day")?,
        minute_of_day: u16::try_from(row.try_get::<i32, _>("minute_of_day")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        minute_started_at_ms: row.try_get("minute_started_at_ms")?,
        weekday: byte("weekday")?,
        month: byte("month")?,
        month_day: byte("month_day")?,
        epoch_month: byte("epoch_month")?,
        epoch_month_day: byte("epoch_month_day")?,
        server_save_at_ms: row.try_get("server_save")?,
        save_month: byte("save_month")?,
        save_month_day: byte("save_month_day")?,
        activated_save_start_ms: row.try_get("activated_save_start_ms")?,
    })
}
