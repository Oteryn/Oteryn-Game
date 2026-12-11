use super::*;
use serde_json::Value;
use sqlx::PgConnection;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const METRIC_REVISION: &str = "adm-g14-current-nonretired-property-ownership-v1";

pub(super) async fn execute(
    conn: &mut PgConnection,
    world: Uuid,
    params: &Value,
    context: EconomyContext,
    observed_at: i64,
    watermark: String,
) -> Result<AnalyticsQueryResult, E> {
    let filters: HouseOccupancyParams = parse(params)?;
    let (from, to) = super::adm_g14::window(&filters.from, &filters.to)?;
    if !(from <= observed_at && observed_at < to) {
        return Err(E::AdmInvalidParams);
    }
    let day = OffsetDateTime::from_unix_timestamp(observed_at)
        .map_err(|_| E::AdmInternal)?
        .replace_time(time::Time::MIDNIGHT)
        .format(&Rfc3339)
        .map_err(|_| E::AdmInternal)?;
    let (occupied, total): (String, String) = sqlx::query_as(
        "SELECT coalesce(sum(occupied), 0)::text, coalesce(sum(total), 0)::text
         FROM admin_read.analytics_house_occupancy WHERE world_id = $1",
    )
    .bind(world)
    .fetch_one(conn)
    .await
    .map_err(db_error)?;
    Ok(AnalyticsQueryResult::HouseOccupancy(HouseOccupancyResult {
        query_id: filters.query_id,
        filters,
        metric_revision: METRIC_REVISION.into(),
        watermark: Watermark::Known(watermark),
        completeness: Completeness::Partial,
        context,
        rows: [HouseOccupancyRow {
            bucket_start: day,
            occupied: Decimal::try_from(occupied).map_err(|_| E::AdmInternal)?,
            total: Decimal::try_from(total).map_err(|_| E::AdmInternal)?,
        }],
    }))
}
