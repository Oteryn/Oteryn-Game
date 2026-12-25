//! ADM-01 console requests cross the real agent loop. The test transport is the
//! Platform endpoint boundary and delivers each request once.
use super::{NOW, key, ops::LOG_TEST_LOCK, resign};
use crate::{
    channel::{Agent, Transport},
    policy::OperationPolicy,
    read::ops::LOG_READER,
    store::{IdempotencyStore, NonceStore},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    ErrorCode, Operation, Request, Response, WireError, schemas, signed_bytes, verify_signature,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

const GOLDEN: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/vectors/valid.json");
const LOG_TAIL: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/vectors/phase-2/ops.logs.tail-valid.json"
);

#[derive(Clone, Default)]
pub(super) struct Platform(Arc<Mutex<Exchange>>);

#[derive(Default)]
struct Exchange {
    requests: VecDeque<Value>,
    calls: Vec<(String, Value)>,
}

impl Transport for Platform {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, ErrorCode> {
        let mut exchange = self.0.lock().map_err(|_| ErrorCode::AdmInternal)?;
        exchange.calls.push((endpoint.into(), body));
        match endpoint {
            "channel" => exchange
                .requests
                .pop_front()
                .ok_or(ErrorCode::AdmAgentSuperseded),
            "results" => Ok(json!({"status":"recorded"})),
            "hello" | "heartbeat" => Ok(Value::Null),
            _ => Err(ErrorCode::AdmInvalidParams),
        }
    }
}

pub(super) fn golden(source: &str) -> Result<Value, WireError> {
    let vector: Value = serde_json::from_str(source)?;
    let request = &vector["request"];
    assert_eq!(
        signed_bytes(request)?,
        vector["canonical_signed_utf8"]
            .as_str()
            .ok_or("missing golden canonical bytes")?
            .as_bytes()
    );
    verify_signature(
        request,
        request["signature"]
            .as_str()
            .ok_or("missing golden signature")?,
        &key().verifying_key(),
    )?;
    Ok(request.clone())
}

pub(super) fn query(op: Operation, target: Value, params: Value) -> Result<Request, WireError> {
    let mut envelope: Request = serde_json::from_value(golden(GOLDEN)?)?;
    envelope.operation = op.name().into();
    envelope.actor.permission = op.permission().into();
    envelope.risk_class = op.minimum();
    envelope.target = serde_json::from_value(target)?;
    envelope.params = params;
    identify_query(&mut envelope);
    resign(&mut envelope)?;
    Ok(envelope)
}

fn identify_query(envelope: &mut Request) {
    let id = uuid::Uuid::now_v7();
    envelope.request_id = id.to_string();
    envelope.admin_operation_id.clone_from(&envelope.request_id);
    envelope.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
}

pub(super) fn enable(policy: &mut crate::policy::Policy, op: Operation, world: &str) {
    policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world.into()].into(),
        },
    );
}

pub(super) async fn exchange<S: NonceStore + IdempotencyStore + Clone>(
    agent: &mut Agent<Platform, S, super::channel::FixedClock>,
    requests: &[Value],
) -> Result<(Value, Vec<Value>), WireError> {
    let platform = agent.transport.clone();
    platform
        .0
        .lock()
        .map_err(|_| "Platform exchange lock")?
        .requests
        .push_back(json!(requests));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(15), agent.run()).await?,
        Err(ErrorCode::AdmAgentSuperseded)
    );
    let mut exchange = platform.0.lock().map_err(|_| "Platform exchange lock")?;
    let calls = std::mem::take(&mut exchange.calls);
    let hello = calls
        .first()
        .filter(|(endpoint, _)| endpoint == "hello")
        .ok_or("missing hello")?;
    let polls: Vec<_> = calls
        .iter()
        .filter(|(endpoint, _)| endpoint == "channel")
        .collect();
    assert_eq!(polls.len(), 2);
    assert_eq!(
        polls[0].1,
        json!({
            "agent_id": agent.config.agent_id,
            "owner_epoch": agent.config.owner_epoch,
            "wait_seconds": 25,
            "limit": 32,
        })
    );
    let mut results = Vec::new();
    for (_, wire) in calls.iter().filter(|(endpoint, _)| endpoint == "results") {
        let signature = wire["signature"]
            .as_str()
            .ok_or("missing result signature")?;
        verify_signature(wire, signature, &agent.signing_key.verifying_key())?;
        let _: Response = serde_json::from_value(wire.clone())?;
        assert_eq!(wire["agent_id"], agent.config.agent_id);
        assert_eq!(wire["agent_build"], agent.config.build_revision);
        // Delivery is at least once: the reconciler may post the retained result again before
        // the delivery is closed. Only an identical copy counts as that.
        if !results.contains(wire) {
            results.push(wire.clone());
        }
    }
    assert_eq!(results.len(), requests.len());
    for (wire, request) in results.iter().zip(requests) {
        assert_eq!(wire["request_id"], request["request_id"]);
        assert_eq!(wire["admin_operation_id"], request["admin_operation_id"]);
    }
    Ok((hello.1.clone(), results))
}

pub(super) fn check_result<'a>(
    wire: &'a Value,
    op: Operation,
    pinned_schema: &str,
) -> Result<&'a Value, WireError> {
    assert_eq!(wire["status"], "succeeded", "{wire}");
    assert!(wire["error"].is_null());
    assert!(wire["dry_run_preview"].is_null());
    assert_eq!(
        schemas()?
            .get(&format!("{}.result.schema.json", op.name()))
            .map(String::as_str),
        Some(pinned_schema),
        "typed validator must match the pinned result schema"
    );
    op.validate_result(&wire["result"])?;
    Ok(&wire["result"])
}

#[tokio::test]
async fn console_signed_logs_tail_delivers_only_scoped_redacted_lines() -> Result<(), WireError> {
    signed_logs_tail().await
}

#[test]
fn console_signed_logs_tail_waits_for_log_test_lock() -> Result<(), WireError> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_stack_size(64 << 20)
        .enable_all()
        .build()?
        .block_on(async {
            let guard = LOG_TEST_LOCK.lock().await;
            let permit = LOG_READER.try_acquire()?;
            let polled = Arc::new(tokio::sync::Barrier::new(2));
            let worker_polled = Arc::clone(&polled);
            let mut worker = tokio::spawn(async move {
                let exchange = signed_logs_tail();
                tokio::pin!(exchange);
                // The in-memory exchange reaches reader admission on its first poll.
                tokio::select! {
                    biased;
                    result = tokio::task::unconstrained(&mut exchange) => {
                        result?;
                        return Err("signed exchange finished while the reader was held".into());
                    }
                    () = std::future::ready(()) => {}
                }
                worker_polled.wait().await;
                exchange.await
            });
            tokio::select! {
                result = &mut worker => result?,
                _ = polled.wait() => {
                    drop(permit);
                    drop(guard);
                    worker.await?
                }
            }
        })
}

async fn signed_logs_tail() -> Result<(), WireError> {
    let _guard = LOG_TEST_LOCK.lock().await;
    let path = std::env::temp_dir().join(format!("adm-e2e-{}.log", uuid::Uuid::now_v7()));
    let ts = (NOW - 1) * 1000;
    let native = |level, channel| {
        format!(
            "oteryn-game-server ts={ts} level={level} module=scheduler event=job world=w-antica channel={channel}"
        )
    };
    let selected = native("warn", "ch-1");
    std::fs::write(
        &path,
        format!(
            "{}\n{} detail=\"market pass\"\n{} detail=\"Authorization\"\n{}\n",
            native("info", "ch-1"),
            selected,
            selected,
            native("warn", "ch-2"),
        ),
    )?;
    let base = super::channel::agent()?;
    let mut agent = Agent::new(
        base.config,
        base.policy,
        Platform::default(),
        None,
        base.store,
        base.clock,
        SigningKey::from_bytes(&[8; 32]),
    );
    agent.config.diagnostics = serde_json::from_value(json!({"logs":[{
        "node_id":"node-1","world_id":"w-antica","path":path,
        "tokens":["oteryn-game-server","scheduler","job","w-antica","ch-1"]
    }]}))?;
    let op = Operation::OpsLogsTail;
    enable(&mut agent.policy, op, "w-antica");
    let request = golden(LOG_TAIL)?;
    let mut tampered: Request = serde_json::from_value(request.clone())?;
    identify_query(&mut tampered);
    resign(&mut tampered)?;
    tampered.params["level"] = json!("info");
    let delivered = exchange(&mut agent, &[serde_json::to_value(tampered)?, request]).await;
    std::fs::remove_file(path)?;
    let (hello, results) = delivered?;
    assert!(
        hello["operations"]
            .as_array()
            .ok_or("invalid hello")?
            .contains(&json!({
                "operation":op.name(), "version":1
            }))
    );
    assert_eq!(results[0]["status"], "rejected");
    assert_eq!(results[0]["error"]["code"], "ADM_BAD_SIGNATURE");
    assert!(results[0]["result"].is_null());
    let result = check_result(
        &results[1],
        op,
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/ops.logs.tail.result.schema.json"
        ),
    )?;
    let lines = result["lines"].as_array().ok_or("missing log lines")?;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["ts"], ts);
    assert_eq!(lines[0]["process"], "oteryn-game-server");
    assert_eq!(lines[0]["world"], "w-antica");
    assert_eq!(lines[0]["channel"], "ch-1");
    assert_eq!(lines[0]["level"], "warn");
    assert!(lines[0].get("detail").is_none());
    Ok(())
}

async fn unavailable_without_node(source: &str, op: Operation) -> Result<(), WireError> {
    let base = super::channel::agent()?;
    let mut agent = Agent::new(
        base.config,
        base.policy,
        Platform::default(),
        None,
        base.store,
        base.clock,
        SigningKey::from_bytes(&[8; 32]),
    );
    enable(&mut agent.policy, op, "w-antica");
    let request = golden(source)?;
    // Establish that this fixture is executable under its signed policy when
    // advertised. The channel then proves the actual hello/verifier gate.
    let envelope: Request = serde_json::from_value(request.clone())?;
    let advertised = [op.name().into()].into();
    assert_eq!(
        crate::verifier::authenticate(&envelope, &agent.policy, &advertised, NOW),
        Ok(op)
    );
    crate::verifier::authorize(&envelope, &agent.policy, op, &Default::default(), NOW)
        .map_err(|err| format!("{err:?}"))?;
    let (hello, results) = exchange(&mut agent, &[request]).await?;
    assert!(
        hello["operations"]
            .as_array()
            .ok_or("invalid hello")?
            .iter()
            .all(|item| item["operation"] != op.name())
    );
    assert_eq!(results[0]["status"], "rejected");
    assert_eq!(results[0]["error"]["code"], "ADM_UNKNOWN_OPERATION");
    assert!(results[0]["result"].is_null());
    Ok(())
}

#[tokio::test]
async fn console_signed_broadcast_rejects_without_node_executor() -> Result<(), WireError> {
    unavailable_without_node(
        include_str!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.broadcast-valid.json"),
        Operation::WorldBroadcast,
    ).await
}

#[tokio::test]
async fn console_signed_save_now_rejects_without_node_executor() -> Result<(), WireError> {
    unavailable_without_node(
        include_str!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.save_now-valid.json"),
        Operation::WorldSaveNow,
    ).await
}
