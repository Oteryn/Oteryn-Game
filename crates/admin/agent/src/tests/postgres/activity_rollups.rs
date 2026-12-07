use super::*;

#[test]
fn postgres_activity_reads_rollups_as_reader_and_enforces_world_scope() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(activity_reads)
}

async fn activity_reads(owner: &sqlx::PgPool) -> Result<(), WireError> {
    let mut install = owner.begin().await?;
    for sql in [
        include_str!("../../../../analytics-worker/migrations/foundation.sql"),
        include_str!("../../../../analytics-worker/migrations/activity.sql"),
    ] {
        sqlx::raw_sql(sql).execute(&mut *install).await?;
    }
    install.commit().await?;
    let reader = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_analytics_reader")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(owner.connect_options().as_ref().clone())
        .await?;
    let world = uuid::Uuid::now_v7();
    let other_world = uuid::Uuid::now_v7();
    let bucket: i64 = 20_799 * 86_400_000;
    assert_eq!(bucket % 86_400_000, 0);
    for (which, value) in [(world, 3_i64), (other_world, 91)] {
        sqlx::query("INSERT INTO analytics_rollup.activity
            (world_id,grain_ms,bucket_ms,online,peak,dau,session_count,session_duration_ms,length_bins)
            VALUES ($1,86400000,$2,$3,$3,$3,1,3000,ARRAY[1,0,0,0,0]::bigint[])")
            .bind(which).bind(bucket).bind(value).execute(owner).await?;
    }
    sqlx::query("INSERT INTO analytics_rollup.queue_drops VALUES ($1,86400000,$2,1,2,3)")
        .bind(world)
        .bind(bucket)
        .execute(owner)
        .await?;
    assert!(
        sqlx::query("SELECT operational_id FROM analytics_private.identity_map")
            .fetch_all(&reader)
            .await
            .is_err()
    );
    let mut req = request()?;
    req.operation = Operation::AnalyticsQuery.name().into();
    req.operation_version = 2;
    req.target.world_id = Some(world.to_string());
    let stamp = |ms| -> Result<String, WireError> {
        Ok(time::OffsetDateTime::from_unix_timestamp(ms / 1000)?
            .format(&time::format_description::well_known::Rfc3339)?)
    };
    let allowed = vec![world.to_string()];
    for (metric, wanted) in [
        ("players_online", "3"),
        ("ccu_peak", "3"),
        ("dau", "3"),
        ("session_length", "3000"),
        ("queue_drops", "6"),
    ] {
        req.params = json!({
            "query_id": metric, "params": {}, "grain": "day", "from": stamp(bucket)?,
            "to": stamp(bucket + 86_400_000)?
        });
        let result = crate::read::activity::execute_on(
            &reader,
            Operation::AnalyticsQuery,
            &req,
            &allowed,
            tokio::time::Instant::now() + std::time::Duration::from_secs(5),
        )
        .await
        .map_err(code)?;
        let body = serde_json::to_value(result)?;
        Operation::AnalyticsQuery.validate_versioned_result(2, &body)?;
        assert_eq!(body["rows"][0]["value"], wanted);
        assert_eq!(body["rows"].as_array().ok_or("activity rows")?.len(), 1);
        assert_eq!(body["completeness"], "PARTIAL");
        if metric == "session_length" {
            assert_eq!(
                body["rows"][0]["length_bins"],
                json!(["1", "0", "0", "0", "0"])
            );
        }
    }
    req.operation = Operation::AnalyticsCatalog.name().into();
    req.operation_version = 1;
    req.params = json!({});
    let result = crate::read::activity::execute_on(
        &reader,
        Operation::AnalyticsCatalog,
        &req,
        &allowed,
        tokio::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .await
    .map_err(code)?;
    let result = serde_json::to_value(result)?;
    Operation::AnalyticsCatalog.validate_result(&result)?;
    let metrics = result["metrics"].as_array().ok_or("catalog metrics")?;
    assert!(
        metrics
            .iter()
            .any(|metric| metric["query_id"] == "queue_drops")
    );
    assert!(
        metrics
            .iter()
            .any(|metric| metric["query_id"] == "gold_supply")
    );

    req.target.world_id = Some(other_world.to_string());
    assert!(matches!(
        crate::read::activity::execute_on(
            &reader,
            Operation::AnalyticsCatalog,
            &req,
            &allowed,
            tokio::time::Instant::now() + std::time::Duration::from_secs(5)
        )
        .await,
        Err(ErrorCode::AdmTargetNotFound)
    ));
    reader.close().await;
    Ok(())
}
