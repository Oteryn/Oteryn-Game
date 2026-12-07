use super::*;
use crate::policy::OperationPolicy;

#[test]
fn postgres_ops_alerts_scope_pagination_and_read_role() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(alert_cases)
}

async fn alert_cases(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let world = uuid::Uuid::now_v7().to_string();
    let other_world = uuid::Uuid::now_v7().to_string();
    let node = uuid::Uuid::now_v7().to_string();
    let other_node = uuid::Uuid::now_v7().to_string();
    let mut ids = Vec::new();
    for (w, n) in [(&world, &node), (&world, &node), (&other_world, &node), (&world, &other_node)] {
        let id = uuid::Uuid::now_v7().to_string();
        sqlx::query("INSERT INTO admin_diagnostic_alerts(alert_id,kind,opened_at,world_id,node_id) VALUES($1::uuid,'lag',to_timestamp($2::double precision),$3::uuid,$4::uuid)")
            .bind(&id).bind(NOW as f64).bind(w).bind(n).execute(pool).await?;
        ids.push(id);
    }
    let mut agent = crate::tests::channel::agent()?;
    agent.read_pool = Some(pool.clone());
    agent.config.worlds = vec![world.clone()];
    agent.config.nodes = vec![node.clone()];
    let op = Operation::OpsAlertsList;
    agent.policy.operations.insert(op.name().into(), OperationPolicy {
        min_risk_class: op.minimum(), allowed_permissions: [op.permission().into()].into(), worlds: [world.clone()].into(),
    });
    let mut cursor = None;
    let mut found = Vec::new();
    for _ in 0..2 {
        let mut r = request()?;
        r.request_id = uuid::Uuid::now_v7().to_string();
        r.admin_operation_id.clone_from(&r.request_id);
        r.nonce = URL_SAFE_NO_PAD.encode(uuid::Uuid::now_v7().as_bytes());
        r.operation = op.name().into();
        r.target = serde_json::from_value(json!({"world_id":world}))?;
        r.params = json!({"limit":1,"cursor":cursor});
        r.actor.permission = op.permission().into();
        resign(&mut r)?;
        let response = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
        assert!(response.error.is_none());
        let value = serde_json::to_value(response.result)?;
        op.validate_result(&value)?;
        found.push(value["alerts"][0]["alert_id"].as_str().ok_or("missing alert")?.to_string());
        cursor = value["next_cursor"].as_str().map(String::from);
    }
    let mut expected = ids[..2].to_vec();
    expected.sort();
    assert_eq!(found, expected);
    assert!(cursor.is_none());
    let mut tx = pool.begin().await?;
    tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_read.alerts").fetch_one(&mut *tx).await?;
    assert_eq!(count, 4);
    assert!(sqlx::query("SELECT alert_id FROM public.admin_diagnostic_alerts LIMIT 1").fetch_all(&mut *tx).await.is_err());
    tx.rollback().await?;
    Ok(())
}
