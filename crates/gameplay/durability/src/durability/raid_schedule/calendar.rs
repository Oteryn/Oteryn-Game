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
    /// One firing in each interval counted from the activated Server Save.
    SaveInterval {
        interval_ms: u32,
    },
}

impl CalendarRaidCadence {
    /// Start of the slot that `now_ms` lies in, for a cadence bound to the activated save.
    /// The raid is due when it has not fired since that moment.
    pub(super) fn save_slot(self, save_start_ms: i64, now_ms: i64) -> Option<i64> {
        match self {
            Self::Interval { .. } => None,
            Self::PostSave => Some(save_start_ms),
            Self::SaveInterval { interval_ms } => {
                let elapsed = now_ms.checked_sub(save_start_ms).filter(|ms| *ms >= 0)?;
                let into_slot = elapsed.checked_rem(i64::from(interval_ms))?;
                now_ms.checked_sub(into_slot)
            }
        }
    }
}

#[cfg(test)]
#[test]
fn a_save_interval_opens_one_slot_at_the_save_and_then_each_interval() {
    const HOUR: i64 = 3_600_000;
    let save = 5 * HOUR + 17;
    let four_hours = CalendarRaidCadence::SaveInterval {
        interval_ms: 14_400_000,
    };
    for (now, slot) in [
        (save - 1, None),
        (save, Some(save)),
        (save + 4 * HOUR - 1, Some(save)),
        (save + 4 * HOUR, Some(save + 4 * HOUR)),
        (save + 23 * HOUR, Some(save + 20 * HOUR)),
    ] {
        assert_eq!(four_hours.save_slot(save, now), slot, "{now}");
    }
    let broken = CalendarRaidCadence::SaveInterval { interval_ms: 0 };
    assert_eq!(broken.save_slot(save, save), None);
    let post_save = CalendarRaidCadence::PostSave;
    assert_eq!(post_save.save_slot(save, save + 9 * HOUR), Some(save));
}

#[derive(Debug, Clone, Copy)]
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

/// Calendar conversion belongs to the existing reset policy. The explicit
/// clock keeps coordinator cases deterministic without a process timezone.
pub(super) async fn clock(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    now_ms: i64,
) -> Result<RaidCalendarClock, DurabilityError> {
    // Calendar predicates run in this same transaction. Scope their World
    // to the verified active reset, never to the pooled connection.
    let row = sqlx::query(
        "WITH instant AS (SELECT to_timestamp($2::double precision/1000.0) AS now), \
         local AS (SELECT now, now AT TIME ZONE 'Europe/Berlin' AS t FROM instant), \
         c AS (SELECT *, game_server_save_day(now) AS save_day FROM local) \
         SELECT set_config('oteryn.raid_world',encode($1,'hex'),true), \
                (c.save_day-DATE '1970-01-01')::bigint AS day, \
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
