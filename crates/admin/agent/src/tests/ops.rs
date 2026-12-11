#[path = "ops_log_filters.rs"]
mod log_filters;

use crate::read::ops::{DiagnosticsConfig, Ring, parse_prometheus, redact};
use oteryn_admin_contracts::WireError;
use serde_json::json;

pub(super) static LOG_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn ops_ring_bounds_eviction_and_gaps() {
    let mut ring = Ring::default();
    for at in 0..400 {
        ring.push(at * 10, Some(at as f64));
    }
    assert_eq!(ring.len(), 360);
    assert_eq!(ring.value(0), None);
    assert_eq!(ring.value(3990), Some(399.0));
    ring.push(8000, None);
    assert_eq!(ring.len(), 1);
    assert_eq!(ring.value(8000), None);
}
#[test]
fn ops_scrape_only_allowlisted_unlabelled_finite_series() {
    let names = vec!["tick_time_ms".to_string()];
    let points = parse_prometheus(
        "tick_time_ms 1.5\nsecret 42\ntick_time_ms{secret=\"x\"} 99\n",
        &names,
    );
    assert_eq!(points.get("tick_time_ms"), Some(&1.5));
    assert_eq!(points.len(), 1);
    assert!(parse_prometheus("tick_time_ms NaN\n", &names).is_empty());
    assert!(parse_prometheus("tick_time_ms 1\ntick_time_ms 2\n", &names).is_empty());
}
#[test]
fn ops_redaction_forbidden_classes_override_allowlist() -> Result<(), WireError> {
    let allowed = vec!["server".into(), "runtime".into(), "ready".into()];
    let line =
        json!({"process":"server","ts":1000,"level":"info","module":"runtime","event":"ready"});
    assert!(redact(&line.to_string(), &allowed).is_some());
    for forbidden in [
        "Bearer abc",
        "Authorization",
        "seed",
        "seed_material",
        "mnemonic",
        "private_key",
    ] {
        let mut candidate = line.clone();
        candidate["message"] = json!(forbidden);
        assert!(redact(&candidate.to_string(), &allowed).is_none());
    }
    let mut candidate = line;
    candidate["event"] = json!("unknown");
    assert!(redact(&candidate.to_string(), &allowed).is_none());
    Ok(())
}
#[test]
fn ops_rejects_over_budget_configuration() -> Result<(), WireError> {
    let nodes: Vec<_> = (0..64).map(|n| json!({"node_id":format!("node-{n}"),"url":"http://127.0.0.1:9000/metrics","series":(0..32).map(|s| format!("series_{s}")).collect::<Vec<_>>()})).collect();
    let config: DiagnosticsConfig = serde_json::from_value(json!({"metrics":nodes}))?;
    assert!(config.validate().is_err());
    Ok(())
}

#[test]
fn ops_redaction_drops_escaped_secrets_and_unknown_fields() -> Result<(), WireError> {
    let allowed = vec!["server".into(), "runtime".into(), "ready".into()];
    let raw = r#"{"process":"server","ts":1000,"level":"info","module":"runtime","event":"ready","message":"bea\u0072er"}"#;
    assert!(redact(raw, &allowed).is_none());
    let raw = raw.replace("bea\\u0072er", "discard-this-free-form-text");
    let safe = serde_json::to_value(redact(&raw, &allowed))?;
    assert!(safe.get("message").is_none());
    oteryn_admin_contracts::Operation::OpsLogsTail.validate_result(&json!({"lines":[safe]}))?;
    Ok(())
}

#[tokio::test]
async fn ops_metrics_executor_validates_range_step_scope_and_null_gaps() -> Result<(), WireError> {
    use oteryn_admin_contracts::{ErrorCode, Operation};
    let mut agent = super::channel::agent()?;
    agent.config.diagnostics = serde_json::from_value(json!({"metrics":[{
        "node_id":"node-1","world_id":"w-antica","url":"http://127.0.0.1:9/metrics","series":["tick_time_ms"]
    }]}))?;
    let op = Operation::OpsMetricsSeries;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.target.node_id = Some("node-1".into());
    let valid = json!({"metric":"tick_time_ms","from":"2026-11-05T11:00:00Z","to":"2026-11-05T12:00:00Z","step_seconds":10});
    for (field, value) in [
        ("from", json!("bad")),
        ("step_seconds", json!(1)),
        ("to", json!("2026-11-06T12:00:00Z")),
    ] {
        r.params = valid.clone();
        r.params[field] = value;
        let result = crate::read::execute(
            op,
            &r,
            (&agent.config, &agent.policy, &agent.signing_key),
            None,
            None,
            tokio::time::Instant::now() + std::time::Duration::from_secs(1),
        )
        .await;
        assert_eq!(result.err(), Some(ErrorCode::AdmInvalidParams));
    }
    r.params = valid;
    let result = crate::read::execute(
        op,
        &r,
        (&agent.config, &agent.policy, &agent.signing_key),
        None,
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(1),
    )
    .await
    .map_err(|e| format!("{e:?}"))?;
    let result = serde_json::to_value(result)?;
    op.validate_result(&result)?;
    assert_eq!(result["points"].as_array().map(Vec::len), Some(360));
    assert!(
        result["points"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|p| p["value"].is_null())
    );
    r.target.node_id = Some("outside-node".into());
    assert_eq!(
        crate::read::execute(
            op,
            &r,
            (&agent.config, &agent.policy, &agent.signing_key),
            None,
            None,
            tokio::time::Instant::now() + std::time::Duration::from_secs(1)
        )
        .await
        .err(),
        Some(ErrorCode::AdmTargetNotFound)
    );
    Ok(())
}

#[tokio::test]
async fn ops_log_executor_bounds_redacted_lines() -> Result<(), WireError> {
    use oteryn_admin_contracts::Operation;
    let _guard = LOG_TEST_LOCK.lock().await;
    let path = std::env::temp_dir().join(format!("admin-ops-{}.log", uuid::Uuid::now_v7()));
    let mut agent = super::channel::agent()?;
    agent.config.diagnostics = serde_json::from_value(json!({"logs":[{
        "node_id":"node-1","world_id":"w-antica","path":path,
        "tokens":["server","runtime","ready","w-antica"]
    }]}))?;
    let safe = json!({"process":"server","ts":super::NOW as u64 * 1000,"level":"info","module":"runtime","event":"ready","world":"w-antica"});
    let mut text = String::new();
    for _ in 0..2005 {
        text.push_str(&safe.to_string());
        text.push('\n');
    }
    let mut forbidden = safe;
    forbidden["message"] = json!("Authorization");
    text.push_str(&forbidden.to_string());
    text.push('\n');
    std::fs::write(&path, text)?;
    let op = Operation::OpsLogsTail;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.target.node_id = Some("node-1".into());
    r.params = json!({"limit":2000,"from":"2026-11-05T11:00:00Z","to":"2026-11-05T13:00:00Z"});
    let result = crate::read::execute(
        op,
        &r,
        (&agent.config, &agent.policy, &agent.signing_key),
        None,
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .await;
    std::fs::remove_file(path)?;
    let result = serde_json::to_value(result.map_err(|e| format!("{e:?}"))?)?;
    op.validate_result(&result)?;
    assert_eq!(result["lines"].as_array().map(Vec::len), Some(2000));
    assert!(
        result["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|line| line.get("message").is_none())
    );
    Ok(())
}

#[test]
fn ops_redacts_native_scoped_diagnostic_lines() -> Result<(), WireError> {
    let allowed = ["oteryn-game-server", "runtime_status", "w-antica", "ch-1"].map(String::from);
    let native = "oteryn-game-server ts=1000 level=info module=runtime_status event=runtime_status world=w-antica channel=ch-1 detail=\"discard this\"";
    let safe = serde_json::to_value(redact(native, &allowed).ok_or("native line missing")?)?;
    assert_eq!(safe["world"], "w-antica");
    assert_eq!(safe["channel"], "ch-1");
    assert_eq!(safe["ts"], 1000);
    assert!(safe.get("detail").is_none());
    assert!(redact(&native.replace("discard this", "Authorization"), &allowed).is_none());
    assert!(redact(&native.replace("ch-1", "outside"), &allowed).is_none());
    oteryn_admin_contracts::Operation::OpsLogsTail.validate_result(&json!({"lines":[safe]}))?;
    Ok(())
}

#[tokio::test]
async fn ops_log_window_preserves_complete_lines_after_utf8_split_and_newline()
-> Result<(), WireError> {
    use oteryn_admin_contracts::Operation;
    let _guard = LOG_TEST_LOCK.lock().await;
    let path = std::env::temp_dir().join(format!("admin-log-window-{}.log", uuid::Uuid::now_v7()));
    let mut agent = super::channel::agent()?;
    agent.config.diagnostics = serde_json::from_value(json!({"logs":[{
        "node_id":"node-1","world_id":"w-antica","path":path,
        "tokens":["server","runtime","ready","w-antica"]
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
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.target.node_id = Some("node-1".into());
    r.params = json!({"limit":5,"from":"2026-11-05T11:00:00Z","to":"2026-11-05T13:00:00Z"});
    let expected = json!({"process":"server","ts":super::NOW as u64 * 1000,"level":"info",
        "module":"runtime","event":"ready","world":"w-antica"});
    let record = format!("{expected}\n");
    let mut results = Vec::new();
    for (prefix, overlap) in [("earlier\n", 0), ("é\n", 2)] {
        let filler = "x".repeat(1024 * 1024 - record.len() - overlap);
        std::fs::write(&path, format!("{prefix}{record}{filler}"))?;
        results.push(
            crate::read::execute(
                op,
                &r,
                (&agent.config, &agent.policy, &agent.signing_key),
                None,
                None,
                tokio::time::Instant::now() + std::time::Duration::from_secs(5),
            )
            .await,
        );
    }
    std::fs::remove_file(path)?;
    for result in results {
        let result = serde_json::to_value(result.map_err(|e| format!("{e:?}"))?)?;
        assert_eq!(result["lines"].as_array().map(Vec::len), Some(1));
        assert_eq!(result["lines"][0]["event"], "ready");
    }
    Ok(())
}
