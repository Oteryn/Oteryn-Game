use super::{LOG_TEST_LOCK, WireError, json};
use oteryn_admin_contracts::Operation;

#[tokio::test]
async fn ops_logs_tail_filters_native_lines_by_level() -> Result<(), WireError> {
    let _guard = LOG_TEST_LOCK.lock().await;
    let path = std::env::temp_dir().join(format!("admin-log-level-{}.log", uuid::Uuid::now_v7()));
    let mut agent = super::super::channel::agent()?;
    agent.config.diagnostics = serde_json::from_value(json!({"logs":[{
        "node_id":"node-1","world_id":"w-antica","path":path,
        "tokens":["oteryn-game-server","node","boot_step_failed","ready","w-antica","ch-1","E2011"]
    }]}))?;
    let op = Operation::OpsLogsTail;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut request = super::super::request()?;
    request.operation = op.name().into();
    request.target.node_id = Some("node-1".into());
    request.params = json!({
        "limit":1,"from":"2026-11-05T11:00:00Z","to":"2026-11-05T13:00:00Z","level":"warn"
    });
    let at = super::super::NOW * 1000;
    std::fs::write(
        &path,
        format!(
            "oteryn-game-server ts={at} level=warn module=node event=boot_step_failed code=E2011 name=BOOT_CONTENT_ACTIVATION_REFUSED cat=conflict world=w-antica channel=ch-1\n\
             oteryn-game-server ts={at} level=info module=node event=ready world=w-antica channel=ch-1\n"
        ),
    )?;
    let result = crate::read::execute(
        op,
        &request,
        (&agent.config, &agent.policy, &agent.signing_key),
        None,
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .await;
    std::fs::remove_file(path)?;
    let result = serde_json::to_value(result.map_err(|error| format!("{error:?}"))?)?;
    op.validate_result(&result)?;
    assert_eq!(result["lines"].as_array().map(Vec::len), Some(1));
    assert_eq!(result["lines"][0]["level"], "warn");
    assert_eq!(result["lines"][0]["code"], "E2011");
    Ok(())
}

#[test]
fn ops_logs_tail_v1_params_reject_an_error_code_selector() -> Result<(), WireError> {
    let mut params = json!({
        "limit":5,"from":"2026-11-05T11:00:00Z","to":"2026-11-05T13:00:00Z","level":"warn"
    });
    Operation::OpsLogsTail.validate_params(&params)?;
    params["code"] = json!("E2011");
    assert!(Operation::OpsLogsTail.validate_params(&params).is_err());
    Ok(())
}
