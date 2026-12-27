//! Population metrics of one World. The views withhold every cell of fewer than five accounts.
use super::*;
use serde_json::Value;
use sqlx::PgConnection;

const LEVELS_REVISION: &str = "adm-g14-current-character-levels-k5-v1";
const CREATED_REVISION: &str = "adm-g14-retained-character-creations-k5-v1";
const DEATHS_REVISION: &str = "adm-g14-retained-player-deaths-by-final-blow-k5-v1";
const DAY_SECONDS: i64 = 86_400;

const LEVELS: &str = "SELECT jsonb_build_object(
        'bucket_start', to_char(to_timestamp($2::bigint * 86400) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
        'key', band.name,
        'value', CASE WHEN found.world_id IS NULL THEN '0' ELSE found.characters::text END)
    FROM unnest(ARRAY['1_7','8_19','20_49','50_99','100_199','200_499','500_999','1000_plus','unknown'])
         WITH ORDINALITY AS band(name, ordinal)
    LEFT JOIN admin_read.analytics_level_distribution found ON found.world_id = $1 AND found.band = band.name
    ORDER BY band.ordinal LIMIT $3";
const CREATED: &str = "SELECT jsonb_build_object(
        'bucket_start', to_char(to_timestamp(day * 86400) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
        'key', 'all', 'value', characters::text)
    FROM admin_read.analytics_characters_created_daily
    WHERE world_id = $1 AND day >= $2 AND day < $3
    ORDER BY day LIMIT $4";
const DEATHS: &str = "SELECT jsonb_build_object(
        'bucket_start', to_char(to_timestamp(day * 86400) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
        'key', killer_key, 'value', deaths::text)
    FROM admin_read.analytics_player_deaths_daily
    WHERE world_id = $1 AND day >= $2 AND day < $3
    ORDER BY day, killer_key LIMIT $4";

pub(super) async fn execute(
    conn: &mut PgConnection,
    world: Uuid,
    params: &Value,
    context: EconomyContext,
    observed_at: i64,
    watermark: String,
) -> Result<AnalyticsQueryResult, E> {
    let filters: PopulationParams = parse(params)?;
    let (from, to) = super::adm_g14::window(&filters.from, &filters.to)?;
    sqlx::query("SET LOCAL work_mem = '4MB'")
        .execute(&mut *conn)
        .await
        .map_err(db_error)?;
    let limit = i64::try_from(POPULATION_ROW_LIMIT + 1).map_err(|_| E::AdmInternal)?;
    let daily = |sql: &'static str| {
        sqlx::query_scalar::<Postgres, Json<PopulationRow>>(sql)
            .bind(world)
            .bind(from / DAY_SECONDS)
            .bind(to / DAY_SECONDS)
            .bind(limit)
    };
    let (metric_revision, watermark, query) = match filters.query_id {
        // A snapshot says nothing about another day.
        PopulationId::LevelDistributionDaily if from <= observed_at && observed_at < to => (
            LEVELS_REVISION,
            Watermark::Known(watermark),
            sqlx::query_scalar::<Postgres, Json<PopulationRow>>(LEVELS)
                .bind(world)
                .bind(observed_at / DAY_SECONDS)
                .bind(limit),
        ),
        PopulationId::LevelDistributionDaily => return Err(E::AdmInvalidParams),
        PopulationId::CharactersCreatedDaily => {
            (CREATED_REVISION, Watermark::Unavailable(()), daily(CREATED))
        }
        PopulationId::PlayerDeathsDaily => {
            (DEATHS_REVISION, Watermark::Unavailable(()), daily(DEATHS))
        }
    };
    let records: Vec<Json<PopulationRow>> = query.fetch_all(conn).await.map_err(db_error)?;
    if records.len() > POPULATION_ROW_LIMIT {
        return Err(E::AdmLimitExceeded);
    }
    Ok(AnalyticsQueryResult::Population(PopulationResult {
        query_id: filters.query_id,
        filters,
        metric_revision: metric_revision.into(),
        watermark,
        completeness: Completeness::Partial,
        context,
        rows: json_rows(records),
    }))
}
