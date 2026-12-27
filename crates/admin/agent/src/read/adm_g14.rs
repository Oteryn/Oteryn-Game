use super::*;
use serde_json::Value;
use sqlx::PgConnection;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

const METRIC_REVISION: &str = "adm-g14-retained-physical-creature-deaths-v1";
const DAY_SECONDS: i64 = 86_400;

pub(crate) fn check_request(request: &Request, config: &Config) -> Result<(), E> {
    let enabled = match request.params["query_id"].as_str() {
        Some(HOUSE_OCCUPANCY) => config.analytics_house_occupancy_enabled,
        Some(LEVEL_DISTRIBUTION | CHARACTERS_CREATED | PLAYER_DEATHS) => {
            config.analytics_population_enabled
        }
        Some(KILLS_BY_CREATURE) => config.analytics_combat_kills_enabled,
        _ => return Ok(()),
    };
    if !enabled {
        return Err(E::AdmUnknownOperation);
    }
    if request.dry_run
        || request.target.node_id.is_some()
        || request.target.account_ref.is_some()
        || request.target.character_id.is_some()
    {
        return Err(E::AdmInvalidParams);
    }
    uuid(required(&request.target.world_id)?)?;
    // The signed request has already passed the closed named-query decoder.
    let boundary = |key| request.params[key].as_str().ok_or(E::AdmInvalidParams);
    window(boundary("from")?, boundary("to")?)?;
    Ok(())
}

pub(super) fn window(from: &str, to: &str) -> Result<(i64, i64), E> {
    let boundary = |value| {
        let timestamp = OffsetDateTime::parse(value, &Rfc3339).map_err(|_| E::AdmInvalidParams)?;
        let seconds = timestamp.unix_timestamp();
        if timestamp.offset() != UtcOffset::UTC
            || timestamp.nanosecond() != 0
            || seconds < 0
            || seconds % DAY_SECONDS != 0
        {
            return Err(E::AdmInvalidParams);
        }
        Ok(seconds)
    };
    let from = boundary(from)?;
    let to = boundary(to)?;
    if to <= from || to - from > 400 * DAY_SECONDS {
        return Err(E::AdmInvalidParams);
    }
    Ok((from, to))
}

pub(super) async fn execute(
    conn: &mut PgConnection,
    world: Uuid,
    params: &Value,
    context: EconomyContext,
) -> Result<AnalyticsQueryResult, E> {
    let filters: KillsByCreatureParams = parse(params)?;
    let (from, to) = window(&filters.from, &filters.to)?;
    sqlx::query("SET LOCAL work_mem = '4MB'")
        .execute(&mut *conn)
        .await
        .map_err(db_error)?;
    let records: Vec<Json<CreatureKillRow>> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'bucket_start', to_char(to_timestamp(day_start) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
             'creature_type_id', creature_key,
             'boss', boss,
             'kills', killed::text
         )
         FROM admin_read.analytics_creature_daily_kills
         WHERE world_id = $1 AND day_start >= $2 AND day_start < $3
           AND ($4::text IS NULL OR creature_key = $4)
         ORDER BY day_start, creature_key, boss
         LIMIT $5",
    )
    .bind(world)
    .bind(from)
    .bind(to)
    .bind(filters.params.creature_type_id.as_ref().map(CreatureTypeId::as_str))
    .bind((KILL_ROW_LIMIT + 1) as i64)
    .fetch_all(conn)
    .await
    .map_err(db_error)?;
    let rows = KillRows::try_from(json_rows(records)).map_err(|_| E::AdmLimitExceeded)?;
    Ok(AnalyticsQueryResult::KillsByCreature(
        KillsByCreatureResult {
            query_id: filters.query_id,
            filters,
            metric_revision: METRIC_REVISION.into(),
            watermark: Watermark::Unavailable(()),
            completeness: Completeness::Partial,
            context,
            rows,
        },
    ))
}
