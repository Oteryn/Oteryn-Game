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

/// The counts of `minute` reach the sums of the day once, also when their events come again.
async fn minute_counts_are_summed_once(
    producer: &PgPool,
    inspector: &PgPool,
    worker: &Worker,
    (stream, minute): (Uuid, i64),
) -> TestResult {
    let count = |event_id: u8, kind: &str, payload: Value| {
        json!({
            "version": 1,
            "event_id": uuid(event_id),
            "occurred_at_ms": minute,
            "kind": kind,
            "actor": null,
            "session": null,
            "payload": payload
        })
    };
    let rat = "oteryn:creature.rat";
    let gold = "oteryn:item.tibia.i3031";
    let kills = |id, n: i64| {
        count(
            id,
            "CREATURE_KILL_AGG",
            json!({"creature_key": rat, "count": n}),
        )
    };
    let drops = |id, n: i64| {
        let payload = json!({"creature_key": rat, "item_key": gold, "count": n});
        count(id, "LOOT_DROP_AGG", payload)
    };
    let batch = json!([kills(17, 2), drops(18, 7), drops(19, 5)]);
    for _ in 0..2 {
        publish(producer, stream, batch.clone()).await?;
        worker.poll(None).await.map_err(|err| format!("{err:?}"))?;
    }
    let sums: (String, String, bool) = sqlx::query_as(
        "SELECT k.kills::text, d.units::text, k.day_ms = $2 / 86400000 * 86400000 AND d.day_ms = k.day_ms
           FROM analytics_rollup.creature_kills k JOIN analytics_rollup.loot_drops d USING (world_id, creature_key)
          WHERE world_id = $1 AND creature_key = 'oteryn:creature.rat'
            AND d.item_key = 'oteryn:item.tibia.i3031'",
    )
    .bind(uuid(3))
    .bind(minute)
    .fetch_one(inspector)
    .await?;
    assert_eq!(sums, ("2".into(), "12".into(), true));
    Ok(())
}

async fn custody_and_market_fixture(game: &PgPool, world: Uuid, at_ms: i64) -> TestResult {
    let mut tx = game.begin().await?;
    // Isolated retained source fixture. Keep the actual projection triggers
    // active while bypassing the unrelated Game admission/settlement guards.
    sqlx::raw_sql(
        "ALTER TABLE game_item_instances ENABLE ALWAYS TRIGGER adm_analytics_item_delta;
         ALTER TABLE game_market_history ENABLE ALWAYS TRIGGER adm_analytics_market;
         SET LOCAL session_replication_role = replica;",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_instances
            (item_instance_id, world_id, definition_family, definition_production_key,
             definition_revision_ref, quantity, lifecycle, minted_transaction_id)
         VALUES ($1,$2,'Item','oteryn:item.tibia.i3031','fixture',5,1,$3)",
    )
    .bind(uuid(26))
    .bind(world)
    .bind(uuid(27))
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_item_instances SET quantity=3 WHERE item_instance_id=$1")
        .bind(uuid(26))
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_market_offers
            (offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,
             piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold)
         VALUES ($1,$2,'oteryn:item.tibia.i3031','fixture',2,$3,$4,17,10,8,$5,$5+2592000000000,1,0,0)",
    )
    .bind(uuid(28)).bind(world).bind(uuid(5)).bind(uuid(6)).bind(at_ms * 1000)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_market_settlements
            (transaction_id,offer_id,world_id,account_id,kind,fee,escrow_delta,moved_units,occurred_at_us)
         VALUES ($1,$2,$3,$4,2,0,0,2,$5)",
    )
    .bind(uuid(29)).bind(uuid(28)).bind(world).bind(uuid(5)).bind(at_ms * 1000)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_market_history(transaction_id,character_id,offer_id,amount,price,occurred_at_us)
         VALUES ($1,$2,$4,2,17,$5),($1,$3,$4,2,17,$5)",
    )
    .bind(uuid(29)).bind(uuid(6)).bind(uuid(30)).bind(uuid(28)).bind(at_ms * 1000)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn held_death_expires_on_release(
    analytics: &PgPool,
    stream: Uuid,
    recent: i64,
) -> TestResult {
    let old_day = recent / 86_400_000 * 86_400_000 - 91 * 86_400_000;
    sqlx::query("SELECT analytics_internal.make_telemetry_day($1)")
        .bind(old_day)
        .execute(analytics)
        .await?;
    sqlx::query(
        "INSERT INTO analytics_internal.fact_death
            (stream_id,event_id,occurred_at_ms,character_actor_id,level,cause)
         VALUES ($1,$2,$4,uuidv7(),7,'CREATURE'),($1,$3,$4+10,uuidv7(),7,'CREATURE')",
    )
    .bind(stream)
    .bind(uuid(31))
    .bind(uuid(32))
    .bind(old_day)
    .execute(analytics)
    .await?;
    sqlx::query(
        "INSERT INTO analytics_private.legal_hold(hold_id,world_id,from_ms,to_ms,reason,placed_by)
         VALUES ($1,$2,$3,$3+1,'expiry fixture','fixture-admin')",
    )
    .bind(uuid(33))
    .bind(uuid(3))
    .bind(old_day)
    .execute(analytics)
    .await?;
    for expected in [vec![uuid(31)], vec![]] {
        sqlx::raw_sql(
            "UPDATE analytics_internal.retention_schedule SET next_at=now();
                       SELECT analytics_internal.run_retention();",
        )
        .execute(analytics)
        .await?;
        let remaining: Vec<Uuid> = sqlx::query_scalar(
            "SELECT event_id FROM analytics_internal.fact_death WHERE occurred_at_ms < $1",
        )
        .bind(recent)
        .fetch_all(analytics)
        .await?;
        assert_eq!(remaining, expected);
        if !expected.is_empty() {
            sqlx::query(
                "UPDATE analytics_private.legal_hold SET released_at=clock_timestamp(), released_by='fixture-admin'
                 WHERE hold_id=$1",
            )
            .bind(uuid(33)).execute(analytics).await?;
        }
    }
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
    minute_counts_are_summed_once(&producer, &inspector, &worker, (stream, minute)).await?;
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

    custody_and_market_fixture(&game_owner, uuid(3), minute).await?;
    sqlx::query(
        "REVOKE INSERT ON analytics_internal.fact_market_trade FROM oteryn_analytics_writer",
    )
    .execute(&inspector)
    .await?;
    assert!(matches!(
        worker.poll(Some(stream)).await,
        Err(WorkerError::Database(Some(code))) if code == "42501"
    ));
    let pending_after_rollback: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_analytics_spool.economy_events")
            .fetch_one(&source)
            .await?;
    assert_eq!(pending_after_rollback, 4);
    sqlx::query("GRANT INSERT ON analytics_internal.fact_market_trade TO oteryn_analytics_writer")
        .execute(&inspector)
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
    let values: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT kind, units::text, trade_gold::text FROM analytics_rollup.economy
         WHERE world_id=$1 AND grain_ms=86400000 AND kind IN ('item','market')
         ORDER BY kind",
    )
    .bind(uuid(3))
    .fetch_all(&inspector)
    .await?;
    assert_eq!(
        values,
        vec![
            ("item".into(), "3".into(), "0".into()),
            ("market".into(), "2".into(), "34".into())
        ]
    );
    let lost: String = sqlx::query_scalar(
        "SELECT (queue_full + spool_full + publish_failed)::text FROM analytics_rollup.queue_drops
         WHERE world_id=$1 AND grain_ms=86400000",
    )
    .bind(uuid(3))
    .fetch_one(&inspector)
    .await?;
    assert_eq!(lost, "3");
    held_death_expires_on_release(&inspector, stream, minute).await?;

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
                            include_str!("../../../../../crates/admin/analytics-worker/migrations/loot.sql"),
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
