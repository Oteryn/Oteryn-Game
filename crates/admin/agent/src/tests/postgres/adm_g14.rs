use super::read_executors::{OTHER_WORLD, WORLD};
use super::*;
use crate::policy::OperationPolicy;
use serde_json::Value;

const PARAMS: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.params.json"
);

#[tokio::test]
async fn kills_by_creature_is_disabled_by_default() -> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    configure(&mut agent.config, &mut agent.policy);
    let request = kill_request(serde_json::from_str(PARAMS)?)?;
    let response = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        response.error.map(|detail| (detail.code, detail.retryable)),
        Some((ErrorCode::AdmUnknownOperation, false))
    );
    assert!(response.result.is_none());
    Ok(())
}

fn kill_request(params: Value) -> Result<Request, WireError> {
    let mut r = request()?;
    let id = uuid::Uuid::now_v7();
    r.request_id = id.to_string();
    r.admin_operation_id.clone_from(&r.request_id);
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
    r.operation = "analytics.query".into();
    r.actor.permission = "game.analytics.read".into();
    r.target.world_id = Some(WORLD.into());
    r.params = params;
    resign(&mut r)?;
    Ok(r)
}

const RESULT: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.result.json"
);
const INVALID_PARAMS: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.invalid-params.json"
);

#[tokio::test]
async fn kills_by_creature_refuses_invalid_inputs_and_ungranted_scope() -> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    configure(&mut agent.config, &mut agent.policy);
    agent.config.analytics_combat_kills_enabled = true;

    let invalid = kill_request(serde_json::from_str(INVALID_PARAMS)?)?;
    let mut wrong_day = kill_request(serde_json::from_str(PARAMS)?)?;
    wrong_day.params["from"] = json!("2026-11-04T03:00:00Z");
    let mut wrong_grain = kill_request(serde_json::from_str(PARAMS)?)?;
    wrong_grain.params["grain"] = json!("hour");
    let mut unknown_world = kill_request(serde_json::from_str(PARAMS)?)?;
    unknown_world.target.world_id = Some(OTHER_WORLD.into());
    let mut forbidden = kill_request(serde_json::from_str(PARAMS)?)?;
    forbidden.actor.permission = "game.ops.read".into();
    let mut expired = kill_request(serde_json::from_str(PARAMS)?)?;
    expired.issued_at = "2026-11-05T11:59:00Z".into();
    expired.expires_at = "2026-11-05T12:00:00Z".into();
    let mut dry_run = kill_request(serde_json::from_str(PARAMS)?)?;
    dry_run.dry_run = true;
    let mut preview = kill_request(serde_json::from_str(PARAMS)?)?;
    preview.params["preview_digest"] = json!("stale");
    let unavailable = kill_request(serde_json::from_str(PARAMS)?)?;

    use ErrorCode::*;
    for (mut request, expected) in [
        (invalid, AdmInvalidParams),
        (wrong_day, AdmInvalidParams),
        (wrong_grain, AdmInvalidParams),
        (unknown_world, AdmForbidden),
        (forbidden, AdmForbidden),
        (expired, AdmExpired),
        (dry_run, AdmInvalidParams),
        (preview, AdmInvalidParams),
        (unavailable, AdmTargetUnavailable),
    ] {
        resign(&mut request)?;
        let response = agent.process(&request).await.map_err(code)?;
        assert!(response.result.is_none());
        assert!(response.dry_run_preview.is_none());
        assert_eq!(
            response.error.map(|detail| (detail.code, detail.retryable)),
            Some((expected, expected.retryable()))
        );
    }
    Ok(())
}

#[tokio::test]
async fn kills_by_creature_replay_requires_current_grant_and_matching_binding()
-> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    configure(&mut agent.config, &mut agent.policy);
    agent.config.analytics_combat_kills_enabled = true;
    let mut request = kill_request(serde_json::from_str(PARAMS)?)?;
    let rule = &agent.policy.operations[Operation::AnalyticsQuery.name()];
    let binding = digest(&(
        &request.operation,
        request.operation_version,
        &request.target,
        &request.actor.admin_id,
        &rule.worlds,
        &agent.config.worlds,
        &agent.config.nodes,
        digest(&request.params)?,
    ))?;
    let mut recorded = response(&request);
    recorded.result = Some(serde_json::from_str(RESULT)?);
    recorded.signature = sign(&recorded, &key())?;
    agent
        .store
        .finish(
            &request,
            &binding,
            &recorded,
            NOW,
            tokio::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .await
        .map_err(|error| format!("{error:?}"))?;

    let retained = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        serde_json::to_value(retained)?,
        serde_json::to_value(recorded)?
    );

    request.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    request.params["params"]["creature_type_id"] = Value::Null;
    resign(&mut request)?;
    let conflict = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        conflict.error.map(|detail| detail.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );
    assert!(conflict.result.is_none());

    request.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    request.params = serde_json::from_str(PARAMS)?;
    resign(&mut request)?;
    agent
        .policy
        .operations
        .remove(Operation::AnalyticsQuery.name());
    let forbidden = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        forbidden.error.map(|detail| detail.code),
        Some(ErrorCode::AdmForbidden)
    );
    assert!(forbidden.result.is_none());
    Ok(())
}

#[test]
fn postgres_kills_by_creature_scopes_rollup_and_retains_exact_receipt() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(pg_combat_query)
}

async fn pg_combat_query(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let today: i64 =
        sqlx::query_scalar("SELECT extract(epoch FROM date_trunc('day', now(), 'UTC'))::bigint")
            .fetch_one(pool)
            .await?;
    let observed = today - 86_400;
    let erased = observed - 86_400;
    let mut expected: Value = serde_json::from_str(RESULT)?;
    let rat = expected["rows"][0]["creature_type_id"]
        .as_str()
        .ok_or("missing creature")?;
    let count = expected["rows"][0]["kills"]
        .as_str()
        .ok_or("missing count")?;
    for world in [WORLD, OTHER_WORLD] {
        sqlx::query(
            "INSERT INTO game_statistics_kill_worlds (world_id, coverage_from_ms)
             VALUES ($1::uuid, $2::bigint * 1000)",
        )
        .bind(world)
        .bind(erased)
        .execute(pool)
        .await?;
    }
    for (world, day, creature, kills, gone) in [
        (WORLD, observed, rat, count, false),
        (WORLD, observed, "oteryn:creature.bat", "17", false),
        (OTHER_WORLD, observed, rat, "19", false),
        (WORLD, today, rat, "23", false),
        (WORLD, erased, rat, "29", true),
    ] {
        sqlx::query(
            "INSERT INTO game_statistics_kill_days(world_id, day_start, erased)
             VALUES ($1::uuid, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(world)
        .bind(day)
        .bind(gone)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_statistics_creature_daily_kills(world_id, day_start, creature_key, boss, killed)
             VALUES ($1::uuid, $2, $3, false, $4::text::numeric)",
        )
        .bind(world)
        .bind(day)
        .bind(creature)
        .bind(kills)
        .execute(pool)
        .await?;
    }
    let read_pool = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_read")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let raw_read: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(current_user, 'game_statistics_creature_deaths', 'SELECT')",
    )
    .fetch_one(&read_pool)
    .await?;
    assert!(!raw_read);

    let base = crate::tests::channel::agent()?;
    let mut agent = crate::channel::Agent {
        store: PostgresStore { pool: pool.clone() },
        read_pool: Some(read_pool),
        config: base.config,
        policy: base.policy,
        transport: base.transport,
        signing_key: base.signing_key,
        clock: base.clock,
    };
    configure(&mut agent.config, &mut agent.policy);
    agent.config.analytics_combat_kills_enabled = true;
    let boundary = |seconds| {
        time::OffsetDateTime::from_unix_timestamp(seconds)?
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(WireError::from)
    };
    agent.config.analytics_worlds.insert(
        WORLD.into(),
        crate::config::AnalyticsContext {
            launched_at: boundary(observed)?,
            ruleset_revision: expected["context"]["ruleset_revision"]
                .as_str()
                .ok_or("ruleset")?
                .into(),
            content_revision: expected["context"]["content_revision"]
                .as_str()
                .ok_or("content")?
                .into(),
        },
    );
    expected["filters"]["from"] = json!(boundary(erased)?);
    expected["filters"]["to"] = json!(boundary(today)?);
    expected["rows"][0]["bucket_start"] = json!(boundary(observed)?);
    let mut request = kill_request(expected["filters"].clone())?;

    let response = agent.process(&request).await.map_err(code)?;
    let response_body = serde_json::to_value(response)?;
    assert_eq!(response_body["result"], expected);
    let ledger_id = response_body["game_ledger_id"]
        .as_str()
        .ok_or("missing ledger id")?;
    let (persisted,): (Value,) = sqlx::query_as(
        "SELECT i.result FROM admin_idempotency i JOIN admin_command_ledger l USING (admin_operation_id)
         WHERE l.ledger_id = $1::uuid AND i.admin_operation_id = $2::uuid AND l.status = 'succeeded'",
    )
    .bind(ledger_id)
    .bind(&request.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(persisted, response_body);

    let duplicate_nonce = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        duplicate_nonce.error.map(|detail| detail.code),
        Some(ErrorCode::AdmReplay)
    );
    request.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    resign(&mut request)?;
    let replay = agent.process(&request).await.map_err(code)?;
    assert_eq!(serde_json::to_value(replay)?, response_body);
    request.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    request.params["params"]["creature_type_id"] = Value::Null;
    resign(&mut request)?;
    let conflict = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        conflict.error.map(|detail| detail.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );
    assert!(conflict.result.is_none());
    sqlx::query(
        "ALTER TABLE admin_command_ledger ADD CONSTRAINT test_fail_success
         CHECK (status <> 'succeeded') NOT VALID",
    )
    .execute(pool)
    .await?;
    let rejected = kill_request(expected["filters"].clone())?;
    let failed = agent.process(&rejected).await.map_err(code)?;
    assert_eq!(
        failed.error.map(|detail| detail.code),
        Some(ErrorCode::AdmInternal)
    );
    assert!(failed.result.is_none());
    let leaked_receipt: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM admin_idempotency WHERE admin_operation_id = $1::uuid)",
    )
    .bind(&rejected.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert!(
        !leaked_receipt,
        "receipt survived failure of its ledger append"
    );
    eprintln!("ADM_G14_PG_EXECUTED: scoped rollup, durable receipt and exact replay");
    Ok(())
}

fn configure(config: &mut crate::config::Config, policy: &mut crate::policy::Policy) {
    let op = Operation::AnalyticsQuery;
    config.worlds = vec![WORLD.into(), OTHER_WORLD.into()];
    policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: RiskClass::R0,
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
}
