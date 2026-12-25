use super::{analytics, begin, check_deadline, db_error, parse, required};
use oteryn_admin_contracts::{
    ActivityContext, ActivityMetric, ActivityPoint, ActivityQuery, ActivityResult,
    AnalyticsCatalog, AnalyticsMetric, Completeness, Decimal, ECONOMY_QUERY_IDS, ErrorCode as E,
    Grain, Operation, OperationResult, Request, Watermark,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::sync::OnceLock;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::time::Instant;
use uuid::Uuid;

const DAY_MS: i64 = 86_400_000;

fn pool() -> Option<&'static PgPool> {
    static POOL: OnceLock<Option<PgPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        if std::env::var("OTERYN_ADMIN_ACTIVITY_V2").as_deref() != Ok("1") {
            return None;
        }
        let url = std::env::var("OTERYN_ADMIN_ANALYTICS_READER_URL").ok()?;
        PgPoolOptions::new()
            .max_connections(2)
            .connect_lazy(&url)
            .ok()
    })
    .as_ref()
}

pub(crate) fn catalog_registration() -> Option<String> {
    pool().map(|_| Operation::AnalyticsCatalog.name().to_string())
}

pub(crate) fn query_registration() -> Option<Value> {
    pool().map(|_| json!({"operation": Operation::AnalyticsQuery.name(), "version": 2}))
}

pub(crate) fn catalog_digest() -> Result<String, E> {
    let mut schemas = oteryn_admin_contracts::schemas().map_err(|_| E::AdmInternal)?;
    if pool().is_some() {
        schemas.extend(oteryn_admin_contracts::activity_schemas().map_err(|_| E::AdmInternal)?);
    }
    oteryn_admin_contracts::digest(&schemas).map_err(|_| E::AdmInternal)
}

pub(crate) fn handles(op: Operation, version: u32) -> bool {
    op == Operation::AnalyticsCatalog || (op == Operation::AnalyticsQuery && version == 2)
}

pub(crate) fn check_registration(op: Operation, version: u32) -> Result<(), E> {
    if handles(op, version) && pool().is_none() {
        return Err(E::AdmUnknownOperation);
    }
    Ok(())
}

pub(crate) fn validate_request(op: Operation, r: &Request, worlds: &[String]) -> Result<(), E> {
    if r.target.node_id.is_some()
        || r.target.character_id.is_some()
        || r.target.account_ref.is_some()
    {
        return Err(E::AdmInvalidParams);
    }
    if op == Operation::AnalyticsQuery {
        let query: ActivityQuery = parse(&r.params)?;
        bounds(&query)?;
        scoped_world(required(&r.target.world_id)?, worlds)?;
    } else if let Some(world) = &r.target.world_id {
        scoped_world(world, worlds)?;
    }
    Ok(())
}

fn scoped_world(world: &str, worlds: &[String]) -> Result<Uuid, E> {
    if !worlds.iter().any(|allowed| allowed == world) {
        return Err(E::AdmTargetNotFound);
    }
    Uuid::parse_str(world).map_err(|_| E::AdmInvalidParams)
}

fn bounds(query: &ActivityQuery) -> Result<(i64, i64, i64), E> {
    let grain = match query.grain {
        Grain::Minute => 60_000,
        Grain::Hour => 3_600_000,
        Grain::Day => DAY_MS,
    };
    let timestamp = |text: &str| {
        let at = OffsetDateTime::parse(text, &Rfc3339).map_err(|_| E::AdmInvalidParams)?;
        if at.nanosecond() != 0 {
            return Err(E::AdmInvalidParams);
        }
        Ok(at.unix_timestamp() * 1000)
    };
    let from = timestamp(&query.from)?;
    let to = timestamp(&query.to)?;
    if from < 0
        || to <= from
        || from % grain != 0
        || to % grain != 0
        || (matches!(query.query_id, ActivityMetric::Dau) && grain != DAY_MS)
    {
        return Err(E::AdmInvalidParams);
    }
    if to - from > 400 * DAY_MS || (to - from) / grain > 10_000 {
        return Err(E::AdmLimitExceeded);
    }
    Ok((from, to, grain))
}

fn timestamp(ms: i64) -> Result<String, E> {
    OffsetDateTime::from_unix_timestamp(ms / 1000)
        .map_err(|_| E::AdmInternal)?
        .format(&Rfc3339)
        .map_err(|_| E::AdmInternal)
}

fn revision(metric: ActivityMetric) -> &'static str {
    match metric {
        ActivityMetric::CcuPeak => "activity-max-concurrent-sessions-v1",
        ActivityMetric::Dau => "activity-utc-day-distinct-epoch-accounts-v1",
        ActivityMetric::PlayersOnline => "activity-bucket-start-sessions-v1",
        ActivityMetric::QueueDrops => "operations-queue-drop-discovery-v1",
        ActivityMetric::SessionLength => "activity-ended-session-mean-elapsed-ms-v1",
    }
}

async fn watermark(
    conn: &mut sqlx::PgConnection,
    world: Uuid,
    queue: bool,
) -> Result<Option<String>, E> {
    let sql = if queue {
        "SELECT max(heartbeat_ms) FROM analytics_rollup.ingestion_progress WHERE world_id = $1"
    } else {
        "SELECT max(bucket_ms + grain_ms) FROM analytics_rollup.activity WHERE world_id = $1"
    };
    let ms: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(world)
        .fetch_one(conn)
        .await
        .map_err(db_error)?;
    ms.map(timestamp).transpose()
}

pub(crate) async fn execute(
    op: Operation,
    request: &Request,
    worlds: &[String],
    deadline: Instant,
) -> Result<OperationResult, E> {
    execute_on(
        pool().ok_or(E::AdmTargetUnavailable)?,
        op,
        request,
        worlds,
        deadline,
    )
    .await
}

pub(crate) async fn execute_on(
    pool: &PgPool,
    op: Operation,
    request: &Request,
    worlds: &[String],
    deadline: Instant,
) -> Result<OperationResult, E> {
    validate_request(op, request, worlds)?;
    match op {
        Operation::AnalyticsCatalog => {
            let mut tx = begin(pool, deadline).await?;
            let (frontier, queue_frontier) = match request.target.world_id.as_deref() {
                Some(world) => {
                    let world = scoped_world(world, worlds)?;
                    (
                        watermark(&mut tx, world, false).await?,
                        watermark(&mut tx, world, true).await?,
                    )
                }
                None => (None, None),
            };
            tx.commit().await.map_err(db_error)?;
            let mut metrics: Vec<_> = ActivityMetric::ALL
                .into_iter()
                .map(|id| AnalyticsMetric {
                    query_id: id.name().into(),
                    metric_revision: revision(id).into(),
                    watermark: if matches!(id, ActivityMetric::QueueDrops) {
                        queue_frontier.clone()
                    } else {
                        frontier.clone()
                    },
                })
                .chain(ECONOMY_QUERY_IDS.iter().map(|id| AnalyticsMetric {
                    query_id: (*id).into(),
                    metric_revision: analytics::revision(id).into(),
                    watermark: None,
                }))
                .collect();
            metrics.sort_unstable_by(|a, b| a.query_id.cmp(&b.query_id));
            Ok(OperationResult::AnalyticsCatalog(AnalyticsCatalog {
                metrics,
            }))
        }
        Operation::AnalyticsQuery => {
            let world = scoped_world(required(&request.target.world_id)?, worlds)?;
            let result = query(pool, world, parse(&request.params)?, deadline).await?;
            Ok(OperationResult::ActivityQuery(result))
        }
        _ => Err(E::AdmUnknownOperation),
    }
}

async fn query(
    pool: &PgPool,
    world: Uuid,
    filters: ActivityQuery,
    deadline: Instant,
) -> Result<ActivityResult, E> {
    let (from, to, grain) = bounds(&filters)?;
    let mut tx = begin(pool, deadline).await?;
    sqlx::query("SET LOCAL work_mem = '4MB'")
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let queue = matches!(filters.query_id, ActivityMetric::QueueDrops);
    let sql = if queue {
        "SELECT bucket_ms, (queue_full + spool_full + publish_failed)::text,
            NULL::text, NULL::bigint[]
         FROM analytics_rollup.queue_drops WHERE world_id = $1 AND grain_ms = $2
            AND bucket_ms >= $3 AND bucket_ms < $4 AND $5::text = 'queue_drops'
         ORDER BY bucket_ms LIMIT 10000"
    } else {
        "SELECT bucket_ms, CASE $5::text
             WHEN 'players_online' THEN online::text
             WHEN 'ccu_peak' THEN peak::text
             WHEN 'dau' THEN dau::text
             WHEN 'session_length' THEN trunc(session_duration_ms / nullif(session_count,0))::text
         END,
         CASE WHEN $5 = 'session_length' THEN session_count::text END,
         CASE WHEN $5 = 'session_length' THEN length_bins END
         FROM analytics_rollup.activity WHERE world_id = $1 AND grain_ms = $2
            AND bucket_ms >= $3 AND bucket_ms < $4
         ORDER BY bucket_ms LIMIT 10000"
    };
    type Row = (i64, Option<String>, Option<String>, Option<Vec<i64>>);
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(world)
        .bind(grain)
        .bind(from)
        .bind(to)
        .bind(filters.query_id.name())
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error)?;
    let watermark = watermark(&mut tx, world, queue).await?;
    tx.commit().await.map_err(db_error)?;
    check_deadline(deadline)?;
    let completeness = if rows.is_empty() {
        Completeness::Unknown
    } else {
        Completeness::Partial
    };
    let rows = rows
        .into_iter()
        .map(|(bucket, value, samples, bins)| {
            let length_bins = bins
                .map(|bins| {
                    bins.into_iter()
                        .map(|n| Decimal::try_from(n.to_string()).map_err(|_| E::AdmInternal))
                        .collect::<Result<Vec<_>, E>>()?
                        .try_into()
                        .map_err(|_| E::AdmInternal)
                })
                .transpose()?;
            Ok(ActivityPoint {
                bucket: timestamp(bucket)?,
                value: value
                    .map(Decimal::try_from)
                    .transpose()
                    .map_err(|_| E::AdmInternal)?,
                samples: samples
                    .map(Decimal::try_from)
                    .transpose()
                    .map_err(|_| E::AdmInternal)?,
                length_bins,
            })
        })
        .collect::<Result<Vec<_>, E>>()?;
    Ok(ActivityResult {
        context: ActivityContext {
            world_id: world.to_string(),
        },
        rows,
        query_id: filters.query_id,
        metric_revision: revision(filters.query_id).into(),
        filters,
        watermark: watermark.map_or(Watermark::Unavailable(()), Watermark::Known),
        completeness,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::ActivityFilters;

    #[test]
    fn activity_bounds_reject_unaligned_ranges_and_non_daily_dau() {
        let mut query = ActivityQuery {
            query_id: ActivityMetric::Dau,
            params: ActivityFilters {},
            from: "2026-10-01T00:00:00Z".into(),
            to: "2026-10-02T00:00:00Z".into(),
            grain: Grain::Day,
        };
        assert!(bounds(&query).is_ok());
        query.grain = Grain::Hour;
        assert!(matches!(bounds(&query), Err(E::AdmInvalidParams)));
        query.query_id = ActivityMetric::PlayersOnline;
        query.from = "2026-10-01T00:00:01Z".into();
        assert!(matches!(bounds(&query), Err(E::AdmInvalidParams)));
    }
}
