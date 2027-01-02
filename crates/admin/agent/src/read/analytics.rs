//! ADM-01 §12.1. Current snapshots are never projected into historical buckets.
use super::*;
use hmac::{KeyInit, Mac, SimpleHmac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{PgConnection, Row};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) const WEALTH_METRIC_REVISION: &str =
    "adm-c1-current-equipment-backpack-depot-inbox-trees-bank-min-character-hmac-day-keyed-ties-v3";
const WEALTH_EPOCH_SECONDS: i64 = 86_400;

pub(crate) struct Query {
    id: String,
    grain: String,
    from: String,
    to: String,
    item: Option<i64>,
    npc: Option<String>,
    source: Option<String>,
    limit: i64,
}

pub(crate) fn validate(params: &Value, now: i64) -> Result<Query, E> {
    let _: AnalyticsQueryParams = parse(params)?;
    let text = |key: &str| {
        params[key]
            .as_str()
            .map(String::from)
            .ok_or(E::AdmInvalidParams)
    };
    let id = text("query_id")?;
    let from = text("from")?;
    let to = text("to")?;
    let start = OffsetDateTime::parse(&from, &Rfc3339).map_err(|_| E::AdmInvalidParams)?;
    let end = OffsetDateTime::parse(&to, &Rfc3339).map_err(|_| E::AdmInvalidParams)?;
    // SQL sources are millisecond/microsecond receipts; reject finer boundaries.
    if start.unix_timestamp() < 0
        || start >= end
        || end - start > time::Duration::days(400)
        || start.nanosecond() != 0
        || end.nanosecond() != 0
    {
        return Err(E::AdmInvalidParams);
    }
    if ["gold_supply", "item_supply_by_type", "top_wealth"].contains(&id.as_str())
        && !(start.unix_timestamp() <= now && now < end.unix_timestamp())
    {
        return Err(E::AdmInvalidParams);
    }
    let item = params["params"]["item_type_id"].as_u64().map(|n| n as i64);
    if item == Some(0) {
        return Err(E::AdmInvalidParams);
    }
    let npc = params["params"]["npc_type_id"].as_str().map(String::from);
    if npc.as_ref().is_some_and(|s| s.is_empty() || s.len() > 512) {
        return Err(E::AdmInvalidParams);
    }
    Ok(Query {
        id,
        grain: text("grain")?,
        from,
        to,
        item,
        npc,
        source: params["params"]["source"].as_str().map(String::from),
        limit: params["params"]["limit"].as_i64().unwrap_or(100),
    })
}

fn stamp(at_nanos: i128) -> Result<String, E> {
    OffsetDateTime::from_unix_timestamp_nanos(at_nanos)
        .map_err(|_| E::AdmInternal)?
        .format(&Rfc3339)
        .map_err(|_| E::AdmInternal)
}

pub(crate) fn wealth_actor_id(
    signing_key: &ed25519_dalek::SigningKey,
    world: Uuid,
    character: Uuid,
    observed_at: i64,
) -> Result<String, E> {
    // Derive a purpose-specific secret for the observation's UTC-day epoch.
    let mut epoch_key =
        SimpleHmac::<Sha256>::new_from_slice(signing_key.as_bytes()).map_err(|_| E::AdmInternal)?;
    epoch_key.update(b"oteryn/admin/analytics/top-wealth/epoch/v2\0");
    epoch_key.update(&observed_at.div_euclid(WEALTH_EPOCH_SECONDS).to_be_bytes());
    let mut mac = SimpleHmac::<Sha256>::new_from_slice(&epoch_key.finalize().into_bytes())
        .map_err(|_| E::AdmInternal)?;
    mac.update(world.as_bytes());
    mac.update(character.as_bytes());
    Ok(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn wealth_order_key(
    signing_key: &ed25519_dalek::SigningKey,
    world: Uuid,
    observed_at: i64,
) -> Result<String, E> {
    let mut mac =
        SimpleHmac::<Sha256>::new_from_slice(signing_key.as_bytes()).map_err(|_| E::AdmInternal)?;
    mac.update(b"oteryn/admin/analytics/top-wealth/order/v1\0");
    mac.update(&observed_at.div_euclid(WEALTH_EPOCH_SECONDS).to_be_bytes());
    mac.update(world.as_bytes());
    Ok(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub(super) async fn execute(
    conn: &mut PgConnection,
    config: &Config,
    world: &str,
    params: &Value,
    signing_key: &ed25519_dalek::SigningKey,
) -> Result<AnalyticsQueryResult, E> {
    let world_id = uuid(world)?;
    let (now, watermark): (i64,String) = sqlx::query_as("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint,to_char(transaction_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') LIMIT 1")
        .fetch_one(&mut *conn).await.map_err(db_error)?;
    let q = validate(params, now)?;
    let context = config
        .analytics_worlds
        .get(world)
        .ok_or(E::AdmTargetUnavailable)?;
    let launched = crate::policy::timestamp(&context.launched_at).ok_or(E::AdmTargetUnavailable)?;
    if launched > now {
        return Err(E::AdmTargetUnavailable);
    }
    let age = u32::try_from((now - launched) / 86400).map_err(|_| E::AdmInternal)?;
    let context = EconomyContext {
        world_id: world.to_string(),
        world_age_days: age,
        active_characters: None,
        ruleset_revision: context.ruleset_revision.clone(),
        content_revision: context.content_revision.clone(),
    };
    if q.id == "gold_sources_sinks" {
        return gold_sources_sinks(conn, world_id, &q, params, context).await;
    }
    if q.id == HOUSE_OCCUPANCY {
        return super::adm_g14_house::execute(conn, world_id, params, context, now, watermark)
            .await;
    }
    if q.id == KILLS_BY_CREATURE {
        return super::adm_g14::execute(conn, world_id, params, context).await;
    }
    if [LEVEL_DISTRIBUTION, CHARACTERS_CREATED, PLAYER_DEATHS].contains(&q.id.as_str()) {
        return super::adm_g14_population::execute(conn, world_id, params, context, now, watermark)
            .await;
    }
    let bucket: String = sqlx::query_scalar("SELECT to_char(date_trunc($1::text,transaction_timestamp()) AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') LIMIT 1")
        .bind(&q.grain).fetch_one(&mut *conn).await.map_err(db_error)?;
    let current = ["gold_supply", "item_supply_by_type", "top_wealth"].contains(&q.id.as_str());
    let rows = match q.id.as_str() {
        "gold_supply" => {
            let gold: String = sqlx::query_scalar("SELECT coalesce(sum(gold),0)::text FROM admin_read.analytics_gold_custody WHERE world_id=$1 LIMIT 1")
                .bind(world_id).fetch_one(&mut *conn).await.map_err(db_error)?;
            vec![json!({"bucket_start":bucket,"gold":gold})]
        }
        "item_supply_by_type" => {
            let records = sqlx::query("WITH units AS (SELECT item_type_id,quantity::numeric FROM admin_read.analytics_items WHERE world_id=$1 UNION ALL SELECT item_type_id,quantity::numeric FROM admin_read.analytics_stash WHERE world_id=$1), totals AS (SELECT item_type_id,sum(quantity)::text AS quantity FROM units WHERE item_type_id IS NOT NULL AND ($2::bigint IS NULL OR item_type_id=$2) GROUP BY item_type_id) SELECT item_type_id,quantity,count(*) OVER() AS total FROM totals ORDER BY item_type_id LIMIT 10000")
                .bind(world_id).bind(q.item).fetch_all(&mut *conn).await.map_err(db_error)?;
            let mut rows = Vec::new();
            for row in records {
                if row.try_get::<i64, _>("total").map_err(db_error)? > 10000 {
                    return Err(E::AdmLimitExceeded);
                }
                rows.push(json!({"bucket_start":bucket,"item_type_id":row.try_get::<i64,_>("item_type_id").map_err(db_error)?,"quantity":row.try_get::<String,_>("quantity").map_err(db_error)?}));
            }
            rows
        }
        "top_wealth" => {
            let order_key = wealth_order_key(signing_key, world_id, now)?;
            // The UUID is only a fallback if two keyed hashes collide.
            let records: Vec<(Uuid,String)> = sqlx::query_as("SELECT character_id,gold::text FROM admin_read.analytics_wealth w WHERE world_id=$1 ORDER BY w.gold DESC, md5($3 || character_id::text), character_id LIMIT $2")
                .bind(world_id).bind(q.limit).bind(order_key).fetch_all(&mut *conn).await.map_err(db_error)?;
            records
                .into_iter()
                .enumerate()
                .map(|(i, (id, gold))| {
                    let actor = wealth_actor_id(signing_key, world_id, id, now)?;
                    Ok(json!({"rank":i+1,"analytics_actor_id":actor,"gold":gold}))
                })
                .collect::<Result<Vec<_>, E>>()?
        }
        "market_volume" | "market_price_series" => {
            let records: Vec<(Json<Value>, i64)> = if q.id == "market_volume" {
                sqlx::query_as("WITH executions AS (SELECT date_trunc($4::text,to_timestamp(occurred_at_us::double precision/1000000)) AS bucket,item_type_id,quantity,price FROM admin_read.analytics_market WHERE world_id=$1 AND occurred_at_us>=extract(epoch FROM $2::text::timestamptz)*1000000 AND occurred_at_us<extract(epoch FROM $3::text::timestamptz)*1000000 AND item_type_id IS NOT NULL AND ($5::bigint IS NULL OR item_type_id=$5)), totals AS (SELECT bucket,item_type_id,count(*)::text AS trades,sum(quantity)::text AS quantity,sum(quantity*price)::text AS gold FROM executions GROUP BY bucket,item_type_id) SELECT jsonb_build_object('bucket_start',to_char(bucket AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),'item_type_id',item_type_id,'trade_count',trades,'quantity',quantity,'gold_volume',gold),count(*) OVER() FROM totals ORDER BY bucket,item_type_id LIMIT 10000")
                    .bind(world_id).bind(&q.from).bind(&q.to).bind(&q.grain).bind(q.item).fetch_all(&mut *conn).await.map_err(db_error)?
            } else {
                sqlx::query_as("WITH executions AS (SELECT date_trunc($4::text,to_timestamp(occurred_at_us::double precision/1000000)) AS bucket,item_type_id,price FROM admin_read.analytics_market WHERE world_id=$1 AND occurred_at_us>=extract(epoch FROM $2::text::timestamptz)*1000000 AND occurred_at_us<extract(epoch FROM $3::text::timestamptz)*1000000 AND item_type_id=$5), totals AS (SELECT bucket,item_type_id,min(price)::text AS lo,percentile_disc(0.5) WITHIN GROUP (ORDER BY price)::text AS median,max(price)::text AS hi FROM executions GROUP BY bucket,item_type_id) SELECT jsonb_build_object('bucket_start',to_char(bucket AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),'item_type_id',item_type_id,'min_unit_price_gold',lo,'median_unit_price_gold',median,'max_unit_price_gold',hi),count(*) OVER() FROM totals ORDER BY bucket,item_type_id LIMIT 10000")
                    .bind(world_id).bind(&q.from).bind(&q.to).bind(&q.grain).bind(q.item).fetch_all(&mut *conn).await.map_err(db_error)?
            };
            checked_rows(records)?
        }
        "npc_trade_flow" => {
            let records: Vec<(Json<Value>,i64)> = sqlx::query_as("WITH executions AS (SELECT date_trunc($4::text,to_timestamp(occurred_at::double precision/1000)) AS bucket,npc_key,item_type_id,side,quantity,gold FROM admin_read.analytics_npc WHERE world_id=$1 AND occurred_at>=extract(epoch FROM $2::text::timestamptz)*1000 AND occurred_at<extract(epoch FROM $3::text::timestamptz)*1000 AND item_type_id IS NOT NULL AND ($5::bigint IS NULL OR item_type_id=$5) AND ($6::text IS NULL OR npc_key=$6)), totals AS (SELECT bucket,npc_key,item_type_id,coalesce(sum(quantity) FILTER(WHERE side=1),0)::text AS bought,coalesce(sum(quantity) FILTER(WHERE side=2),0)::text AS sold,coalesce(sum(gold) FILTER(WHERE side=1),0)::text AS paid,coalesce(sum(gold) FILTER(WHERE side=2),0)::text AS received FROM executions GROUP BY bucket,npc_key,item_type_id) SELECT jsonb_build_object('bucket_start',to_char(bucket AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),'npc_type_id',npc_key,'item_type_id',item_type_id,'items_bought_from_npc',bought,'items_sold_to_npc',sold,'gold_paid_to_npc',paid,'gold_received_from_npc',received),count(*) OVER() FROM totals ORDER BY bucket,npc_key,item_type_id LIMIT 10000")
                .bind(world_id).bind(&q.from).bind(&q.to).bind(&q.grain).bind(q.item).bind(&q.npc).fetch_all(&mut *conn).await.map_err(db_error)?;
            checked_rows(records)?
        }
        _ => return Err(E::AdmUnknownOperation),
    };
    let watermark = if current {
        Some(watermark)
    } else {
        let source: Option<i64> = if q.id == "npc_trade_flow" {
            sqlx::query_scalar("SELECT max(occurred_at) FROM admin_read.analytics_npc WHERE world_id=$1 AND occurred_at<extract(epoch FROM $2::text::timestamptz)*1000 AND ($3::bigint IS NULL OR item_type_id=$3) AND ($4::text IS NULL OR npc_key=$4) LIMIT 1")
                .bind(world_id).bind(&q.to).bind(q.item).bind(&q.npc).fetch_one(&mut *conn).await.map_err(db_error)?
        } else {
            sqlx::query_scalar("SELECT max(occurred_at_us) FROM admin_read.analytics_market WHERE world_id=$1 AND occurred_at_us<extract(epoch FROM $2::text::timestamptz)*1000000 AND ($3::bigint IS NULL OR item_type_id=$3) LIMIT 1")
                .bind(world_id).bind(&q.to).bind(q.item).fetch_one(&mut *conn).await.map_err(db_error)?
        };
        let nanos_per_unit = if q.id == "npc_trade_flow" {
            1_000_000
        } else {
            1_000
        };
        source
            .map(|at| stamp(i128::from(at) * nanos_per_unit))
            .transpose()?
    };
    build_result(&q.id, params, watermark, context, rows)
}

async fn gold_sources_sinks(
    conn: &mut PgConnection,
    world: Uuid,
    query: &Query,
    params: &Value,
    context: EconomyContext,
) -> Result<AnalyticsQueryResult, E> {
    let watermark: Option<String> = sqlx::query_scalar(
        r#"SELECT to_char(m.occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
           FROM admin_read.analytics_gold_movements m
           WHERE m.world_id = $1 AND m.occurred_at < $2::text::timestamptz
             AND ($3::text IS NULL OR m.source = $3)
           ORDER BY m.occurred_at DESC, m.id DESC LIMIT 1"#,
    )
    .bind(world)
    .bind(&query.to)
    .bind(&query.source)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_error)?;

    let rows: Vec<Json<Value>> = sqlx::query_scalar(
        r#"WITH totals AS (
               SELECT date_trunc($5::text, m.occurred_at, 'UTC') AS bucket, m.source,
                      coalesce(sum(m.total_gold_units) FILTER (WHERE m.direction = 'SOURCE'), 0) AS minted,
                      coalesce(sum(m.total_gold_units) FILTER (WHERE m.direction = 'SINK'), 0) AS burned
               FROM admin_read.analytics_gold_movements m
               JOIN admin_read.analytics_gold_movement_coverage c USING (source)
               WHERE m.world_id = $1 AND m.occurred_at >= $2::text::timestamptz
                 AND m.occurred_at >= c.coverage_start AND m.occurred_at < $3::text::timestamptz
                 AND ($4::text IS NULL OR m.source = $4)
                 AND m.direction IN ('SOURCE', 'SINK')
               GROUP BY bucket, m.source
           )
           SELECT jsonb_build_object(
               'bucket_start', to_char(bucket AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
               'source', source, 'minted_gold', minted::text, 'burned_gold', burned::text
           )
           FROM totals ORDER BY bucket, source LIMIT 10001"#,
    )
    .bind(world)
    .bind(&query.from)
    .bind(&query.to)
    .bind(&query.source)
    .bind(&query.grain)
    .fetch_all(conn)
    .await
    .map_err(db_error)?;
    if rows.len() > 10_000 {
        return Err(E::AdmLimitExceeded);
    }

    // Receipt timestamps precede commit. A read snapshot has no committed-through
    // boundary for this source, even when the requested window is past installation.
    serde_json::from_value(json!({
        "query_id": query.id,
        "filters": params,
        "metric_revision": revision("gold_sources_sinks"),
        "watermark": watermark,
        "completeness": Completeness::Partial,
        "context": context,
        "rows": rows,
    }))
    .map_err(|_| E::AdmInternal)
}

pub(crate) fn build_result(
    id: &str,
    params: &Value,
    watermark: Option<String>,
    context: EconomyContext,
    rows: Vec<Value>,
) -> Result<AnalyticsQueryResult, E> {
    // Retained receipts do not prove global historical coverage or revisions;
    // snapshots cover one instant, not the requested historical window.
    serde_json::from_value(json!({
        "query_id":id,"filters":params,"metric_revision":revision(id),
        "watermark":watermark,"completeness":"PARTIAL","context":context,"rows":rows
    }))
    .map_err(|_| E::AdmInternal)
}
fn checked_rows(records: Vec<(Json<Value>, i64)>) -> Result<Vec<Value>, E> {
    if records.iter().any(|(_, total)| *total > 10000) {
        return Err(E::AdmLimitExceeded);
    }
    Ok(records.into_iter().map(|(Json(row), _)| row).collect())
}
pub(super) fn revision(id: &str) -> &'static str {
    match id {
        "gold_sources_sinks" => "adm-c2-fee-npc-item-and-coin-market-ledger-v2",
        "gold_supply" => "adm-c1-current-coins-bank-guild-item-and-coin-market-v2",
        "item_supply_by_type" => "adm-c1-current-live-plus-stash-canonical-types-v1",
        "top_wealth" => WEALTH_METRIC_REVISION,
        "market_price_series" => "adm-c1-retained-executions-discrete-lower-median-v1",
        "market_volume" => "adm-c1-retained-executions-dedup-settlement-v1",
        _ => "adm-c1-retained-npc-actual-units-v1",
    }
}
