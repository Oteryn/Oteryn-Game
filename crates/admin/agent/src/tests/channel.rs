use super::*;
use crate::{
    channel::{Agent, Clock, Transport},
    config::Config,
    store::{IdempotencyStore, NonceStore},
};
use ErrorCode as E;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};
#[derive(Default)]
pub struct MemoryStore {
    nonces: BTreeMap<String, i64>,
    results: BTreeMap<String, (String, Response)>,
    delay_ack_reply: bool,
    rejected_audits: usize,
}
impl NonceStore for MemoryStore {
    async fn claim_nonce(&mut self, nonce: &str, now: i64) -> Result<bool, E> {
        if self.nonces.get(nonce).is_some_and(|expiry| *expiry > now) {
            return Ok(false);
        }
        self.nonces.insert(nonce.into(), now + 86400);
        Ok(true)
    }
}
impl IdempotencyStore for MemoryStore {
    async fn finish_ack(
        &mut self,
        commit: crate::store::AlertAckCommit<'_>,
    ) -> Result<Response, E> {
        if !self.delay_ack_reply {
            return Err(E::AdmTargetUnavailable);
        }
        let response = self
            .finish(
                commit.request,
                commit.replay_digest,
                commit.response,
                commit.now,
            )
            .await?;
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        Ok(response)
    }

    async fn audit(&mut self, _: &Request, _: &str, _: &Response, _: i64) -> Result<(), E> {
        self.rejected_audits += 1;
        Ok(())
    }

    async fn lookup(&mut self, id: &str) -> Result<Option<(String, Response)>, E> {
        Ok(self.results.get(id).cloned())
    }
    async fn finish(
        &mut self,
        r: &Request,
        d: &str,
        response: &Response,
        _: i64,
    ) -> Result<Response, E> {
        if let Some((prior, value)) = self.results.get(&r.admin_operation_id) {
            return if prior == d {
                Ok(value.clone())
            } else {
                Err(E::AdmIdempotencyConflict)
            };
        }
        self.results
            .insert(r.admin_operation_id.clone(), (d.into(), response.clone()));
        Ok(response.clone())
    }
}
#[derive(Clone, Default)]
pub(super) struct FakeTransport {
    calls: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    batches: Arc<Mutex<VecDeque<serde_json::Value>>>,
    superseded: bool,
    slow_results: bool,
}
impl Transport for FakeTransport {
    async fn post(&self, endpoint: &str, body: serde_json::Value) -> Result<serde_json::Value, E> {
        self.calls
            .lock()
            .map_err(|_| E::AdmInternal)?
            .push((endpoint.into(), body));
        if self.superseded {
            return Err(E::AdmAgentSuperseded);
        }
        if endpoint == "channel" {
            let batch = self.batches.lock().map_err(|_| E::AdmInternal)?.pop_front();
            if let Some(batch) = batch {
                return Ok(batch);
            }
            return std::future::pending().await;
        }
        if endpoint == "results" && self.slow_results {
            tokio::time::sleep(std::time::Duration::from_secs(21)).await;
            self.calls
                .lock()
                .map_err(|_| E::AdmInternal)?
                .push(("results_finished".into(), serde_json::Value::Null));
        }
        Ok(serde_json::Value::Null)
    }
}
#[derive(Clone)]
pub(super) struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> i64 {
        NOW
    }
}
pub(super) fn agent() -> Result<Agent<FakeTransport, MemoryStore, FixedClock>, WireError> {
    let config = Config::parse(
        r#"
agent_id="test-agent"
platform_endpoint="https://platform.example/"
mtls_certificate_path="cert.pem"
mtls_private_key_path="key.pem"
mtls_ca_path="ca.pem"
signing_key_path="signing.key"
policy_file_path="policy.toml"
db_url_env_name="ADMIN_TEST_DB_URL"
owner_epoch=1
worlds=["w-antica"]
nodes=["node-1"]
build_revision="test-build"
"#,
    )?;
    Ok(Agent {
        config,
        policy: policy()?,
        transport: FakeTransport::default(),
        read_pool: None,
        store: MemoryStore::default(),
        clock: FixedClock,
        signing_key: key(),
    })
}
#[tokio::test(start_paused = true)]
async fn outbound_loop_hello_channel_results_heartbeat_and_supersession() -> Result<(), WireError> {
    let mut a = agent()?;
    a.transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([request()?]));
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(21), a.run())
            .await
            .is_err()
    );
    {
        let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
        assert_eq!(calls.first().map(|v| v.0.as_str()), Some("hello"));
        assert!(calls.iter().any(|(name, _)| name == "channel"));
        let result = calls
            .iter()
            .find(|(name, _)| name == "results")
            .ok_or("missing result")?;
        let response: Response = serde_json::from_value(result.1.clone())?;
        assert_eq!(response.status, Status::Succeeded);
        verify_signature(&response, &response.signature, &key().verifying_key())?;
        assert!(calls.iter().filter(|(name, _)| name == "heartbeat").count() >= 3);
    }
    a.transport.superseded = true;
    assert_eq!(a.run().await, Err(E::AdmAgentSuperseded));
    Ok(())
}
#[tokio::test]
async fn replay_expiry_idempotency_and_schema_rejections_reach_real_driver() -> Result<(), WireError>
{
    let mut a = agent()?;
    let mut r = request()?;
    let result = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(result.status, Status::Succeeded);
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|e| format!("{e:?}"))?
            .error
            .ok_or("missing replay")?
            .code,
        E::AdmReplay
    );
    r.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    resign(&mut r)?;
    let prior = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(prior.game_ledger_id, result.game_ledger_id);
    r.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    r.expires_at = "2026-11-05T12:00:00Z".into();
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|e| format!("{e:?}"))?
            .error
            .ok_or("missing expiry")?
            .code,
        E::AdmExpired
    );
    r = request()?;
    r.nonce = URL_SAFE_NO_PAD.encode([4; 16]);
    r.params = json!({"extra":1});
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|e| format!("{e:?}"))?
            .error
            .ok_or("missing schema error")?
            .code,
        E::AdmInvalidParams
    );
    r.params = json!({});
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|e| format!("{e:?}"))?
            .error
            .ok_or("nonce not consumed")?
            .code,
        E::AdmReplay
    );
    assert_eq!(a.store.claim_nonce("expired", NOW).await, Ok(true));
    assert_eq!(a.store.claim_nonce("expired", NOW + 86399).await, Ok(false));
    assert_eq!(a.store.claim_nonce("expired", NOW + 86400).await, Ok(true));
    assert_eq!(a.deliver(json!([{}])).await, Err(E::AdmInvalidParams));
    assert_eq!(
        a.deliver(json!(vec![json!({}); 33])).await,
        Err(E::AdmLimitExceeded)
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn heartbeat_continues_while_results_transport_is_blocked() -> Result<(), WireError> {
    let mut a = agent()?;
    a.transport.slow_results = true;
    a.transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([request()?]));
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(22), a.run())
            .await
            .is_err()
    );
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    let finished = calls
        .iter()
        .position(|(name, _)| name == "results_finished")
        .ok_or("result did not finish")?;
    assert!(
        calls[..finished]
            .iter()
            .filter(|(name, _)| name == "heartbeat")
            .count()
            >= 3
    );
    Ok(())
}

#[test]
fn phase_one_reads_are_advertised() {
    assert_eq!(
        crate::channel::advertised(),
        [
            "admin.ledger.query",
            "admin.policy.get",
            "analytics.query",
            "db.migrations.list",
            "db.status",
            "node.get",
            "node.list",
            "ops.alerts.ack",
            "ops.alerts.list",
            "ops.logs.tail",
            "ops.metrics.series",
            "ops.overview.get",
            "player.character.get",
            "player.inventory.get",
            "player.search",
            "sanction.list",
            "world.get",
            "world.list",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    );
}

#[tokio::test]
async fn executor_rejection_is_not_retained() -> Result<(), WireError> {
    let mut a = agent()?;
    let mut r = request()?;
    r.operation = Operation::DbStatus.name().into();
    r.actor.permission = Operation::DbStatus.permission().into();
    a.policy.operations.insert(
        r.operation.clone(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R0,
            allowed_permissions: [r.actor.permission.clone()].into(),
            worlds: Default::default(),
        },
    );
    resign(&mut r)?;
    let response = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.map(|e| e.code),
        Some(E::AdmTargetUnavailable)
    );
    assert!(a.store.results.is_empty());
    Ok(())
}

#[tokio::test]
async fn retained_read_result_is_bound_to_operation_and_target() -> Result<(), WireError> {
    let mut a = agent()?;
    for op in [Operation::WorldGet, Operation::OpsOverviewGet] {
        a.policy.operations.insert(
            op.name().into(),
            crate::policy::OperationPolicy {
                min_risk_class: op.minimum(),
                allowed_permissions: [op.permission().into()].into(),
                worlds: ["w-antica".into(), "w-other".into()].into(),
            },
        );
    }
    a.config.worlds.push("w-other".into());
    let mut r = request()?;
    r.operation = "world.get".into();
    r.actor.permission = Operation::WorldGet.permission().into();
    r.target.world_id = Some("w-antica".into());
    resign(&mut r)?;
    let original = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert!(matches!(
        original.result,
        Some(OperationResult::WorldGet(_))
    ));

    r.target.world_id = Some("w-other".into());
    r.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    resign(&mut r)?;
    let response = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.map(|e| e.code),
        Some(E::AdmIdempotencyConflict)
    );

    r.operation = "ops.overview.get".into();
    r.actor.permission = Operation::OpsOverviewGet.permission().into();
    r.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    resign(&mut r)?;
    let response = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.map(|e| e.code),
        Some(E::AdmIdempotencyConflict)
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn committed_alert_ack_reply_survives_request_deadline() -> Result<(), WireError> {
    let mut a = agent()?;
    a.store.delay_ack_reply = true;
    let op = Operation::OpsAlertsAck;
    a.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = request()?;
    r.kind = Kind::Command;
    r.operation = op.name().into();
    r.risk_class = RiskClass::R2;
    r.actor.permission = op.permission().into();
    r.reason = Some(serde_json::from_value(
        json!({"code":"OPS","text":"ack","ticket_ref":null}),
    )?);
    r.expires_at = "2026-11-05T12:00:01Z".into();
    r.target = serde_json::from_value(json!({"world_id":"w-antica","node_id":"node-1"}))?;
    r.params = json!({"alert_id":uuid::Uuid::now_v7().to_string()});
    resign(&mut r)?;
    a.deliver(json!([r])).await.map_err(|e| format!("{e:?}"))?;
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    let delivered: Response =
        serde_json::from_value(calls.first().ok_or("no delivery")?.1.clone())?;
    assert_eq!(a.store.results.len(), 1);
    assert_eq!(delivered.status, Status::Succeeded);
    assert_eq!(a.store.rejected_audits, 0);
    verify_signature(&delivered, &delivered.signature, &key().verifying_key())?;
    Ok(())
}
