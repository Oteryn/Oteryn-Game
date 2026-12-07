use crate::item_transfer_postgres_cases::{Database, TestResult, configured_admin, id, runtime};
use oteryn_analytics_worker::{Worker, WorkerError};
use serde_json::{Value, json};
use sqlx::{Connection, PgPool, postgres::PgPoolOptions, types::Uuid};

fn uuid(seed: u8) -> Uuid {
    Uuid::from_bytes(id(seed))
}

fn event(minute: i64, event_id: u8, generation: u64, kind: &str, payload: Value) -> Value {
    json!({
        "version": 1,
        "event_id": uuid(event_id),
        "occurred_at_ms": minute + i64::from(event_id),
        "kind": kind,
        "actor": {"account_id": uuid(5), "character_id": uuid(6)},
        "session": {"game_session_id": uuid(7), "generation": generation.to_string()},
        "payload": payload
    })
}

async fn publish(runtime: &PgPool, stream: Uuid, batch: Value) -> TestResult {
    let accepted: bool =
        sqlx::query_scalar("SELECT game_analytics_spool.append($1, $2, 0, 0, NULL, false)")
            .bind(stream)
            .bind(batch)
            .fetch_one(runtime)
            .await?;
    assert!(accepted);
    Ok(())
}

async fn scenario(game: &Database, analytics: &Database) -> TestResult {
    let producer = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_runtime")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&game.url)
        .await?;
    let source = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_analytics_spool_reader")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&game.url)
        .await?;
    let writer = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_analytics_writer")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&analytics.url)
        .await?;
    let inspector = PgPool::connect(&analytics.url).await?;
    let minute: i64 = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM clock_timestamp()) / 60)::bigint * 60000 - 60000",
    )
    .fetch_one(&inspector)
    .await?;
    let event = |id, generation, kind: &str, payload| event(minute, id, generation, kind, payload);
    let stream = uuid(1);
    sqlx::query("SELECT game_analytics_spool.register($1, $2, $3, $4)")
        .bind(stream)
        .bind(uuid(2))
        .bind(uuid(3))
        .bind(uuid(4))
        .execute(&producer)
        .await?;
    let game_owner = PgPool::connect(&game.url).await?;
    sqlx::query("UPDATE game_analytics_spool.streams SET registered_at = to_timestamp($1::bigint::double precision / 1000) WHERE stream_id = $2")
        .bind(minute)
        .bind(stream)
        .execute(&game_owner)
        .await?;
    assert!(
        sqlx::query("SELECT envelope FROM game_analytics_spool.events")
            .fetch_all(&producer)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("SELECT operational_id FROM analytics_private.identity_map")
            .fetch_all(&writer)
            .await
            .is_err()
    );

    let starts = json!([
        event(11, 1, "SESSION_STARTED", json!({"client_version": "1.2.3"})),
        event(12, 2, "SESSION_STARTED", json!({"client_version": null})),
    ]);
    publish(&producer, stream, starts.clone()).await?;
    publish(&producer, stream, starts.clone()).await?;

    let worker = Worker::new(source.clone(), writer.clone(), [4; 32], 1)
        .await
        .map_err(|err| format!("{err:?}"))?;
    worker.poll(None).await.map_err(|err| format!("{err:?}"))?;
    // Replay after pruning, which can happen if the publisher lost the commit
    // acknowledgement. Transport progresses again, while the facts stay unique.
    publish(&producer, stream, starts).await?;
    let death = event(
        13,
        2,
        "PLAYER_DIED",
        json!({"level": 7, "cause": "CREATURE"}),
    );
    let end = event(
        14,
        1,
        "SESSION_ENDED",
        json!({"duration_ms": 3, "reason": "REPLACED"}),
    );
    publish(&producer, stream, json!([death, end])).await?;

    sqlx::query("REVOKE INSERT ON analytics_internal.fact_death FROM oteryn_analytics_writer")
        .execute(&inspector)
        .await?;
    assert!(
        matches!(worker.poll(None).await, Err(WorkerError::Database(Some(code))) if code == "42501")
    );
    let checkpoint: i64 =
        sqlx::query_scalar("SELECT sequence FROM analytics_internal.spool_checkpoint")
            .fetch_one(&inspector)
            .await?;
    let acknowledged: i64 =
        sqlx::query_scalar("SELECT acknowledged FROM game_analytics_spool.streams")
            .fetch_one(&source)
            .await?;
    assert_eq!((checkpoint, acknowledged), (2, 2));
    sqlx::query("GRANT INSERT ON analytics_internal.fact_death TO oteryn_analytics_writer")
        .execute(&inspector)
        .await?;

    worker.poll(None).await.map_err(|err| format!("{err:?}"))?;
    let sessions: Vec<(Option<String>, Option<i64>, Uuid, Uuid)> = sqlx::query_as(
        "SELECT client_version, duration_ms, account_actor_id, character_actor_id
         FROM analytics_internal.fact_session ORDER BY started_at_ms",
    )
    .fetch_all(&inspector)
    .await?;
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].0.as_deref(), Some("1.2.3"));
    assert_eq!((sessions[0].1, sessions[1].1), (Some(3), None));
    assert_eq!(sessions[0].2, sessions[1].2);
    assert_ne!(sessions[0].2, uuid(5));
    assert_ne!(sessions[0].3, uuid(6));
    let deaths: i64 = sqlx::query_scalar("SELECT count(*) FROM analytics_internal.fact_death")
        .fetch_one(&inspector)
        .await?;
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM game_analytics_spool.events")
        .fetch_one(&source)
        .await?;
    assert_eq!((deaths, pending), (1, 0));
    let nested = (0..130).fold(Value::Null, |inner, _| Value::Array(vec![inner]));
    let invalid = event(15, 2, "PLAYER_DIED", nested);
    let mut unsupported = event(16, 2, "PLAYER_DIED", Value::Null);
    unsupported["version"] = json!(2);
    publish(&producer, stream, json!([invalid, unsupported])).await?;
    for _ in 0..2 {
        let closed: bool = sqlx::query_scalar(
            "SELECT game_analytics_spool.append($1, '[]'::jsonb, 1, 2, $2, true)",
        )
        .bind(stream)
        .bind(minute + 60_000)
        .fetch_one(&producer)
        .await?;
        assert!(closed);
    }
    assert!(
        sqlx::query("SELECT game_analytics_spool.append($1, '[]'::jsonb, 2, 2, NULL, true)")
            .bind(stream)
            .execute(&producer)
            .await
            .is_err()
    );
    worker.poll(None).await.map_err(|err| format!("{err:?}"))?;
    let progress: (i64, i64, i64, Option<i64>, bool, i64, i64) = sqlx::query_as(
        "SELECT queue_full, spool_full, publish_failed, observed_through_ms, closed, invalid, unsupported
         FROM analytics_rollup.ingestion_progress",
    )
    .fetch_one(&inspector)
    .await?;
    assert_eq!(progress, (1, 0, 2, Some(minute + 60_000), true, 1, 1));
    sqlx::query("UPDATE game_analytics_spool.economy_capture SET enabled_from = clock_timestamp()")
        .execute(&game_owner)
        .await?;
    sqlx::query(
        "INSERT INTO game_gold_movements
            (world_id, source, direction, operation_id, character_id, account_id, total_gold_units, bank_debit_gold_units)
         VALUES ($1, 'FEE', 'SINK', $2, $3, $4, 37, 11)",
    )
    .bind(uuid(3))
    .bind(uuid(25))
    .bind(uuid(6))
    .bind(uuid(5))
    .execute(&game_owner)
    .await?;

    for _ in 0..2 {
        worker
            .poll(Some(stream))
            .await
            .map_err(|err| format!("{err:?}"))?;
    }
    let bucket: (i64, i64, i64, String) = sqlx::query_as(
        "SELECT online, peak, session_count, session_duration_ms::text
         FROM analytics_rollup.activity WHERE world_id=$1 AND grain_ms=60000 AND bucket_ms=$2",
    )
    .bind(uuid(3))
    .bind(minute)
    .fetch_one(&inspector)
    .await?;
    assert_eq!(bucket, (0, 2, 1, "3".into()));
    let total: String = sqlx::query_scalar(
        "SELECT units::text FROM analytics_rollup.economy
         WHERE world_id=$1 AND grain_ms=86400000 AND kind='currency'
           AND dimension='FEE' AND direction='SINK'",
    )
    .bind(uuid(3))
    .fetch_one(&inspector)
    .await?;
    assert_eq!(total, "37");
    let source_pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_analytics_spool.economy_events")
            .fetch_one(&source)
            .await?;
    assert_eq!(source_pending, 0);
    assert!(matches!(
        Worker::new(source, writer, [5; 32], 1).await,
        Err(WorkerError::EpochMismatch)
    ));
    eprintln!("ADM-G8 PostgreSQL spool, role, replay and session assertions reached");
    Ok(())
}

#[test]
fn spool_rollups_preserve_generation_and_acknowledge_only_committed_evidence() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result = runtime().and_then(|rt| {
                rt.block_on(async move {
                    let game = Database::create(admin.clone(), "g8_game").await?;
                    let (analytics, mut conn) =
                        Database::create_unmigrated(admin, "g8_analytics").await?;
                    let result = async {
                        let mut install = conn.begin().await?;
                        for ddl in [
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/foundation.sql"),
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/economy.sql"),
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/telemetry_partitions.sql"),
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/activity.sql"),
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/retention.sql"),
                        ] {
                            sqlx::raw_sql(ddl).execute(&mut *install).await?;
                        }
                        install.commit().await?;
                        scenario(&game, &analytics).await
                    }
                    .await;
                    let _ = conn.close().await;
                    let analytics_cleanup = analytics.cleanup().await;
                    let game_cleanup = game.cleanup().await;
                    result.and(analytics_cleanup).and(game_cleanup)
                })
            });
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "analytics spool scenario panicked")??;
    Ok(())
}
