use super::read_executors::{
    ACCOUNT, BAG, CHANNEL, CHARACTER, ITEM, NODE, OTHER_WORLD, SESSION, WORLD, fixture,
    validate_schema,
};
use super::*;
use crate::{config::AnalyticsContext, policy::OperationPolicy};
use serde_json::Value;

#[test]
fn postgres_phase_two_six_view_queries_and_atomic_ack() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(phase_two_cases)
}
async fn phase_two_cases(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    seed(pool).await?;
    let read_pool = PgPoolOptions::new()
        .max_connections(2)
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
    let base = crate::tests::channel::agent()?;
    let mut config = base.config;
    config.worlds = vec![WORLD.into()];
    config.nodes = vec![NODE.into()];
    config.analytics_worlds.insert(
        WORLD.into(),
        AnalyticsContext {
            launched_at: "2020-01-01T00:00:00Z".into(),
            ruleset_revision: "rules-test".into(),
            content_revision: "content-test".into(),
        },
    );
    let mut policy = base.policy;
    for op in [
        Operation::AdminLedgerQuery,
        Operation::AnalyticsQuery,
        Operation::OpsAlertsAck,
    ] {
        policy.operations.insert(
            op.name().into(),
            OperationPolicy {
                min_risk_class: op.minimum(),
                allowed_permissions: [op.permission().into()].into(),
                worlds: [WORLD.into()].into(),
            },
        );
    }
    let (from,to):(String,String)=sqlx::query_as("SELECT to_char(date_trunc('day',now()) AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),to_char((date_trunc('day',now())+interval '1 day') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')").fetch_one(pool).await?;
    let schemas = schemas()?;
    for (id, filters) in [
        ("gold_supply", json!({})),
        ("item_supply_by_type", json!({"item_type_id":3031})),
        ("market_price_series", json!({"item_type_id":2854})),
        ("market_volume", json!({"item_type_id":2854})),
        (
            "npc_trade_flow",
            json!({"item_type_id":2854,"npc_type_id":"npc.test"}),
        ),
        ("top_wealth", json!({"limit":100})),
    ] {
        let mut r = request()?;
        r.operation = Operation::AnalyticsQuery.name().into();
        r.target = serde_json::from_value(json!({"world_id":WORLD}))?;
        r.params = json!({"query_id":id,"params":filters,"from":from,"to":to,"grain":"day"});
        let result = crate::read::execute(
            Operation::AnalyticsQuery,
            &r,
            (&config, &policy, &crate::tests::key()),
            Some(&read_pool),
            None,
            tokio::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .await
        .map_err(code)?;
        let result = serde_json::to_value(result)?;
        let schema: Value =
            serde_json::from_str(&schemas[&format!("analytics.query.{id}.result.schema.json")])?;
        validate_schema(&schema, &schema, &result);
        assert_eq!(result["completeness"], "PARTIAL");
        assert_eq!(result["context"]["ruleset_revision"], "rules-test");
        let date = from.get(..10).ok_or("missing UTC date")?;
        match id {
            "gold_supply" => assert_eq!(result["rows"][0]["gold"], "97"), // 4 coins+50 bank+20 escrow+10 guild+13 claim
            "item_supply_by_type" => assert_eq!(result["rows"][0]["quantity"], "11"), // 4 live+7 virtual, locations do not multiply
            "market_volume" => {
                assert_eq!(result["watermark"], format!("{date}T00:02:00.123456Z"));
                assert_eq!(result["rows"][0]["trade_count"], "2");
                assert_eq!(result["rows"][0]["quantity"], "5");
                assert_eq!(result["rows"][0]["gold_volume"], "70");
            }
            "market_price_series" => {
                assert_eq!(result["watermark"], format!("{date}T00:02:00.123456Z"));
                assert_eq!(result["rows"][0]["min_unit_price_gold"], "10");
                assert_eq!(result["rows"][0]["median_unit_price_gold"], "10");
                assert_eq!(result["rows"][0]["max_unit_price_gold"], "20");
            }
            "npc_trade_flow" => {
                assert_eq!(result["watermark"], format!("{date}T00:02:00.987Z"));
                assert_eq!(result["rows"].as_array().map(Vec::len), Some(1));
                assert_eq!(result["rows"][0]["items_bought_from_npc"], "150");
                assert_eq!(result["rows"][0]["gold_paid_to_npc"], "300");
            }
            "top_wealth" => {
                assert_eq!(result["rows"][0]["gold"], "54");
                assert_eq!(result["rows"][1]["gold"], "0");
                use sha2::{Digest, Sha256};
                let public_id: String =
                    Sha256::digest(format!("ADM-C1-wealth-v1:{WORLD}:{CHARACTER}"))
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect();
                assert_ne!(result["rows"][0]["analytics_actor_id"], public_id);
                assert!(
                    result["rows"][0]["analytics_actor_id"]
                        .as_str()
                        .is_some_and(|id| id.len() == 64 && id != CHARACTER)
                );
            }
            _ => return Err("unexpected query".into()),
        }
        // The exact executor, not just param decoding, rejects historical snapshots.
        if ["gold_supply", "item_supply_by_type", "top_wealth"].contains(&id) {
            r.params["from"] = json!("2020-01-01T00:00:00Z");
            r.params["to"] = json!("2020-01-02T00:00:00Z");
            assert_eq!(
                crate::read::execute(
                    Operation::AnalyticsQuery,
                    &r,
                    (&config, &policy, &crate::tests::key()),
                    Some(&read_pool),
                    None,
                    tokio::time::Instant::now() + std::time::Duration::from_secs(10)
                )
                .await
                .err(),
                Some(ErrorCode::AdmInvalidParams)
            );
        }
    }
    let mut empty = request()?;
    empty.operation = Operation::AnalyticsQuery.name().into();
    empty.target = serde_json::from_value(json!({"world_id":WORLD}))?;
    empty.params = json!({"query_id":"market_volume","params":{"item_type_id":999},"from":from,"to":to,"grain":"day"});
    let result = crate::read::execute(
        Operation::AnalyticsQuery,
        &empty,
        (&config, &policy, &crate::tests::key()),
        Some(&read_pool),
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let result = serde_json::to_value(result)?;
    assert_eq!(result["rows"], json!([]));
    assert!(result["watermark"].is_null());
    empty.params = json!({"query_id":"npc_trade_flow","params":{"item_type_id":3456},
        "from":from,"to":to,"grain":"day"});
    let exchange_only = crate::read::execute(
        Operation::AnalyticsQuery,
        &empty,
        (&config, &policy, &crate::tests::key()),
        Some(&read_pool),
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let exchange_only = serde_json::to_value(exchange_only)?;
    assert_eq!(exchange_only["rows"], json!([]));
    assert!(exchange_only["watermark"].is_null());
    wealth_ranks_numeric_totals_before_limiting(pool, &read_pool, &config, &policy, &from, &to)
        .await?;
    gold_coverage_stays_partial_across_an_open_writer(pool, &read_pool, &config, &policy).await?;
    let agent_pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_agent")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let mut agent = crate::channel::Agent {
        config,
        policy,
        transport: base.transport,
        read_pool: Some(read_pool),
        store: PostgresStore {
            pool: agent_pool.clone(),
        },
        clock: base.clock,
        signing_key: base.signing_key,
    };
    let alert = uuid::Uuid::now_v7().to_string();
    sqlx::query("INSERT INTO admin_diagnostic_alerts(alert_id,kind,opened_at,world_id,node_id) VALUES($1::uuid,'lag',now(),$2::uuid,$3::uuid)").bind(&alert).bind(WORLD).bind(NODE).execute(pool).await?;
    let mut r = request()?;
    r.kind = Kind::Command;
    r.operation = Operation::OpsAlertsAck.name().into();
    r.risk_class = RiskClass::R2;
    r.actor.permission = Operation::OpsAlertsAck.permission().into();
    r.reason = Some(serde_json::from_value(
        json!({"code":"OPS","text":"acknowledge test alert","ticket_ref":null}),
    )?);
    r.target = serde_json::from_value(json!({}))?;
    r.params = json!({"alert_id":alert});
    resign(&mut r)?;
    let first = agent.process(&r).await.map_err(code)?;
    assert!(first.error.is_none(), "{:?}", first.error);
    let schema: Value = serde_json::from_str(&schemas["ops.alerts.ack.result.schema.json"])?;
    let value = serde_json::to_value(&first.result)?;
    validate_schema(&schema, &schema, &value);
    let state:(bool,i64,i64)=sqlx::query_as("SELECT acknowledged_at IS NOT NULL,(SELECT count(*) FROM admin_idempotency WHERE admin_operation_id=$2::uuid),(SELECT count(*) FROM admin_command_ledger WHERE admin_operation_id=$2::uuid AND status='succeeded') FROM admin_diagnostic_alerts WHERE alert_id=$1::uuid").bind(&alert).bind(&r.admin_operation_id).fetch_one(pool).await?;
    assert_eq!(state, (true, 1, 1));
    let signed = signed_bytes(&r)?;
    let original: Vec<u8> = sqlx::query_scalar(
        "SELECT canonical_request FROM admin_command_ledger WHERE ledger_id=$1::uuid",
    )
    .bind(first.game_ledger_id.as_deref())
    .fetch_one(pool)
    .await?;
    assert_eq!(original, signed);
    let mut ledger = request()?;
    ledger.operation = Operation::AdminLedgerQuery.name().into();
    ledger.target = serde_json::from_value(json!({"world_id":WORLD}))?;
    ledger.params = json!({"from":"2026-11-05T11:00:00Z","to":"2026-11-05T13:00:00Z",
        "operation":"ops.alerts.ack","limit":10});
    let scoped = crate::read::execute(
        Operation::AdminLedgerQuery,
        &ledger,
        (&agent.config, &agent.policy, &agent.signing_key),
        agent.read_pool.as_ref(),
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let scoped = serde_json::to_value(scoped)?;
    assert_eq!(
        scoped["entries"][0]["ledger_id"],
        json!(first.game_ledger_id)
    );
    assert_eq!(scoped["entries"][0]["target"]["world_id"], WORLD);
    assert_eq!(scoped["entries"][0]["target"]["node_id"], NODE);
    let effects = |operation_id: String| async {
        sqlx::query_scalar::<_, Value>(
            "SELECT effects FROM admin_command_ledger WHERE admin_operation_id=$1::uuid AND status='succeeded'",
        )
        .bind(operation_id)
        .fetch_one(pool)
        .await
    };
    assert_eq!(
        effects(r.admin_operation_id.clone()).await?,
        json!([{
            "kind":"alert_acknowledged", "alert_id":alert, "acknowledged_at":value["acknowledged_at"]
        }])
    );
    r.request_id = uuid::Uuid::now_v7().to_string();
    r.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
    resign(&mut r)?;
    let replay = agent.process(&r).await.map_err(code)?;
    assert_eq!(serde_json::to_value(replay)?, serde_json::to_value(&first)?);
    r.params["alert_id"] = json!(uuid::Uuid::now_v7().to_string());
    r.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
    resign(&mut r)?;
    assert_eq!(
        agent.process(&r).await.map_err(code)?.error.map(|e| e.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );
    // A different operation may acknowledge the same alert without changing its timestamp.
    r.request_id = uuid::Uuid::now_v7().to_string();
    r.admin_operation_id.clone_from(&r.request_id);
    r.params = json!({"alert_id":alert});
    r.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
    resign(&mut r)?;
    let second = agent.process(&r).await.map_err(code)?;
    assert!(second.error.is_none());
    assert_eq!(
        serde_json::to_value(second.result)?,
        serde_json::to_value(&first.result)?
    );
    assert_eq!(effects(r.admin_operation_id.clone()).await?, json!([]));
    // Force the real ledger append to fail after UPDATE+idempotency reservation.
    // All three must roll back; the process rejection audit can still fail safely.
    let rollback_alert = uuid::Uuid::now_v7().to_string();
    sqlx::query("INSERT INTO admin_diagnostic_alerts(alert_id,kind,opened_at,world_id) VALUES($1::uuid,'disk',now(),$2::uuid)").bind(&rollback_alert).bind(WORLD).execute(pool).await?;
    let mut dry = r.clone();
    dry.request_id = uuid::Uuid::now_v7().to_string();
    dry.admin_operation_id.clone_from(&dry.request_id);
    dry.params = json!({"alert_id":rollback_alert});
    dry.dry_run = true;
    dry.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
    resign(&mut dry)?;
    assert_eq!(
        agent
            .process(&dry)
            .await
            .map_err(code)?
            .error
            .map(|e| e.code),
        Some(ErrorCode::AdmPreconditionFailed)
    );
    let untouched: bool = sqlx::query_scalar(
        "SELECT acknowledged_at IS NULL FROM admin_diagnostic_alerts WHERE alert_id=$1::uuid",
    )
    .bind(&rollback_alert)
    .fetch_one(pool)
    .await?;
    assert!(untouched);
    pool.execute("CREATE FUNCTION test_reject_ack_ledger() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.operation='ops.alerts.ack' THEN RAISE EXCEPTION 'forced ledger failure'; END IF; RETURN NEW; END $$; CREATE TRIGGER test_reject_ack_ledger BEFORE INSERT ON admin_command_ledger FOR EACH ROW EXECUTE FUNCTION test_reject_ack_ledger()").await?;
    r.request_id = uuid::Uuid::now_v7().to_string();
    r.admin_operation_id.clone_from(&r.request_id);
    r.params = json!({"alert_id":rollback_alert});
    r.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
    resign(&mut r)?;
    assert!(agent.process(&r).await.map_err(code)?.error.is_some());
    let state:(bool,i64,i64)=sqlx::query_as("SELECT acknowledged_at IS NULL,(SELECT count(*) FROM admin_idempotency WHERE admin_operation_id=$2::uuid),(SELECT count(*) FROM admin_command_ledger WHERE admin_operation_id=$2::uuid) FROM admin_diagnostic_alerts WHERE alert_id=$1::uuid").bind(&rollback_alert).bind(&r.admin_operation_id).fetch_one(pool).await?;
    assert_eq!(state, (true, 0, 0));
    agent_pool.close().await;
    Ok(())
}

async fn wealth_ranks_numeric_totals_before_limiting(
    pool: &sqlx::PgPool,
    read_pool: &sqlx::PgPool,
    config: &crate::config::Config,
    policy: &crate::policy::Policy,
    from: &str,
    to: &str,
) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(r"
        BEGIN; SET LOCAL session_replication_role=replica;
        UPDATE game_account_bank_balances SET balance=96 WHERE account_id='{ACCOUNT}' AND world_id='{WORLD}';
        INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
            profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
        VALUES(uuidv7(),'{ITEM}','{WORLD}',1,1,'p','r','c','s','Wealth Comparator');
        INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
        VALUES('{ITEM}','{WORLD}',90,'{BAG}');
        COMMIT;
    ")))).await?;
    let mut r = request()?;
    r.operation = Operation::AnalyticsQuery.name().into();
    r.target = serde_json::from_value(json!({"world_id":WORLD}))?;
    r.params =
        json!({"query_id":"top_wealth","params":{"limit":1},"from":from,"to":to,"grain":"day"});
    let result = crate::read::execute(
        Operation::AnalyticsQuery,
        &r,
        (config, policy, &crate::tests::key()),
        Some(read_pool),
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let result = serde_json::to_value(result)?;
    assert_eq!(result["rows"].as_array().map(Vec::len), Some(1));
    assert_eq!(result["rows"][0]["gold"], "100");
    Ok(())
}

async fn gold_coverage_stays_partial_across_an_open_writer(
    pool: &sqlx::PgPool,
    read_pool: &sqlx::PgPool,
    config: &crate::config::Config,
    policy: &crate::policy::Policy,
) -> Result<(), WireError> {
    // Historical facts for the read executor, independent of the writer cases.
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r"
        BEGIN;
        SET LOCAL session_replication_role = replica;
        UPDATE game_gold_movement_coverage SET coverage_start='2026-01-01T01:00:00Z';
        COMMIT;
        INSERT INTO game_gold_movements(world_id,occurred_at,source,direction,operation_id,
            character_id,account_id,total_gold_units,bank_debit_gold_units)
        SELECT w,at::timestamptz,source,direction,uuidv7(),'{CHARACTER}','{ACCOUNT}',amount,0
        FROM (VALUES
            ('{WORLD}'::uuid,'2026-01-01T02:30:00Z','NPC_TRADE','SOURCE',15),
            ('{WORLD}'::uuid,'2026-01-01T02:40:00Z','NPC_TRADE','SINK',35),
            ('{WORLD}'::uuid,'2026-01-01T02:45:00Z','MARKET','TRANSFER_IN',25),
            ('{WORLD}'::uuid,'2026-01-01T03:00:00Z','NPC_TRADE','SINK',500),
            ('{OTHER_WORLD}'::uuid,'2026-01-01T02:59:00Z','NPC_TRADE','SINK',999)
        ) sample(w,at,source,direction,amount);
    "
    ))))
    .await?;
    let mut writer = pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_gold_movements(world_id,occurred_at,source,direction,operation_id,
            character_id,account_id,total_gold_units,bank_debit_gold_units)
         VALUES($1::uuid,'2026-01-01T02:50:00Z','NPC_TRADE','SINK',uuidv7(),$2::uuid,$3::uuid,7,0)",
    )
    .bind(WORLD)
    .bind(CHARACTER)
    .bind(ACCOUNT)
    .execute(&mut *writer)
    .await?;
    let expected_row = json!({
        "bucket_start":"2026-01-01T02:00:00.000000Z",
        "source":"NPC_TRADE","minted_gold":"15","burned_gold":"35"
    });
    let mut r = request()?;
    r.operation = Operation::AnalyticsQuery.name().into();
    r.target = serde_json::from_value(json!({"world_id":WORLD}))?;
    for (source, from, to, completeness, rows, watermark) in [
        (
            Some("NPC_TRADE"),
            "2026-01-01T02:00:00Z",
            "2026-01-01T03:00:00Z",
            "PARTIAL",
            json!([expected_row.clone()]),
            Some("2026-01-01T02:40:00.000000Z"),
        ),
        (
            Some("NPC_TRADE"),
            "2026-01-01T00:00:00Z",
            "2026-01-01T03:00:00Z",
            "PARTIAL",
            json!([expected_row.clone()]),
            Some("2026-01-01T02:40:00.000000Z"),
        ),
        (
            Some("NPC_TRADE"),
            "2026-01-01T00:00:00Z",
            "2026-01-01T01:00:00Z",
            "PARTIAL",
            json!([]),
            None,
        ),
        (
            Some("ADMIN"),
            "2026-01-01T02:00:00Z",
            "2026-01-01T03:00:00Z",
            "PARTIAL",
            json!([]),
            None,
        ),
        (
            None,
            "2026-01-01T02:00:00Z",
            "2026-01-01T03:00:00Z",
            "PARTIAL",
            json!([expected_row]),
            Some("2026-01-01T02:45:00.000000Z"),
        ),
    ] {
        r.params = json!({
            "query_id":"gold_sources_sinks", "params":{"source":source},
            "from":from, "to":to, "grain":"hour"
        });
        let result = crate::read::execute(
            Operation::AnalyticsQuery,
            &r,
            (config, policy, &crate::tests::key()),
            Some(read_pool),
            None,
            tokio::time::Instant::now() + std::time::Duration::from_secs(10),
        )
        .await
        .map_err(code)?;
        let result = serde_json::to_value(result)?;
        Operation::AnalyticsQuery.validate_result(&result)?;
        assert_eq!(result["completeness"], completeness);
        assert_eq!(result["rows"], rows);
        assert_eq!(result["watermark"], json!(watermark));
    }
    writer.commit().await?;
    r.params["params"]["source"] = json!("NPC_TRADE");
    let result = crate::read::execute(
        Operation::AnalyticsQuery,
        &r,
        (config, policy, &crate::tests::key()),
        Some(read_pool),
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let result = serde_json::to_value(result)?;
    assert_eq!(result["completeness"], "PARTIAL");
    assert_eq!(result["rows"][0]["burned_gold"], "42");
    assert_eq!(result["watermark"], "2026-01-01T02:50:00.000000Z");
    Ok(())
}

async fn seed(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let second = "019a5620-0000-7000-8000-000000000032";
    let offer = "019a5620-0000-7000-8000-000000000081";
    let trade = "019a5620-0000-7000-8000-000000000082";
    let trade2 = "019a5620-0000-7000-8000-000000000083";
    let guild = "019a5620-0000-7000-8000-000000000091";
    let guild2 = "019a5620-0000-7000-8000-000000000092";
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(r"
        BEGIN; SET LOCAL session_replication_role=replica;
        INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
        VALUES('{second}','{ACCOUNT}','{WORLD}',1,1,'p','r','c','s','Second Reader');
        INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id) VALUES('{ACCOUNT}','{WORLD}',50,'{ITEM}');
        INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id)
        VALUES('{CHARACTER}','{WORLD}','oteryn:item.tibia.i3031','r1',7,'{BAG}');
        INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES('{guild}','{WORLD}','First Guild',2,1,1,1),('{guild2}','{WORLD}','Second Guild',4,1,1,1);
        INSERT INTO game_guild_bank_balances(guild_id,balance,last_entry_id,ordinal) VALUES('{guild}',10,'{ITEM}',1);
        INSERT INTO game_guild_disband_claims(guild_id,account_id,world_id,amount,payout_id,last_operation_id,created_at) VALUES('{guild2}','{ACCOUNT}','{WORLD}',13,'{ITEM}','{ITEM}',1);
        INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold)
        VALUES('{offer}','{WORLD}','oteryn:item.tibia.i2854','r1',1,'{ACCOUNT}','{CHARACTER}',10,2,2,1,2592000000001,1,20,0);
        INSERT INTO game_market_settlements(transaction_id,offer_id,world_id,account_id,kind,fee,escrow_delta,moved_units,occurred_at_us)
        SELECT id,'{offer}','{WORLD}','{ACCOUNT}',kind,0,0,amount,(extract(epoch FROM date_trunc('day',now())+interval '2 minutes 0.123456 seconds')*1000000)::bigint FROM(VALUES('{trade}'::uuid,2,3),('{trade2}'::uuid,5,2))v(id,kind,amount);
        INSERT INTO game_market_history(transaction_id,character_id,offer_id,amount,price,occurred_at_us)
        SELECT id,c,'{offer}',amount,price,(extract(epoch FROM date_trunc('day',now())+interval '2 minutes 0.123456 seconds')*1000000)::bigint FROM(VALUES('{trade}'::uuid,3,10),('{trade2}'::uuid,2,20))v(id,amount,price) CROSS JOIN(VALUES('{CHARACTER}'::uuid),('{second}'::uuid)) chars(c);
        INSERT INTO game_npc_trades(transaction_id,event_id,occurrence_id,game_session_id,command_id,character_id,request_binding,world_id,channel_id,runtime_scope_ownership_generation,npc_key,catalogue_revision,offer_index,side,quantity,unit_price,total_gold_units,item_definition_family,item_definition_production_key,item_definition_revision_ref,item_instance_id,item_units,backpack_item_instance_id,burned_gold_units,minted_gold_units,line_count,occurred_at,envelope_sha256,committed_at)
        VALUES('{SESSION}','{SESSION}','{SESSION}','{SESSION}',1,'{CHARACTER}',decode(repeat('00',32),'hex'),'{WORLD}','{CHANNEL}',1,'npc.test',1,0,1,150,2,300,'Item','oteryn:item.tibia.i2854','r1','{BAG}',150,'{BAG}',300,0,2,(extract(epoch FROM date_trunc('day',now())+interval '2 minutes 0.987 seconds')*1000)::bigint,decode(repeat('00',32),'hex'),1);
        INSERT INTO game_npc_trades(transaction_id,event_id,occurrence_id,game_session_id,command_id,character_id,request_binding,world_id,channel_id,runtime_scope_ownership_generation,npc_key,catalogue_revision,offer_index,side,quantity,unit_price,total_gold_units,item_definition_family,item_definition_production_key,item_definition_revision_ref,item_instance_id,item_units,backpack_item_instance_id,burned_gold_units,minted_gold_units,line_count,occurred_at,envelope_sha256,committed_at)
        VALUES(uuidv7(),uuidv7(),uuidv7(),'{SESSION}',3,'{CHARACTER}',decode(repeat('00',32),'hex'),'{WORLD}','{CHANNEL}',1,'oteryn:npc.al_dee',1,0,3,1,0,0,'Item','oteryn:item.tibia.i3456','definition-r1','{BAG}',1,'{BAG}',0,0,2,(extract(epoch FROM date_trunc('day',now())+interval '3 minutes')*1000)::bigint,decode(repeat('00',32),'hex'),1);
        -- Out-of-scope data must not enter any global aggregate.
        INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id) VALUES('{ACCOUNT}','{OTHER_WORLD}',999,'{SESSION}');
        COMMIT;
    ")))).await?;
    Ok(())
}
