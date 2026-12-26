//! Optional writer for ADM-G8 migration 3669. It owns no gameplay holder.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sqlx::types::{Json, Uuid};
use tokio::task::JoinHandle;
use tokio::time::{self, MissedTickBehavior};

use crate::durability::DurabilityRoot;
use crate::gameplay_transport::analytics_spool::{
    AnalyticsSpool, AnalyticsSpoolDrain, StreamScope,
};

const MAX_BATCH: usize = 1000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn start(
    root: &DurabilityRoot,
    scope: StreamScope,
) -> Option<(Arc<AnalyticsSpool>, JoinHandle<()>)> {
    if std::env::var_os("OTERYN_ANALYTICS_SPOOL_ENABLED").as_deref()
        != Some(std::ffi::OsStr::new("1"))
    {
        return None;
    }
    // Use the same verified runtime endpoint options as the detached chat
    // relay, with one separate connection and no gameplay holder checkout.
    let pool = root.slot_member().pool(
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(REQUEST_TIMEOUT),
        root.chat_relay_connect_options()?,
    );
    let (spool, drain) = AnalyticsSpool::bounded(scope)?;
    let publisher = oteryn_task_supervisor::spawn_lifecycle_supervised(
        "node.analytics_spool",
        None,
        publish(pool, drain),
    );
    Some((Arc::new(spool), publisher))
}

pub(super) async fn finish(mut publisher: JoinHandle<()>) {
    if time::timeout(Duration::from_secs(10), &mut publisher)
        .await
        .is_err()
    {
        publisher.abort();
    }
}

async fn publish(pool: PgPool, mut drain: AnalyticsSpoolDrain) {
    let scope = drain.scope;
    let mut registration = time::interval(Duration::from_secs(5));
    registration.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        registration.tick().await;
        let register = sqlx::query("SELECT game_analytics_spool.register($1, $2, $3, $4)")
            .bind(drain.stream_id)
            .bind(Uuid::from_bytes(*scope.node_id.as_bytes()))
            .bind(Uuid::from_bytes(*scope.world_id.as_bytes()))
            .bind(Uuid::from_bytes(*scope.channel_id.as_bytes()))
            .execute(&pool);
        match time::timeout(REQUEST_TIMEOUT, register).await {
            Ok(Ok(_)) => break,
            _ if drain.events.is_closed() => return,
            _ => {}
        }
    }

    let period = Duration::from_secs(60);
    let mut heartbeat = time::interval_at(time::Instant::now() + period, period);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut batch = Vec::with_capacity(MAX_BATCH);
    let mut abandoned = 0u64;
    let empty = serde_json::Value::Array(Vec::new());
    loop {
        tokio::select! {
            count = drain.events.recv_many(&mut batch, MAX_BATCH) => {
                if count == 0 {
                    break;
                }
                let settled = match serde_json::to_value(&batch) {
                    Ok(events) => append(&pool, &drain, &events, abandoned, false).await,
                    Err(_) => false,
                };
                if !settled {
                    abandoned = abandoned.saturating_add(count as u64);
                }
                batch.clear();
            }
            _ = heartbeat.tick() => {
                abandoned = publish_minutes(&pool, &drain, abandoned, false).await;
                append(&pool, &drain, &empty, abandoned, false).await;
            }
        }
    }
    abandoned = publish_minutes(&pool, &drain, abandoned, true).await;
    append(&pool, &drain, &empty, abandoned, true).await;
}

/// Send the kills and the loot of the minutes that are over. What cannot be sent is lost and
/// counted in the returned `abandoned`.
async fn publish_minutes(
    pool: &PgPool,
    drain: &AnalyticsSpoolDrain,
    mut abandoned: u64,
    is_last: bool,
) -> u64 {
    for batch in drain.closed_minutes(is_last).chunks(MAX_BATCH) {
        let settled = match serde_json::to_value(batch) {
            Ok(events) => append(pool, drain, &events, abandoned, false).await,
            Err(_) => false,
        };
        if !settled {
            abandoned = abandoned.saturating_add(batch.len() as u64);
        }
    }
    abandoned
}

async fn append(
    pool: &PgPool,
    drain: &AnalyticsSpoolDrain,
    events: &serde_json::Value,
    abandoned: u64,
    close: bool,
) -> bool {
    let drops = drain.local_drops();
    let queue_full = i64::try_from(drops.queue_full).unwrap_or(i64::MAX);
    let publish_failed =
        i64::try_from(drops.publish_failed.saturating_add(abandoned)).unwrap_or(i64::MAX);
    for _ in 0..2 {
        let append = sqlx::query_scalar::<_, bool>(
            "SELECT game_analytics_spool.append($1, $2, $3, $4, $5, $6)",
        )
        .bind(drain.stream_id)
        .bind(Json(events))
        .bind(queue_full)
        .bind(publish_failed)
        .bind(None::<i64>)
        .bind(close)
        .fetch_one(pool);
        // Both success values settle the batch. SQL owns capacity rejection
        // accounting, including the replay of an unacknowledged rejection.
        match time::timeout(REQUEST_TIMEOUT, append).await {
            Ok(Ok(_)) => return true,
            Ok(Err(sqlx::Error::Database(_))) => return false,
            Ok(Err(_)) | Err(_) => {}
        }
    }
    false
}
