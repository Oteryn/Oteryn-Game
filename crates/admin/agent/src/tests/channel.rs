mod abuse;
#[path = "adm_g10.rs"]
mod adm_g10;
mod adm_g18_migrations;
#[path = "adm_g4r.rs"]
mod adm_g4r;
#[path = "character_deletion_status.rs"]
mod character_deletion_status;
mod character_rescue;
mod gpo_3;
#[path = "world_event.rs"]
mod world_event;

use super::*;
use crate::{
    channel::{Agent, Clock, Transport},
    config::Config,
    store::{DeliverySave, FinishError, IdempotencyStore, NonceStore, PendingResult, StoredEffect},
};
use ErrorCode as E;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
    },
};
#[derive(Clone, Copy, Default)]
enum CommitFault {
    #[default]
    None,
    LostReply,
    NotYetVisible,
    VisibleOnRetry,
    ForeignBinding,
    Unavailable,
    LookupStalled,
}

struct PendingDelivery {
    row: PendingResult,
    retry_at: tokio::time::Instant,
}

type RetainedResults = BTreeMap<String, (String, Response)>;

#[derive(Clone, Default)]
pub struct MemoryStore {
    nonces: BTreeMap<String, i64>,
    results: Arc<Mutex<RetainedResults>>,
    delay_ack_reply: bool,
    commit_fault: CommitFault,
    commit_attempted: Arc<AtomicBool>,
    recovery_reads: Arc<AtomicUsize>,
    rejected_audits: usize,
    original_wire: Option<serde_json::Value>,
    pending: Arc<Mutex<BTreeMap<String, PendingDelivery>>>,
    fail_save_delivery: bool,
    fail_bound_delivery_read: bool,
    writer_offline: Arc<AtomicBool>,
    deny_publication: bool,
    sanction_preview: Option<Preview>,
    stall_next_due: bool,
    stall_node_receipt: bool,
    fail_node_receipt: bool,
    fail_writer_after_node_receipt: bool,
    node_receipt: Option<(String, NodeReceipt)>,
    node_receipt_delay: std::time::Duration,
    receipt_read_clock: Option<Arc<AtomicI64>>,
    stall_nonce: bool,
    stall_audit: bool,
    migration_started: Option<Arc<tokio::sync::Notify>>,
    effect_reconciliation: bool,
    trusted_preview: Option<EffectPreview>,
}
impl MemoryStore {
    fn make_due(&self, request: &Request) -> Result<(), WireError> {
        self.pending
            .lock()
            .map_err(|_| "poisoned")?
            .get_mut(&request.request_id)
            .ok_or("missing delivery")?
            .retry_at = tokio::time::Instant::now();
        Ok(())
    }
}
impl NonceStore for MemoryStore {
    async fn claim_nonce(&mut self, nonce: &str, now: i64) -> Result<bool, E> {
        if self.stall_nonce {
            return std::future::pending().await;
        }
        if self.nonces.get(nonce).is_some_and(|expiry| *expiry > now) {
            return Ok(false);
        }
        self.nonces.insert(nonce.into(), now + 86400);
        Ok(true)
    }
}
impl IdempotencyStore for MemoryStore {
    async fn reconcile_local_effect(
        &self,
        request: &Request,
        _: &str,
        owner_epoch: u64,
        _: Option<E>,
    ) -> Result<StoredEffect, E> {
        if self.writer_offline.load(Ordering::Relaxed) {
            return Err(E::AdmTargetUnavailable);
        }
        let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
        let binding = self
            .pending
            .lock()
            .map_err(|_| E::AdmInternal)?
            .get(&request.request_id)
            .map(|entry| &entry.row)
            .filter(|entry| u64::try_from(entry.owner_epoch).ok() == Some(owner_epoch))
            .filter(|entry| {
                serde_json::to_value(&entry.request).is_ok_and(|stored| stored == envelope)
            })
            .map(|entry| entry.binding.clone());
        if self.effect_reconciliation {
            return Ok(if binding.is_some() {
                StoredEffect::Unknown
            } else {
                StoredEffect::NoAttempt
            });
        }
        Ok(StoredEffect::Legacy(binding))
    }

    async fn finish_g18_migrations(
        &mut self,
        _route: &crate::store::MigrationRoute,
        _commit: crate::store::CommandCommit<'_>,
    ) -> Result<Response, crate::store::FinishError> {
        if let Some(started) = &self.migration_started {
            started.notify_one();
            std::future::pending().await
        } else {
            Err(E::AdmTargetUnavailable.into())
        }
    }

    async fn finish_ack(
        &mut self,
        commit: crate::store::CommandCommit<'_>,
    ) -> Result<Response, FinishError> {
        if !self.delay_ack_reply && matches!(self.commit_fault, CommitFault::None) {
            return Err(E::AdmTargetUnavailable.into());
        }
        let response = self
            .finish(
                commit.request,
                commit.replay_digest,
                commit.response,
                commit.now,
                commit.deadline,
            )
            .await;
        if self.delay_ack_reply {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        response
    }

    async fn finish_sanction(
        &mut self,
        commit: crate::store::CommandCommit<'_>,
    ) -> Result<Response, FinishError> {
        let preview = self
            .sanction_preview
            .take()
            .ok_or(E::AdmTargetUnavailable)?;
        assert!(commit.request.dry_run);
        let revision = preview
            .effects
            .first()
            .and_then(|effect| effect.before_revision.clone());
        let mut response = commit.response.clone();
        response.game_ledger_id = None;
        response
            .finish_preview(revision.unwrap_or_else(|| "0".into()), preview)
            .map_err(|_| E::AdmInternal)?;
        response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
        self.writer_offline.store(true, Ordering::Relaxed);
        Ok(response)
    }

    async fn journal(
        &mut self,
        _: &str,
        epoch: u64,
        request: &Request,
        binding: &str,
    ) -> Result<bool, E> {
        let epoch = i64::try_from(epoch).map_err(|_| E::AdmInvalidParams)?;
        self.pending
            .lock()
            .map_err(|_| E::AdmInternal)?
            .entry(request.request_id.clone())
            .or_insert_with(|| PendingDelivery {
                row: PendingResult {
                    owner_epoch: epoch,
                    request: request.clone(),
                    binding: binding.into(),
                    body: None,
                },
                retry_at: tokio::time::Instant::now(),
            });
        Ok(request.kind == Kind::Command && !self.effect_reconciliation)
    }
    async fn due(&mut self, _: &str, epoch: i64, now: i64) -> Result<Option<PendingResult>, E> {
        if std::mem::take(&mut self.stall_next_due) {
            return std::future::pending().await;
        }
        let mut pending = self.pending.lock().map_err(|_| E::AdmInternal)?;
        pending.retain(|_, item| {
            item.row.owner_epoch > epoch
                || (item.row.owner_epoch == epoch
                    && crate::policy::timestamp(&item.row.request.expires_at).is_some_and(
                        |expiry| now < expiry + crate::store::JOURNAL_LATE_GRACE_SECONDS,
                    ))
        });
        let tick = tokio::time::Instant::now();
        Ok(pending
            .values_mut()
            .find(|item| item.row.owner_epoch == epoch && item.retry_at <= tick)
            .map(|item| {
                item.retry_at = tick + std::time::Duration::from_secs(10);
                item.row.clone()
            }))
    }
    async fn can_publish_attempt(&self, _: &Request, _: &str, _: u64) -> Result<bool, E> {
        if self.deny_publication {
            return Ok(false);
        }
        if self.writer_offline.load(Ordering::Relaxed) {
            return Err(E::AdmTargetUnavailable);
        }
        Ok(true)
    }

    async fn save_delivery(
        &mut self,
        _: &str,
        epoch: u64,
        request: &Request,
        body: &serde_json::Value,
    ) -> Result<DeliverySave, E> {
        let epoch = i64::try_from(epoch).map_err(|_| E::AdmInvalidParams)?;
        if self.fail_save_delivery || self.writer_offline.load(Ordering::Relaxed) {
            return Err(E::AdmTargetUnavailable);
        }
        let mut pending = self.pending.lock().map_err(|_| E::AdmInternal)?;
        let Some(item) = pending.get_mut(&request.request_id) else {
            return Ok(DeliverySave::Absent);
        };
        if item.row.owner_epoch != epoch
            || serde_json::to_value(&item.row.request).map_err(|_| E::AdmInternal)?
                != serde_json::to_value(request).map_err(|_| E::AdmInternal)?
        {
            return Ok(DeliverySave::Occupied);
        }
        item.retry_at = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        Ok(DeliverySave::Exact(
            item.row.body.get_or_insert_with(|| body.clone()).clone(),
        ))
    }
    async fn bound_delivery_body(
        &self,
        _: &str,
        epoch: u64,
        request: &Request,
        body: &serde_json::Value,
    ) -> Result<Option<serde_json::Value>, E> {
        if self.fail_bound_delivery_read || self.writer_offline.load(Ordering::Relaxed) {
            return Err(E::AdmTargetUnavailable);
        }
        let epoch = i64::try_from(epoch).map_err(|_| E::AdmInvalidParams)?;
        let pending = self.pending.lock().map_err(|_| E::AdmInternal)?;
        let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
        Ok(pending
            .get(&request.request_id)
            .filter(|item| item.row.owner_epoch == epoch)
            .filter(|item| serde_json::to_value(&item.row.request).is_ok_and(|r| r == envelope))
            .map(|item| item.row.body.as_ref().unwrap_or(body).clone()))
    }
    async fn close_delivery(&mut self, _: &str, epoch: u64, request: &Request) -> Result<(), E> {
        let epoch = i64::try_from(epoch).map_err(|_| E::AdmInvalidParams)?;
        let request_id = &request.request_id;
        let mut pending = self.pending.lock().map_err(|_| E::AdmInternal)?;
        if pending
            .get(request_id)
            .is_some_and(|item| item.row.owner_epoch == epoch)
        {
            pending.remove(request_id);
        }
        Ok(())
    }
    async fn node_receipt(
        &mut self,
        request: &Request,
        binding: &str,
    ) -> Result<Option<NodeReceipt>, E> {
        if self.fail_node_receipt {
            self.writer_offline.store(true, Ordering::Relaxed);
            return Err(E::AdmTargetUnavailable);
        }
        if self.stall_node_receipt {
            return std::future::pending().await;
        }
        if !self.node_receipt_delay.is_zero() {
            tokio::time::sleep(self.node_receipt_delay).await;
        }
        if let Some(clock) = &self.receipt_read_clock {
            clock.store(NOW + 2, Ordering::Relaxed);
        }
        let receipt = self
            .node_receipt
            .as_ref()
            .filter(|(stored, receipt)| {
                stored == binding && receipt.request_id == request.request_id
            })
            .map(|(_, receipt)| receipt.clone());
        if receipt.is_some() && self.fail_writer_after_node_receipt {
            self.writer_offline.store(true, Ordering::Relaxed);
        }
        Ok(receipt)
    }

    async fn audit(&mut self, _: &Request, _: &str, _: &Response, _: i64) -> Result<(), E> {
        self.rejected_audits += 1;
        if self.writer_offline.load(Ordering::Relaxed) {
            return Err(E::AdmTargetUnavailable);
        }
        if self.stall_audit {
            return std::future::pending().await;
        }
        Ok(())
    }

    async fn lookup(&mut self, id: &str) -> Result<Option<(String, Response)>, E> {
        if self.commit_attempted.load(Ordering::Relaxed)
            && !matches!(self.commit_fault, CommitFault::None)
        {
            let reads = self.recovery_reads.fetch_add(1, Ordering::Relaxed) + 1;
            match self.commit_fault {
                CommitFault::Unavailable => return Err(E::AdmTargetUnavailable),
                CommitFault::VisibleOnRetry if reads == 1 => return Ok(None),
                CommitFault::LookupStalled => return std::future::pending().await,
                _ => {}
            }
        }
        Ok(self
            .results
            .lock()
            .map_err(|_| E::AdmInternal)?
            .get(id)
            .cloned())
    }
    async fn lookup_claim(
        &mut self,
        id: &str,
        binding: &str,
        node_command: bool,
    ) -> Result<Option<Response>, E> {
        match self.lookup(id).await? {
            Some((prior, response)) if prior == binding && !node_command => Ok(Some(response)),
            Some(_) => Err(E::AdmIdempotencyConflict),
            None => Ok(None),
        }
    }

    async fn trusted_effect_preview(&self, request: &Request) -> Result<Option<String>, E> {
        self.trusted_preview
            .as_ref()
            .filter(|preview| preview.require_match(request).is_ok())
            .map(|preview| preview.digest().map_err(|_| E::AdmInternal))
            .transpose()
    }

    async fn retained_wire(&self, response: &Response) -> Result<Option<serde_json::Value>, E> {
        Ok(self
            .original_wire
            .as_ref()
            .filter(|body| body["signature"] == response.signature)
            .cloned())
    }

    async fn finish(
        &mut self,
        r: &Request,
        d: &str,
        response: &Response,
        _: i64,
        _: tokio::time::Instant,
    ) -> Result<Response, FinishError> {
        let mut results = self.results.lock().map_err(|_| E::AdmInternal)?;
        if let Some((prior, value)) = results.get(&r.admin_operation_id) {
            return if prior == d {
                Ok(value.clone())
            } else {
                Err(E::AdmIdempotencyConflict.into())
            };
        }
        self.commit_attempted.store(true, Ordering::Relaxed);
        if !matches!(self.commit_fault, CommitFault::NotYetVisible) {
            let binding = if matches!(self.commit_fault, CommitFault::ForeignBinding) {
                "other-operation-binding"
            } else {
                d
            };
            results.insert(
                r.admin_operation_id.clone(),
                (binding.into(), response.clone()),
            );
        }
        if matches!(self.commit_fault, CommitFault::None) {
            Ok(response.clone())
        } else {
            Err(FinishError::CommitUnknown)
        }
    }
}
#[derive(Clone, Default)]
pub(super) struct FakeTransport {
    pub(super) calls: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    batches: Arc<Mutex<VecDeque<serde_json::Value>>>,
    superseded: bool,
    slow_results: bool,
    pub(super) reject_first_result: bool,
    pub(super) superseded_result: Option<String>,
    stalled_result: Option<String>,
    long_poll: bool,
    fail_poll_at: Option<usize>,
    fail_heartbeat: Arc<AtomicBool>,
    expire_after_result: Option<(Arc<AtomicI64>, Arc<AtomicBool>)>,
    pub(super) result_ack: Option<serde_json::Value>,
    hello_reply: serde_json::Value,
}
impl FakeTransport {
    pub(super) fn take_results(&self) -> Result<Vec<serde_json::Value>, E> {
        let mut calls = self.calls.lock().map_err(|_| E::AdmInternal)?;
        Ok(std::mem::take(&mut *calls)
            .into_iter()
            .filter_map(|(endpoint, body)| (endpoint == "results").then_some(body))
            .collect())
    }
}
impl Transport for FakeTransport {
    async fn post(&self, endpoint: &str, body: serde_json::Value) -> Result<serde_json::Value, E> {
        let request_id = body["request_id"].as_str().map(str::to_owned);
        let started = tokio::time::Instant::now();
        self.calls
            .lock()
            .map_err(|_| E::AdmInternal)?
            .push((endpoint.into(), body));
        if self.superseded {
            return Err(E::AdmAgentSuperseded);
        }
        if endpoint == "heartbeat" && self.fail_heartbeat.swap(false, Ordering::Relaxed) {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            return Err(E::AdmTargetUnavailable);
        }
        if endpoint == "hello" {
            return Ok(self.hello_reply.clone());
        }
        if endpoint == "channel" {
            if self.fail_poll_at.is_some_and(|at| {
                self.calls.lock().is_ok_and(|calls| {
                    calls.iter().filter(|(name, _)| name == "channel").count() == at
                })
            }) {
                return Err(E::AdmTargetUnavailable);
            }
            let batch = self.batches.lock().map_err(|_| E::AdmInternal)?.pop_front();
            if let Some(batch) = batch {
                if self.long_poll {
                    tokio::time::sleep(std::time::Duration::from_secs(25)).await;
                    if started.elapsed() >= std::time::Duration::from_secs(30) {
                        return Err(E::AdmTargetUnavailable);
                    }
                }
                return Ok(batch);
            }
            return std::future::pending().await;
        }
        if endpoint == "results"
            && self.reject_first_result
            && self
                .calls
                .lock()
                .map_err(|_| E::AdmInternal)?
                .iter()
                .filter(|(name, _)| name == "results")
                .count()
                == 1
        {
            return Err(E::AdmTargetUnavailable);
        }
        if endpoint == "results" && request_id.is_some() {
            if request_id == self.superseded_result {
                return Err(E::AdmAgentSuperseded);
            }
            if request_id == self.stalled_result {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                return Err(E::AdmTargetUnavailable);
            }
        }
        if endpoint == "results" && self.slow_results {
            tokio::time::sleep(std::time::Duration::from_secs(21)).await;
            self.calls
                .lock()
                .map_err(|_| E::AdmInternal)?
                .push(("results_finished".into(), serde_json::Value::Null));
        }
        if endpoint == "results" {
            if let Some((clock, offline)) = &self.expire_after_result {
                clock.store(NOW + 2, Ordering::Relaxed);
                offline.store(true, Ordering::Relaxed);
            }
            return Ok(self
                .result_ack
                .clone()
                .unwrap_or_else(|| json!({"status":"recorded"})));
        }
        Ok(serde_json::Value::Null)
    }
}
#[derive(Clone)]
pub(super) struct FixedClock(pub(super) i64);
impl Clock for FixedClock {
    fn now(&self) -> i64 {
        self.0
    }
}
#[derive(Clone)]
struct SharedClock(Arc<AtomicI64>);

impl Clock for SharedClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

const AGENT_CONFIG: &str = r#"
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
"#;
pub(super) fn agent() -> Result<Agent<FakeTransport, MemoryStore, FixedClock>, WireError> {
    Ok(Agent::new(
        Config::parse(AGENT_CONFIG)?,
        policy()?,
        FakeTransport::default(),
        None,
        MemoryStore::default(),
        FixedClock(NOW),
        key(),
    ))
}

fn enable_environment_trust(
    a: &mut Agent<FakeTransport, MemoryStore, FixedClock>,
    environment: &str,
    result_key: &ed25519_dalek::SigningKey,
    not_before: i64,
    not_after: i64,
) -> Result<(), WireError> {
    a.config = Config::parse(&format!(
        "{AGENT_CONFIG}\n[environment_trust]\nenvironment = \"staging\"\npublic_key = \"{}\"\nnot_before = {not_before}\nnot_after = {not_after}\n",
        URL_SAFE_NO_PAD.encode(result_key.verifying_key().to_bytes()),
    ))?;
    a.policy = Policy::parse(&format!(
        "environment = \"{environment}\"\n{}",
        policy_text()
    ))?;
    a.signing_key = result_key.clone();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn v1_delivery_replays_identical_wire_until_platform_records_it() -> Result<(), WireError> {
    let mut a = agent()?;
    let r = request()?;
    a.transport.result_ack = Some(json!({"status":"accepted"}));
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    let original = a.store.pending.lock().map_err(|_| "poisoned journal")?[&r.request_id]
        .row
        .body
        .clone()
        .ok_or("missing retained envelope")?;
    a.transport.result_ack = None;
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    assert_eq!(a.reconcile().await, Ok(()));
    assert!(
        a.store
            .pending
            .lock()
            .map_err(|_| "poisoned journal")?
            .is_empty()
    );
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    assert_eq!(
        calls.as_slice(),
        &[
            ("results".into(), original.clone()),
            ("results".into(), original)
        ]
    );
    Ok(())
}

#[tokio::test]
async fn environment_trust_rejects_foreign_policy_and_inactive_or_mismatched_key()
-> Result<(), WireError> {
    let mut a = agent()?;
    assert_eq!(a.hello().await, Ok(()), "profile defaults off");
    a.transport.calls.lock().map_err(|_| "poisoned")?.clear();
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    for (environment, not_before, not_after) in [
        ("test", NOW - 1, NOW + 1),
        ("staging", NOW - 1, NOW),
        ("staging", NOW + 1, NOW + 2),
    ] {
        enable_environment_trust(&mut a, environment, &result_key, not_before, not_after)?;
        assert_eq!(a.hello().await, Err(E::AdmSignerUntrusted));
    }
    enable_environment_trust(&mut a, "staging", &result_key, NOW, NOW + 1)?;
    a.signing_key = key();
    assert_eq!(a.hello().await, Err(E::AdmSignerUntrusted));
    assert_eq!(
        a.deliver(json!([request()?])).await,
        Err(E::AdmSignerUntrusted)
    );
    assert!(!a.store.commit_attempted.load(Ordering::SeqCst));
    assert!(a.transport.calls.lock().map_err(|_| "poisoned")?.is_empty());
    a.signing_key = result_key;
    assert_eq!(a.hello().await, Ok(()));
    Ok(())
}

#[tokio::test]
async fn v1_result_rotation_never_relabels_pending_old_key_receipt() -> Result<(), WireError> {
    let mut a = agent()?;
    let old_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    let new_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    enable_environment_trust(&mut a, "staging", &old_key, NOW, NOW + 1)?;
    a.transport.reject_first_result = true;
    let r = request()?;
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    let original = a.store.pending.lock().map_err(|_| "poisoned journal")?[&r.request_id]
        .row
        .body
        .clone()
        .ok_or("missing retained envelope")?;
    a.clock.0 += 1;
    enable_environment_trust(&mut a, "staging", &new_key, NOW + 1, NOW + 2)?;
    assert_eq!(a.reconcile().await, Ok(()));
    assert_eq!(
        a.store.pending.lock().map_err(|_| "poisoned journal")?[&r.request_id]
            .row
            .body
            .as_ref(),
        Some(&original)
    );
    let mut fresh = r.clone();
    fresh.request_id = "019a5620-0000-7000-8000-000000000003".into();
    fresh.admin_operation_id.clone_from(&fresh.request_id);
    fresh.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    resign(&mut fresh)?;
    assert_eq!(a.deliver(json!([&fresh])).await, Ok(()));
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], ("results".into(), original));
    assert_eq!(calls[1].1["request_id"], fresh.request_id);
    verify_signature(
        &calls[1].1,
        calls[1].1["signature"]
            .as_str()
            .ok_or("missing signature")?,
        &new_key.verifying_key(),
    )?;
    Ok(())
}

#[tokio::test]
async fn v1_environment_trust_publishes_closed_signed_result_fixtures() -> Result<(), WireError> {
    macro_rules! fixture {
        ($name:literal) => {
            parse_json(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../docs/contracts/fixtures/adm-gpo-0-v1/",
                $name,
                ".json"
            )))?
        };
    }
    let rotation = fixture!("rotation");
    let binding = &rotation["original_result_key"];
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    assert_eq!(
        binding["public_key"],
        URL_SAFE_NO_PAD.encode(result_key.verifying_key().to_bytes())
    );
    assert_eq!(
        rotation["request_public_key"],
        URL_SAFE_NO_PAD.encode(key().verifying_key().to_bytes())
    );
    let success = json!({"request":fixture!("request"), "result":fixture!("succeeded")});
    for case in [
        success,
        fixture!("invalid-params"),
        fixture!("expired"),
        fixture!("foreign-route"),
        fixture!("untrusted-signer"),
        fixture!("foreign-signature"),
    ] {
        let mut a = agent()?;
        enable_environment_trust(
            &mut a,
            "staging",
            &result_key,
            binding["not_before"].as_i64().ok_or("key start")?,
            binding["not_after"].as_i64().ok_or("key end")?,
        )?;
        let op = Operation::NodeGet;
        if case["request"]["operation"] == op.name() {
            a.policy.operations.insert(
                op.name().into(),
                crate::policy::OperationPolicy {
                    min_risk_class: op.minimum(),
                    allowed_permissions: [op.permission().into()].into(),
                    worlds: ["w-antica".into()].into(),
                },
            );
        }
        a.transport.result_ack = Some(fixture!("recorded"));
        assert_eq!(a.deliver(json!([&case["request"]])).await, Ok(()));
        let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
        let (endpoint, delivered) = calls.first().ok_or("missing result")?;
        assert_eq!(endpoint, "results");
        let expected = &case["result"];
        for body in [delivered, expected] {
            verify_signature(
                body,
                body["signature"].as_str().ok_or("missing signature")?,
                &result_key.verifying_key(),
            )?;
        }
        let mut delivered = delivered.clone();
        assert!(
            uuid::Uuid::parse_str(
                delivered["game_ledger_id"]
                    .as_str()
                    .ok_or("missing ledger ID")?
            )
            .is_ok()
        );
        delivered["game_ledger_id"] = expected["game_ledger_id"].clone();
        delivered["signature"] = json!(sign(&delivered, &result_key)?);
        assert_eq!(&delivered, expected);
        assert_eq!(
            a.store.commit_attempted.load(Ordering::SeqCst),
            expected["status"] == "succeeded"
        );
        assert!(
            a.store
                .pending
                .lock()
                .map_err(|_| "poisoned journal")?
                .is_empty()
        );
    }
    Ok(())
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
fn implemented_operations_are_advertised() {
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
            "sanction.ban.account",
            "sanction.ban.character",
            "sanction.list",
            "sanction.mute",
            "sanction.namelock",
            "sanction.notation.add",
            "sanction.revoke",
            "sanction.unmute",
            "staff.ban",
            "staff.namelock",
            "staff.notation",
            "staff.unban",
            "staff.warning",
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
    assert!(a.store.results.lock().map_err(|_| "poisoned")?.is_empty());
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
    let r = alert_ack_request(&mut a)?;
    a.deliver(json!([r])).await.map_err(|e| format!("{e:?}"))?;
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    let delivered: Response =
        serde_json::from_value(calls.first().ok_or("no delivery")?.1.clone())?;
    assert_eq!(a.store.results.lock().map_err(|_| "poisoned")?.len(), 1);
    assert_eq!(delivered.status, Status::Succeeded);
    assert_eq!(a.store.rejected_audits, 0);
    verify_signature(&delivered, &delivered.signature, &key().verifying_key())?;
    Ok(())
}

fn alert_ack_request(
    a: &mut Agent<FakeTransport, MemoryStore, FixedClock>,
) -> Result<Request, WireError> {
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
    Ok(r)
}

#[tokio::test(start_paused = true)]
async fn lost_commit_reply_delivers_retained_alert_ack() -> Result<(), WireError> {
    let mut a = agent()?;
    a.store.delay_ack_reply = true;
    let request = alert_ack_request(&mut a)?;
    assert_retained_result_after_lost_commit(a, request).await
}

#[tokio::test]
async fn lost_commit_reply_delivers_retained_read_result() -> Result<(), WireError> {
    assert_retained_result_after_lost_commit(agent()?, request()?).await
}

async fn assert_retained_result_after_lost_commit(
    mut a: Agent<FakeTransport, MemoryStore, FixedClock>,
    r: Request,
) -> Result<(), WireError> {
    a.store.commit_fault = CommitFault::LostReply;
    a.deliver(json!([&r])).await.map_err(|e| format!("{e:?}"))?;
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    let (endpoint, delivered) = calls.first().ok_or("no delivery")?;
    assert_eq!(endpoint, "results");
    assert_eq!(delivered["status"], "succeeded");
    let results = a.store.results.lock().map_err(|_| "poisoned")?;
    let (_, retained) = results.get(&r.admin_operation_id).ok_or("no retention")?;
    assert_eq!(delivered, &serde_json::to_value(retained)?);
    assert_eq!(calls.len(), 1);
    assert_eq!(a.store.recovery_reads.load(Ordering::Relaxed), 1);
    assert_eq!(a.store.rejected_audits, 0);
    verify_signature(retained, &retained.signature, &key().verifying_key())?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn unresolved_commit_sends_no_result_and_appends_no_rejection() -> Result<(), WireError> {
    for ack in [true, false] {
        for fault in [
            CommitFault::NotYetVisible,
            CommitFault::ForeignBinding,
            CommitFault::Unavailable,
            CommitFault::LookupStalled,
        ] {
            let mut a = agent()?;
            a.store.commit_fault = fault;
            let r = if ack {
                alert_ack_request(&mut a)?
            } else {
                request()?
            };
            assert_eq!(a.deliver(json!([r])).await, Ok(()));
            assert!(a.store.commit_attempted.load(Ordering::Relaxed));
            assert_eq!(a.store.recovery_reads.load(Ordering::Relaxed), 1);
            assert_eq!(a.store.rejected_audits, 0);
            assert!(a.transport.calls.lock().map_err(|_| "poisoned")?.is_empty());
        }
    }
    Ok(())
}

#[tokio::test]
async fn known_precommit_error_still_sends_one_rejection() -> Result<(), WireError> {
    let mut a = agent()?;
    let r = alert_ack_request(&mut a)?;
    a.deliver(json!([r])).await.map_err(|e| format!("{e:?}"))?;
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1["status"], "rejected");
    assert_eq!(a.store.rejected_audits, 1);
    assert!(!a.store.commit_attempted.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test]
async fn prejournal_query_refusal_retries_the_same_signed_body() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut request = request()?;
    request.params["unexpected"] = json!(true);
    resign(&mut request)?;
    let refusal = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(refusal.status, Status::Rejected);
    assert!(refusal.result.is_none());
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    let body = serde_json::to_value(refusal)?;
    agent.transport.reject_first_result = true;

    let retry = agent.publish(&request, body.clone(), true).await;
    assert_eq!(
        retry.as_ref(),
        Some(&body),
        "first POST must leave the refusal queued"
    );
    let retry = retry.ok_or("missing query refusal retry")?;
    assert_eq!(agent.publish(&request, retry, true).await, None);
    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(posts, vec![body.clone(), body.clone()]);
    ResultSchemaRevision::V1.decode(body, &agent.signing_key.verifying_key())?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stalled_commit_reply_is_bounded_and_indeterminate() {
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(6),
        crate::store::commit_retained_result(std::future::pending()),
    )
    .await;
    assert!(matches!(result, Ok(Err(FinishError::CommitUnknown))));
}

#[tokio::test]
async fn retained_wealth_with_public_identity_binding_is_refused() -> Result<(), WireError> {
    let mut a = agent()?;
    let op = Operation::AnalyticsQuery;
    let worlds = ["w-antica".to_string()].into_iter().collect();
    a.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds,
        },
    );
    let mut r = request()?;
    r.operation = op.name().into();
    r.risk_class = RiskClass::R1;
    r.target.world_id = Some("w-antica".into());
    r.actor.permission = op.permission().into();
    r.params = json!({"query_id":"top_wealth","params":{"limit":1},"grain":"hour",
        "from":"2026-11-05T12:00:00Z","to":"2026-11-05T13:00:00Z"});
    resign(&mut r)?;

    let rules = &a.policy.operations[op.name()];
    let binding = digest(&(
        &r.operation,
        r.operation_version,
        &r.target,
        &r.actor.admin_id,
        &rules.worlds,
        &a.config.worlds,
        &a.config.nodes,
        digest(&r.params)?,
    ))?;
    let mut retained = response(&r);
    retained.result = Some(OperationResult::AnalyticsQuery(serde_json::from_value(
        json!({
            "query_id":"top_wealth","filters":r.params,"metric_revision":
                "adm-c1-current-equipment-backpack-depot-inbox-trees-bank-min-character-sha256-v1",
            "watermark":null,"completeness":"PARTIAL",
            "context":{"world_id":"w-antica","world_age_days":1,"active_characters":null,
                "ruleset_revision":"test","content_revision":"test"},
            "rows":[{"rank":1,"analytics_actor_id":"public-hash","gold":"100"}]
        }),
    )?));
    retained.signature = sign(&retained, &key())?;
    a.store
        .results
        .lock()
        .map_err(|_| "poisoned")?
        .insert(r.admin_operation_id.clone(), (binding, retained));

    let result = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        result.error.map(|detail| detail.code),
        Some(E::AdmIdempotencyConflict)
    );
    assert!(result.result.is_none());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stalled_nonce_and_rejection_audit_cannot_hold_delivery() -> Result<(), WireError> {
    let mut a = agent()?;
    a.store.stall_nonce = true;
    a.store.stall_audit = true;
    let result = tokio::time::timeout(std::time::Duration::from_secs(11), a.process(&request()?))
        .await?
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        result.error.map(|detail| detail.code),
        Some(E::AdmTargetUnavailable)
    );
    assert!(result.game_ledger_id.is_none());
    assert_eq!(a.store.rejected_audits, 1);
    assert!(!a.store.commit_attempted.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test]
async fn node_executor_preserves_ledger_evidence_and_ambiguous_outcomes() -> Result<(), WireError> {
    use crate::config::NodeAdminConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{UnixListener, UnixStream};

    struct SocketPath(std::path::PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let path = SocketPath(std::env::temp_dir().join(format!("adm-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let node = uuid::Uuid::now_v7().to_string();
    let world = uuid::Uuid::now_v7().to_string();
    let clock = Arc::new(AtomicI64::new(NOW));
    let base = agent()?;
    let mut agent = Agent::new(
        base.config,
        base.policy,
        base.transport,
        base.read_pool,
        base.store,
        SharedClock(clock.clone()),
        base.signing_key,
    );
    agent.config.worlds = vec![world.clone()];
    agent.config.nodes = vec![node.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: world.clone(),
        node_id: node.clone(),
        node_uid: peer.peer_cred()?.uid(),
    });
    let op = Operation::PlayerKick;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world.clone()].into(),
        },
    );
    let mut r = request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = op.minimum();
    r.actor.permission = op.permission().into();
    r.reason = Some(Reason {
        code: "TEST".into(),
        text: "socket outcome conformance".into(),
        ticket_ref: None,
    });
    r.target.world_id = Some(world);
    r.target.node_id = Some(node);
    r.target.character_id = Some(uuid::Uuid::now_v7().to_string());
    r.params = json!({
        "expected_game_session_id":uuid::Uuid::now_v7().to_string(),
        "expected_session_generation":"2"
    });

    r.operation_version = 2;
    let ledger = uuid::Uuid::now_v7().to_string();
    let receipt = NodeReceipt {
        ledger_id: ledger.clone(),
        request_id: r.request_id.clone(),
        operation_id: r.admin_operation_id.clone(),
        completed_at: r.issued_at.clone(),
        preview: None,
        preview_revision: None,
        result: NodeResult::PlayerKick(KickResult {
            fenced_session_generation: SessionGeneration::try_from("2".to_string())?,
        }),
    };
    let session = r.params["expected_game_session_id"]
        .as_str()
        .ok_or("missing kick session selector")?
        .to_owned();
    let kick_preview = || -> Result<NodeAdminReply, WireError> {
        let effects = vec![Effect {
            aggregate: "session_fence".into(),
            id: session.clone(),
            before_revision: Some("2".into()),
            after_revision: None,
        }];
        Ok(NodeAdminReply::KickPreview {
            result: KickResult {
                fenced_session_generation: SessionGeneration::try_from("2".to_string())?,
            },
            preview: Preview {
                digest: digest(&effects)?,
                effects,
            },
        })
    };
    for (nonce, reply) in [
        (2, NodeAdminReply::ReadFailed),
        (3, NodeAdminReply::IssuedUnknown),
        (
            4,
            NodeAdminReply::Completed {
                receipt: Box::new(receipt.clone()),
            },
        ),
        (6, kick_preview()?),
    ] {
        if nonce != 4 {
            r.request_id = uuid::Uuid::now_v7().to_string();
            r.admin_operation_id = uuid::Uuid::now_v7().to_string();
        } else {
            r.request_id.clone_from(&receipt.request_id);
            r.admin_operation_id.clone_from(&receipt.operation_id);
        }
        r.dry_run = nonce == 6;
        r.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
        resign(&mut r)?;
        let writer_offline = agent.store.writer_offline.clone();
        let serve = async {
            let (mut socket, _) = listener.accept().await?;
            let length = socket.read_u32().await? as usize;
            assert!(length <= NODE_ADMIN_MAX_FRAME);
            let mut bytes = vec![0; length];
            socket.read_exact(&mut bytes).await?;
            let sent: NodeAdminRequest = serde_json::from_value(parse_json(&bytes)?)?;
            assert_eq!(sent.request.signature, r.signature);
            if matches!(
                reply,
                NodeAdminReply::IssuedUnknown | NodeAdminReply::KickPreview { .. }
            ) {
                writer_offline.store(true, Ordering::Relaxed);
            }
            let bytes = serde_json::to_vec(&reply)?;
            socket.write_u32(u32::try_from(bytes.len())?).await?;
            socket.write_all(&bytes).await?;
            Ok::<_, WireError>(())
        };
        if nonce == 3 {
            let mut next = request()?;
            next.nonce = URL_SAFE_NO_PAD.encode([5; 16]);
            next.request_id = uuid::Uuid::now_v7().to_string();
            next.admin_operation_id.clone_from(&next.request_id);
            resign(&mut next)?;
            agent
                .transport
                .batches
                .lock()
                .map_err(|_| "poisoned")?
                .extend([json!([&r, &next]), serde_json::Value::Null]);
            let (served, result) = tokio::join!(serve, agent.run());
            served?;
            assert_eq!(result, Err(E::AdmInvalidParams));
            {
                let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
                assert_eq!(
                    calls.iter().filter(|(name, _)| name == "channel").count(),
                    2
                );
                assert!(!calls.iter().any(|(name, _)| name == "results"));
            }
            // Simulate the receipt becoming readable after the socket reply was lost.
            writer_offline.store(false, Ordering::Relaxed);
            let late_receipt = NodeReceipt {
                request_id: r.request_id.clone(),
                operation_id: r.admin_operation_id.clone(),
                ..receipt.clone()
            };
            agent.store.node_receipt = Some((node_command_binding(&r)?, late_receipt));
            {
                let mut pending = agent.store.pending.lock().map_err(|_| "poisoned")?;
                for id in [&r.request_id, &next.request_id] {
                    pending.get_mut(id).ok_or("missing delivery")?.retry_at =
                        tokio::time::Instant::now();
                }
            }
            agent.reconcile().await.map_err(|e| format!("{e:?}"))?;
            let posts = agent
                .transport
                .take_results()
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(posts.len(), 2);
            let body = posts
                .iter()
                .find(|body| body["request_id"] == r.request_id)
                .ok_or("missing late result")?;
            assert!(
                posts
                    .iter()
                    .any(|body| body["request_id"] == next.request_id
                        && body["status"] == "succeeded")
            );
            assert_eq!(body["status"], "succeeded");
            assert_eq!(body["game_ledger_id"], ledger);
            assert_eq!(body["completed_at"], receipt.completed_at);
            assert!(
                !agent
                    .store
                    .pending
                    .lock()
                    .map_err(|_| "poisoned")?
                    .contains_key(&r.request_id)
            );
            continue;
        }
        if nonce == 6 {
            let (served, delivered) = tokio::join!(serve, agent.deliver(json!([&r])));
            served?;
            delivered.map_err(|e| format!("{e:?}"))?;
            let posts = agent
                .transport
                .take_results()
                .map_err(|e| format!("{e:?}"))?;
            let body = posts
                .last()
                .ok_or("writer outage suppressed the kick preview")?;
            assert_eq!(
                body["request_id"], r.request_id,
                "writer outage suppressed the kick preview"
            );
            assert_eq!(body["admin_operation_id"], r.admin_operation_id);
            assert_eq!(body["dry_run_preview"]["effects"][0]["id"], session);
            assert!(body["game_ledger_id"].is_null());
            super::assert_platform_preview(body, "2");
            verify_signature(
                body,
                body["signature"].as_str().ok_or("missing signature")?,
                &key().verifying_key(),
            )?;
            continue;
        }
        let (served, result) = tokio::join!(serve, agent.process(&r));
        served?;
        match nonce {
            2 | 3 => assert!(matches!(result, Err(E::AdmTargetUnavailable))),
            _ => {
                let response = result.map_err(|e| format!("{e:?}"))?;
                assert_eq!(response.game_ledger_id.as_deref(), Some(ledger.as_str()));
                assert_eq!(response.completed_at, Some(r.issued_at.clone()));
                assert!(response.result.as_ref().is_some_and(|result| {
                    matches!(result, OperationResult::PlayerKick(kick) if kick.fenced_session_generation.as_str() == "2")
                }));
                verify_signature(&response, &response.signature, &key().verifying_key())?;
            }
        }
    }
    assert_eq!(agent.store.results.lock().map_err(|_| "poisoned")?.len(), 1);
    assert_eq!(agent.store.rejected_audits, 0);

    // The definitive stale-generation reply precedes expiry. Recovery observes a
    // later clock before the refusal is pinned and the result POST is attempted.
    r.request_id = uuid::Uuid::now_v7().to_string();
    r.admin_operation_id = uuid::Uuid::now_v7().to_string();
    r.nonce = URL_SAFE_NO_PAD.encode([8; 16]);
    r.expires_at = "2026-11-05T12:00:01Z".into();
    r.dry_run = false;
    resign(&mut r)?;
    agent.store.writer_offline.store(false, Ordering::Relaxed);
    agent.store.receipt_read_clock = Some(clock.clone());
    agent.transport.result_ack = Some(serde_json::Value::Null);
    let stale = async {
        let (mut socket, _) = listener.accept().await?;
        let mut bytes = vec![0; socket.read_u32().await? as usize];
        socket.read_exact(&mut bytes).await?;
        let request: NodeAdminRequest = serde_json::from_value(parse_json(&bytes)?)?;
        assert_eq!(request.request.signature, r.signature);
        let reply = serde_json::to_vec(&NodeAdminReply::NotIssued {
            code: E::AdmPreconditionFailed,
        })?;
        socket.write_u32(u32::try_from(reply.len())?).await?;
        socket.write_all(&reply).await?;
        Ok::<_, WireError>(())
    };
    let (served, delivered) = tokio::join!(stale, agent.deliver(json!([&r])));
    served?;
    delivered.map_err(|e| format!("{e:?}"))?;
    assert_eq!(clock.load(Ordering::Relaxed), NOW + 2);
    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    let [body] = posts.as_slice() else {
        return Err("missing stale-generation refusal".into());
    };
    assert_eq!(body["error"]["code"], "ADM_PRECONDITION_FAILED");
    assert_eq!(body["completed_at"], "2026-11-05T12:00:00Z");
    assert_eq!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .get(&r.request_id)
            .and_then(|item| item.row.body.as_ref()),
        Some(body)
    );
    agent.store.receipt_read_clock = None;
    clock.store(NOW, Ordering::Relaxed);

    // A new command reaches an absent socket while the writer is available.
    // The receipt lookup fails only after the exact legacy journal is read.
    drop(listener);
    agent.store.writer_offline.store(false, Ordering::Relaxed);
    agent.store.fail_node_receipt = true;
    agent.transport.result_ack = Some(serde_json::Value::Null);
    r.dry_run = false;
    r.request_id = uuid::Uuid::now_v7().to_string();
    r.admin_operation_id = uuid::Uuid::now_v7().to_string();
    r.nonce = URL_SAFE_NO_PAD.encode([7; 16]);
    resign(&mut r)?;
    agent
        .deliver(json!([&r]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    let [body] = posts.as_slice() else {
        return Err("writer failed at receipt lookup and suppressed the not-issued refusal".into());
    };
    assert_eq!(body["request_id"], r.request_id);
    assert_eq!(body["admin_operation_id"], r.admin_operation_id);
    assert_eq!(body["error"]["code"], "ADM_TARGET_UNAVAILABLE");
    assert!(body["game_ledger_id"].is_null());
    verify_signature(
        body,
        body["signature"].as_str().ok_or("missing signature")?,
        &key().verifying_key(),
    )?;

    agent.store.writer_offline.store(false, Ordering::Relaxed);
    agent
        .deliver(json!([&r]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn delivery_preserves_retained_signed_world_json() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut r = request()?;
    r.operation = Operation::WorldGet.name().into();
    r.actor.permission = Operation::WorldGet.permission().into();
    r.target.world_id = Some("w-antica".into());
    let rule = crate::policy::OperationPolicy {
        min_risk_class: RiskClass::R0,
        allowed_permissions: [r.actor.permission.clone()].into(),
        worlds: ["w-antica".into()].into(),
    };
    let binding = digest(&(
        &r.operation,
        r.operation_version,
        &r.target,
        &r.actor.admin_id,
        &rule.worlds,
        &agent.config.worlds,
        &agent.config.nodes,
        digest(&r.params)?,
    ))?;
    agent.policy.operations.insert(r.operation.clone(), rule);
    resign(&mut r)?;

    for include_null in [false, true] {
        let mut original = serde_json::to_value(response(&r))?;
        original["result"] = json!({
            "world_id": "w-antica", "name": "Antica", "state": "open", "channels": [],
            "ruleset_revision": "", "content_revision": "", "map_revision": "", "policy_revision": ""
        });
        if include_null {
            original["result"]["admission_revision"] = serde_json::Value::Null;
        }
        original["signature"] = json!(sign(&original, &key())?);
        let typed: Response = serde_json::from_value(original.clone())?;
        assert!(
            serde_json::to_value(&typed)?["result"]
                .get("admission_revision")
                .is_none()
        );
        agent
            .store
            .results
            .lock()
            .map_err(|_| "poisoned")?
            .insert(r.admin_operation_id.clone(), (binding.clone(), typed));
        agent.store.original_wire = Some(original.clone());
        agent
            .deliver(json!([r]))
            .await
            .map_err(|e| format!("{e:?}"))?;
        let mut calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        let (endpoint, delivered) = calls.pop().ok_or("missing replay")?;
        assert_eq!(endpoint, "results");
        assert!(delivered["result"].get("admission_revision").is_none());
        if !include_null {
            assert_eq!(canonical(&delivered)?, canonical(&original)?);
        }
        verify_signature(
            &delivered,
            delivered["signature"].as_str().ok_or("missing signature")?,
            &key().verifying_key(),
        )?;
        r.nonce = URL_SAFE_NO_PAD.encode([17; 16]);
        resign(&mut r)?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn migration_staging_does_not_block_ordinary_delivery() -> Result<(), WireError> {
    let mut agent = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 1, NOW + 1800)?;
    let op = Operation::DbMigrationsApply;
    agent.config.adm_g18_migrations = Some(crate::store::MigrationRoute {
        database_id: "game-eu1".into(),
        credential_file: "/unused".into(),
    });
    agent.config.negotiate_wire_versions = true;
    let ordinary = request()?;
    agent.transport.hello_reply = json!({
        "operations": [{"operation": op.name(),"version":1}, {"operation":ordinary.operation,"version":1}],
        "result_schema_revisions":[1,2],
    });
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: agent.config.worlds.iter().cloned().collect(),
        },
    );
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g18/db.migrations.apply.json"
    ))?;
    let mut migration = ordinary.clone();
    migration.operation = op.name().into();
    migration.request_id = uuid::Uuid::now_v7().to_string();
    migration.admin_operation_id = uuid::Uuid::now_v7().to_string();
    migration.nonce = URL_SAFE_NO_PAD.encode([11; 16]);
    migration.kind = Kind::Command;
    migration.dry_run = true;
    migration.risk_class = RiskClass::R4;
    migration.params = fixture["dry_run_request"]["params"].clone();
    migration.reason = serde_json::from_value(fixture["dry_run_request"]["reason"].clone())?;
    migration.actor.permission = op.permission().into();
    migration.actor.step_up_at = Some(migration.issued_at.clone());
    resign(&mut migration)?;
    let started = Arc::new(tokio::sync::Notify::new());
    agent.store.migration_started = Some(started.clone());
    agent
        .transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([migration, ordinary]));
    let ordinary_id = ordinary.request_id.clone();
    let (run, observed) = tokio::join!(
        tokio::time::timeout(std::time::Duration::from_secs(3), agent.run()),
        tokio::time::timeout(std::time::Duration::from_secs(2), started.notified()),
    );
    observed?;
    assert!(run.is_err());
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    assert!(
        calls
            .iter()
            .any(|(path, body)| path == "results" && body["request_id"] == ordinary_id)
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn reconciles_store_commit_without_platform_redelivery() -> Result<(), WireError> {
    let mut agent = agent()?;
    let request = request()?;
    agent.store.commit_fault = CommitFault::VisibleOnRetry;
    agent
        .transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([request]));
    let timed = tokio::time::timeout(std::time::Duration::from_secs(22), agent.run()).await;
    assert!(timed.is_err());
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let posts: Vec<_> = calls.iter().filter(|(path, _)| path == "results").collect();
    assert_eq!(posts.len(), 1, "the agent must settle the commit itself");
    assert_eq!(posts[0].1["request_id"], request.request_id);
    assert_eq!(posts[0].1["status"], "succeeded");
    Ok(())
}

#[tokio::test]
async fn generation_only_v1_kick_is_refused_before_socket_dispatch() -> Result<(), WireError> {
    let mut agent = agent()?;
    let world = "w-antica".to_owned();
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: std::env::temp_dir().join(uuid::Uuid::now_v7().to_string()),
        world_id: world.clone(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: 1,
    });
    let op = Operation::PlayerKick;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world.clone()].into(),
        },
    );
    let mut r = request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = op.minimum();
    r.actor.permission = op.permission().into();
    r.target.world_id = Some(world);
    r.target.character_id = Some(uuid::Uuid::now_v7().to_string());
    r.params = json!({"expected_session_generation":"1"});
    r.reason = Some(Reason {
        code: "TEST".into(),
        text: "generation-only selector".into(),
        ticket_ref: None,
    });
    resign(&mut r)?;
    agent
        .deliver(json!([r]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let (_, body) = calls.first().ok_or("missing refusal")?;
    assert_eq!(body["error"]["code"], "ADM_PRECONDITION_FAILED");
    assert!(agent.store.nonces.is_empty());
    Ok(())
}

#[test]
fn negotiated_versions_gate_dispatch_and_sign_the_result_revision() -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    check_negotiated_dispatch_and_retry().await?;
                    check_result_revision_default_and_incompatible_hello().await
                })
        })?
        .join()
        .map_err(|_| "negotiated agent channel worker failed")?
}

#[tokio::test]
async fn negotiated_staff_requires_revision_two_before_nonce_claim() -> Result<(), WireError> {
    let mut a = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[23; 32]);
    enable_environment_trust(&mut a, "staging", &result_key, NOW - 10, NOW + 60)?;
    a.config.negotiate_wire_versions = true;
    let op = Operation::StaffWarning;
    a.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [op.permission().into()].into(),
            worlds: a.config.worlds.iter().cloned().collect(),
        },
    );
    a.transport.hello_reply = json!({
        "operations": [{"operation": op.name(), "version": 1}],
        "result_schema_revisions": [1],
    });
    let mut r = request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R3;
    r.target.account_ref = Some("019a5620-0000-7000-8000-000000000041".into());
    r.actor.permission = op.permission().into();
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.reason = Some(Reason {
        code: "RULE01".into(),
        text: "Please follow the rules.".into(),
        ticket_ref: None,
    });
    r.params = json!({"sanction_id": "first-warning", "sanction_revision": 1, "evidence_refs": []});
    resign(&mut r)?;

    assert_eq!(a.hello().await, Ok(()));
    let refused = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(refused.error.map(|e| e.code), Some(E::AdmUnknownOperation));
    assert!(a.store.nonces.is_empty());

    a.transport.hello_reply["result_schema_revisions"] = json!([1, 2]);
    assert_eq!(a.hello().await, Ok(()));
    let _ = a.process(&r).await;
    assert!(a.store.nonces.contains_key(&r.nonce));
    Ok(())
}

/// Until the switch is on, Platform gets only codes its pinned schema holds.
#[test]
fn event_refusals_use_fallback_codes_until_the_switch_is_on() -> Result<(), WireError> {
    let mut a = agent()?;
    let r = request()?;
    for (code, fallback, retryable) in [
        (E::EventCleanupUnsafe, E::AdmPreconditionFailed, false),
        (
            E::EventDefinitionUnapproved,
            E::AdmPreconditionFailed,
            false,
        ),
        (E::EventScheduleConflict, E::AdmPreconditionFailed, false),
        (E::EventTransitionInvalid, E::AdmPreconditionFailed, false),
        (E::WorldNotReady, E::AdmTargetUnavailable, true),
        (E::AdmBusy, E::AdmBusy, true),
    ] {
        for (enabled, sent) in [(false, fallback), (true, code)] {
            a.config.event_error_codes_enabled = enabled;
            let response = a.response(&r, Err(code)).map_err(|e| format!("{e:?}"))?;
            let error = response.error.as_ref().ok_or("missing error")?;
            assert_eq!((error.code, error.retryable), (sent, retryable));
            assert_eq!(error.message, format!("{sent:?}"));
            verify_signature(
                &response,
                &response.signature,
                &a.signing_key.verifying_key(),
            )?;
        }
    }
    assert!(!Config::parse(AGENT_CONFIG)?.event_error_codes_enabled);
    let on = format!("{AGENT_CONFIG}\nevent_error_codes_enabled = true");
    assert!(Config::parse(&on)?.event_error_codes_enabled);
    Ok(())
}

async fn check_negotiated_dispatch_and_retry() -> Result<(), WireError> {
    let mut a = agent()?;
    a.config = Config::parse(&format!("{AGENT_CONFIG}\nnegotiate_wire_versions = true"))?;
    a.transport.hello_reply = json!({
        "operations": [
            {"operation": "admin.policy.get", "version": 2},
            {"operation": "sanction.ban.account", "version": 1}
        ],
        "result_schema_revisions": [1, 2]
    });
    let r = request()?;
    assert_eq!(a.hello().await, Ok(()));
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    assert!(a.store.nonces.is_empty());
    {
        let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
        assert_eq!(calls[0].1["result_schema_revisions"], json!([1, 2]));
        assert!(
            calls[0].1["operations"]
                .as_array()
                .ok_or("operations")?
                .contains(&json!({"operation": "admin.policy.get", "version": 1}))
        );
        assert_eq!(calls[1].1["error"]["code"], "ADM_UNKNOWN_OPERATION");
    }

    a.transport.hello_reply["operations"][0]["version"] = json!(1);
    a.transport.result_ack = Some(json!({"status":"retry"}));
    assert_eq!(a.hello().await, Ok(()));
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    let body = a.store.pending.lock().map_err(|_| "poisoned")?[&r.request_id]
        .row
        .body
        .clone()
        .ok_or("pending body")?;
    assert_eq!(body["status"], "succeeded");
    assert_eq!(body["result_schema_revision"], 2);
    verify_signature(
        &body,
        body["signature"].as_str().ok_or("signature")?,
        &a.signing_key.verifying_key(),
    )?;

    a.transport.hello_reply["result_schema_revisions"] = json!([1]);
    assert_eq!(a.hello().await, Ok(()));
    a.store.make_due(&r)?;
    assert_eq!(a.reconcile().await, Ok(()));
    assert_eq!(a.transport.calls.lock().map_err(|_| "poisoned")?.len(), 5);

    a.transport.hello_reply["result_schema_revisions"] = json!([1, 2]);
    a.transport.result_ack = None;
    assert_eq!(a.hello().await, Ok(()));
    a.store.make_due(&r)?;
    assert_eq!(a.reconcile().await, Ok(()));
    assert!(a.store.pending.lock().map_err(|_| "poisoned")?.is_empty());
    {
        let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
        assert_eq!(calls.last(), Some(&("results".into(), body)));
    }

    let vector = parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.ban.account-valid.json"
    ))?;
    let account_request = serde_json::from_value(vector["request"].clone())?;
    let pending = a
        .pending_account_result(&account_request, PendingAccountResult::Accepted, None)
        .map_err(|e| format!("{e:?}"))?;
    let response = ResultSchemaRevision::V2.decode(pending, &a.signing_key.verifying_key())?;
    assert_eq!(response.status, Status::Accepted);
    assert!(response.result.is_none());
    Ok(())
}

async fn check_result_revision_default_and_incompatible_hello() -> Result<(), WireError> {
    let mut a = agent()?;
    a.transport.hello_reply = json!({
        "operations": [{"operation": "admin.policy.get", "version": 1}],
        "result_schema_revisions": [1, 2]
    });
    assert_eq!(a.hello().await, Ok(()));
    let r = request()?;
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    {
        let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
        assert!(calls[0].1.get("result_schema_revisions").is_none());
        assert!(calls[1].1.get("result_schema_revision").is_none());
        assert_eq!(calls[1].1["status"], "succeeded");
    }

    let mut a = agent()?;
    a.config = Config::parse(&format!("{AGENT_CONFIG}\nnegotiate_wire_versions = true"))?;
    a.transport.hello_reply = json!({
        "operations": [{"operation": "admin.policy.get", "version": 1}],
        "result_schema_revisions": [3]
    });
    assert_eq!(a.hello().await, Err(E::AdmInvalidParams));
    assert_eq!(a.process(&r).await.err(), Some(E::AdmTargetUnavailable));
    assert!(a.store.nonces.is_empty());

    a.transport.hello_reply = serde_json::Value::Null;
    assert_eq!(a.hello().await, Ok(()));
    assert_eq!(a.deliver(json!([&r])).await, Ok(()));
    let calls = a.transport.calls.lock().map_err(|_| "poisoned")?;
    assert!(calls[2].1.get("result_schema_revision").is_none());
    assert_eq!(calls[2].1["status"], "succeeded");
    Ok(())
}

fn gpo_1_fixture() -> Result<serde_json::Value, WireError> {
    Ok(parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-1/world-maintenance-control.v1.json"
    ))?)
}

fn gpo_1_signed_request(fixture: &serde_json::Value, name: &str) -> Result<Request, WireError> {
    let mut request: Request = serde_json::from_value(fixture[name].clone())?;
    request.signer_key_id = "platform-admin-signer-1".into();
    request.issued_at = "2026-11-05T12:00:00Z".into();
    request.expires_at = "2026-11-05T12:01:00Z".into();
    request.actor.mfa_at.clone_from(&request.issued_at);
    request.actor.step_up_at = Some(request.issued_at.clone());
    for approval in &mut request.approvals {
        approval.approved_at.clone_from(&request.issued_at);
    }
    resign(&mut request)?;
    Ok(request)
}

fn gpo_1_agent_route(
    agent: &mut Agent<FakeTransport, MemoryStore, FixedClock>,
    request: &Request,
    socket_path: &std::path::Path,
    node_uid: u32,
) -> Result<(), WireError> {
    let world = request.target.world_id.clone().ok_or("fixture World ID")?;
    let node = uuid::Uuid::now_v7().to_string();
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: socket_path.into(),
        world_id: world.clone(),
        node_id: node.clone(),
        node_uid,
    });
    agent.config.worlds = vec![world.clone()];
    agent.config.nodes = vec![node];
    agent.policy.operations.insert(
        request.operation.clone(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R4,
            allowed_permissions: [request.actor.permission.clone()].into(),
            worlds: [world].into(),
        },
    );
    Ok(())
}

#[tokio::test]
async fn gpo_1_agent_requires_environment_opt_in_and_refuses_bad_input_expiry_and_stale_preview()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let fixture = gpo_1_fixture()?;
    let request = gpo_1_signed_request(&fixture, "preview_request")?;
    let node = uuid::Uuid::now_v7();
    let path = std::env::temp_dir().join(format!("adm-gpo1-{node}.sock"));
    gpo_1_agent_route(&mut agent, &request, &path, 1)?;
    let result = agent
        .process(&request)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        result
            .error
            .ok_or("operation needs environment trust")?
            .code,
        E::AdmUnknownOperation
    );
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );

    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 60, NOW + 60)?;
    gpo_1_agent_route(&mut agent, &request, &path, 1)?;

    let mut invalid = request.clone();
    invalid.params["unrecognized"] = json!(true);
    let mut expired = request.clone();
    expired.expires_at.clone_from(&expired.issued_at);
    let mut stale = request;
    stale.dry_run = false;
    stale.approvals = serde_json::from_value(json!([{
        "admin_id":"independent-approver","approval_id":"approval-1","approved_at":stale.issued_at
    }]))?;
    stale.params["preview_digest"] =
        fixture["preview_response"]["dry_run_preview"]["digest"].clone();
    for (index, (mut request, expected)) in [
        (invalid, E::AdmInvalidParams),
        (expired, E::AdmExpired),
        (stale, E::AdmPreviewStale),
    ]
    .into_iter()
    .enumerate()
    {
        request.nonce = URL_SAFE_NO_PAD.encode([41 + u8::try_from(index)?; 16]);
        resign(&mut request)?;
        let result = agent
            .process(&request)
            .await
            .map_err(|error| format!("{error:?}"))?;
        let refusal = result
            .error
            .as_ref()
            .ok_or("expected signed Game refusal")?;
        assert_eq!(refusal.code, expected);
        assert!(result.result.is_none());
        verify_signature(&result, &result.signature, &result_key.verifying_key())?;
    }
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn gpo_1_agent_publishes_the_typed_node_preview_and_job_admission_receipt()
-> Result<(), WireError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{UnixListener, UnixStream};

    struct SocketPath(std::path::PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let fixture = gpo_1_fixture()?;
    let path =
        SocketPath(std::env::temp_dir().join(format!("adm-gpo1-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _) = UnixStream::pair()?;
    let mut agent = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 60, NOW + 60)?;
    agent.store.trusted_preview =
        Some(serde_json::from_value(fixture["preview_artifact"].clone())?);
    for (request_name, response_name) in [
        ("preview_request", "preview_response"),
        ("execution_request", "admission_response"),
    ] {
        let request = gpo_1_signed_request(&fixture, request_name)?;
        let expected = &fixture[response_name];
        gpo_1_agent_route(&mut agent, &request, &path.0, peer.peer_cred()?.uid())?;
        let reply: NodeAdminReply = serde_json::from_value(json!({
            "outcome":"completed","receipt":{
                "ledger_id":expected["game_ledger_id"],"request_id":request.request_id,
                "operation_id":request.admin_operation_id,"completed_at":request.issued_at,
                "preview":expected["dry_run_preview"],
                "result":{"operation":request.operation,"result":expected["result"]}
            }
        }))?;
        let serve = async {
            let (mut stream, _) = listener.accept().await?;
            let size = stream.read_u32().await?;
            assert!(usize::try_from(size)? <= NODE_ADMIN_MAX_FRAME);
            let mut frame = vec![0; usize::try_from(size)?];
            stream.read_exact(&mut frame).await?;
            let frame: NodeAdminRequest = serde_json::from_value(parse_json(&frame)?)?;
            assert_eq!(frame.agent_id, "test-agent");
            assert_eq!(canonical(&frame.request)?, canonical(&request)?);
            let bytes = serde_json::to_vec(&reply)?;
            stream.write_u32(u32::try_from(bytes.len())?).await?;
            stream.write_all(&bytes).await?;
            Ok::<_, WireError>(())
        };
        let (served, result) = tokio::time::timeout(std::time::Duration::from_secs(6), async {
            tokio::join!(serve, agent.process(&request))
        })
        .await?;
        served?;
        let result = result.map_err(|error| format!("{error:?}"))?;
        assert_eq!(result.status, Status::Succeeded);
        assert_eq!(serde_json::to_value(&result.result)?, expected["result"]);
        assert_eq!(
            serde_json::to_value(&result.dry_run_preview)?,
            expected["dry_run_preview"]
        );
        verify_signature(&result, &result.signature, &result_key.verifying_key())?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_rejected_result_post_keeps_polling_and_retries_the_same_signed_body()
-> Result<(), WireError> {
    let mut agent = agent()?;
    agent.transport.reject_first_result = true;
    let request = request()?;
    agent
        .transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([request]));
    let timed = tokio::time::timeout(std::time::Duration::from_secs(16), agent.run()).await;
    assert!(
        timed.is_err(),
        "the first result error must not stop the worker"
    );
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    assert!(calls.iter().filter(|(name, _)| name == "channel").count() >= 2);
    let bodies: Vec<_> = calls
        .iter()
        .filter(|(name, _)| name == "results")
        .map(|(_, body)| body)
        .collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0], bodies[1]);
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn previews_carry_the_revision_platform_approval_requires() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut request = request()?;
    request.operation = Operation::WorldStateSet.name().into();
    request.dry_run = true;
    let revision = uuid::Uuid::now_v7().to_string();
    for (prior, captures_sessions) in [(None, false), (Some(revision.as_str()), true)] {
        request.request_id = uuid::Uuid::now_v7().to_string();
        request.admin_operation_id = uuid::Uuid::now_v7().to_string();
        let mut effects = vec![Effect {
            aggregate: "world_admission".into(),
            id: "world".into(),
            before_revision: prior.map(str::to_owned),
            after_revision: None,
        }];
        if captures_sessions {
            effects.push(Effect {
                aggregate: "world_session_fence".into(),
                id: "world".into(),
                before_revision: None,
                after_revision: None,
            });
        }
        let receipt = serde_json::from_value(json!({
            "operation_id":request.admin_operation_id, "request_id":request.request_id,
            "ledger_id":uuid::Uuid::now_v7().to_string(), "completed_at":request.issued_at,
            "preview":{"digest":digest(&effects)?,"effects":effects},
            "preview_revision":prior.unwrap_or("0"),
            "result":{"operation":"world.state.set","result":{
                "previous_state":"open","state":"closed","sessions_kicked":u32::from(captures_sessions)
            }}
        }))?;
        agent.store.node_receipt = Some(("world-preview".into(), receipt));
        agent
            .store
            .journal("test-agent", 1, &request, "world-preview")
            .await
            .map_err(|e| format!("{e:?}"))?;
        agent.reconcile().await.map_err(|e| format!("{e:?}"))?;
        let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        let (endpoint, body) = calls.last().ok_or("missing preview result")?;
        assert_eq!(endpoint, "results");
        super::assert_platform_preview(body, prior.unwrap_or("0"));
    }
    request.operation = Operation::PlayerKick.name().into();
    request.operation_version = 2;
    request.params =
        json!({"expected_session_generation":"2","expected_game_session_id":"session"});
    let kick = agent
        .kick_preview_response(
            &request,
            "2".into(),
            Preview {
                digest: digest(&request.params)?,
                effects: vec![Effect {
                    aggregate: "session_fence".into(),
                    id: "session".into(),
                    before_revision: Some("2".into()),
                    after_revision: None,
                }],
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    super::assert_platform_preview(&serde_json::to_value(kick)?, "2");

    use oteryn_gameplay_durability::durability::platform_streams::enforcement::{
        AdminDecision, AdminProfile,
    };
    request.operation = Operation::SanctionBanAccount.name().into();
    let execute = uuid::Uuid::now_v7().to_string();
    let stream = uuid::Uuid::now_v7().to_string();
    request.params =
        json!({"operation_id":execute,"sanction_stream_id":stream,"decision_revision":1});
    let decision = AdminDecision {
        operation: &execute,
        stream: &stream,
        revision: 1,
        prior: None,
        profile: AdminProfile::BanAccount,
        account: Some("account"),
        character: None,
        worlds: &[],
        start: None,
        end: None,
        mute: None,
        binding_digest: "test",
    };
    let mut ban = response(&request);
    ban.result = Some(OperationResult::SanctionBanAccount(serde_json::from_value(
        json!({
            "operation_id":execute,"sanction_stream_id":stream,"decision_revision":1,
            "profile":"ban_account","sanction_state":"active","runtime_effect":"online_applied",
        }),
    )?));
    crate::store::finish_sanction_projection(&request, &decision, &mut ban, vec!["session".into()])
        .map_err(|e| format!("{e:?}"))?;
    super::assert_platform_preview(&serde_json::to_value(ban)?, "0");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn replacement_retires_old_epoch_results_without_stopping() -> Result<(), WireError> {
    let mut agent = agent()?;
    let request = request()?;
    agent
        .store
        .journal("test-agent", 1, &request, "old")
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent
        .store
        .save_delivery(
            "test-agent",
            1,
            &request,
            &json!({"request_id": request.request_id}),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent.config.owner_epoch += 1;
    agent.transport.superseded_result = Some(request.request_id);
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(6), agent.run())
            .await
            .is_err()
    );
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    assert!(!calls.iter().any(|(endpoint, _)| endpoint == "results"));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stalled_reconciliation_keeps_the_channel_poll_live() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut old = request()?;
    old.request_id = uuid::Uuid::now_v7().to_string();
    agent
        .store
        .journal("test-agent", 1, &old, "stalled")
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent
        .store
        .save_delivery(
            "test-agent",
            1,
            &old,
            &json!({"request_id": old.request_id}),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent.transport.stalled_result = Some(old.request_id.clone());
    agent.transport.long_poll = true;
    let request = request()?;
    agent
        .transport
        .batches
        .lock()
        .map_err(|_| "poisoned")?
        .push_back(json!([request]));
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(40), agent.run())
            .await
            .is_err()
    );
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    for id in [&old.request_id, &request.request_id] {
        assert!(
            calls
                .iter()
                .any(|(endpoint, body)| endpoint == "results" && body["request_id"] == *id)
        );
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn slow_receipt_read_still_delivers_the_committed_world_result() -> Result<(), WireError> {
    use std::time::Duration;

    let mut agent = agent()?;
    let mut request = request()?;
    request.operation = Operation::WorldStateSet.name().into();
    request.kind = Kind::Command;
    let receipt = NodeReceipt {
        ledger_id: uuid::Uuid::now_v7().to_string(),
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at: request.issued_at.clone(),
        preview: None,
        preview_revision: None,
        result: NodeResult::WorldStateSet(WorldStateResult {
            previous_state: WorldState::Open,
            state: WorldState::Closed,
            sessions_kicked: 0,
        }),
    };
    agent
        .store
        .journal("test-agent", 1, &request, "committed-world")
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent.store.node_receipt_delay = Duration::from_millis(4_500);
    agent.store.node_receipt = Some(("committed-world".into(), receipt.clone()));
    agent.store.fail_writer_after_node_receipt = true;

    assert!(
        tokio::time::timeout(Duration::from_secs(7), agent.run())
            .await
            .is_err()
    );
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let (_, posted) = calls
        .iter()
        .find(|(endpoint, _)| endpoint == "results")
        .ok_or("the committed World result never reached Platform")?;
    assert_eq!(posted["request_id"], receipt.request_id);
    assert_eq!(posted["game_ledger_id"], receipt.ledger_id);
    assert_eq!(posted["status"], "succeeded");
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stalled_journal_queries_allow_later_passes_to_deliver() -> Result<(), WireError> {
    use std::time::Duration;

    let mut agent = agent()?;
    let mut unresolved = request()?;
    unresolved.operation = Operation::WorldStateSet.name().into();
    let mut ready = request()?;
    ready.request_id = uuid::Uuid::now_v7().to_string();
    for request in [&unresolved, &ready] {
        agent
            .store
            .journal("test-agent", 1, request, "recovery")
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    // Saving the second row makes it due after the first two reconciliation ticks.
    agent
        .store
        .save_delivery(
            "test-agent",
            1,
            &ready,
            &json!({"request_id": ready.request_id}),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    agent.store.stall_next_due = true;
    agent.store.stall_node_receipt = true;

    assert!(
        tokio::time::timeout(Duration::from_secs(14), agent.run())
            .await
            .is_err()
    );
    let pending = agent.store.pending.lock().map_err(|_| "poisoned")?;
    assert!(pending.contains_key(&unresolved.request_id));
    assert!(
        !pending.contains_key(&ready.request_id),
        "stalled queries prevented a later pass from delivering the ready row"
    );
    Ok(())
}

#[tokio::test]
async fn definitive_result_is_posted_when_the_journal_save_fails() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.store.fail_save_delivery = true;
    let r = request()?;
    agent
        .deliver(json!([r]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let (endpoint, body) = calls.first().ok_or("definitive result was dropped")?;
    assert_eq!(endpoint, "results");
    assert_eq!(body["request_id"], r.request_id);
    assert_eq!(body["status"], "succeeded");
    verify_signature(
        body,
        body["signature"].as_str().ok_or("missing signature")?,
        &key().verifying_key(),
    )?;
    Ok(())
}

#[tokio::test]
async fn definitive_result_waits_for_a_confirmed_journal_binding() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.store.fail_save_delivery = true;
    agent.store.fail_bound_delivery_read = true;
    let r = request()?;
    agent
        .deliver(json!([r]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );

    agent.store.fail_save_delivery = false;
    agent.store.fail_bound_delivery_read = false;
    agent.reconcile().await.map_err(|e| format!("{e:?}"))?;
    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    let [body] = posts.as_slice() else {
        return Err("expected one definitive result after journal recovery".into());
    };
    assert_eq!(body["request_id"], r.request_id);
    assert_eq!(body["status"], "succeeded");
    verify_signature(
        body,
        body["signature"].as_str().ok_or("missing signature")?,
        &key().verifying_key(),
    )?;
    Ok(())
}

#[tokio::test]
async fn gpo10_only_advertises_enabled_timeline() -> Result<(), WireError> {
    let mut agent = agent()?;
    let operation = "incident.evidence.timeline.list";
    agent.hello().await.map_err(|e| format!("{e:?}"))?;
    let mut request = request()?;
    request.operation = operation.into();
    resign(&mut request)?;
    let result = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(result.error.map(|e| e.code), Some(E::AdmUnknownOperation));
    agent.policy.operations.insert(
        operation.into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: ["game.incident.evidence.read".into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    agent.hello().await.map_err(|e| format!("{e:?}"))?;
    let calls = agent
        .transport
        .calls
        .lock()
        .map_err(|_| "test transport lock")?;
    let hellos: Vec<_> = calls.iter().filter(|(name, _)| name == "hello").collect();
    let claims = |value: &serde_json::Value| {
        value["operations"].as_array().is_some_and(|ops| {
            ops.iter()
                .any(|op| op == &json!({"operation":operation,"version":1}))
        })
    };
    assert!(!claims(&hellos[0].1));
    assert!(claims(&hellos[1].1));
    Ok(())
}

fn gpo10_request() -> Result<Request, WireError> {
    Ok(serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-10/request.json"
    ))?)
}

fn gpo10_enable<T, S, C>(agent: &mut Agent<T, S, C>, request: &Request) -> Result<(), WireError> {
    let world = request
        .target
        .world_id
        .clone()
        .ok_or("fixture world missing")?;
    agent.config.worlds.push(world.clone());
    agent.policy.operations.insert(
        request.operation.clone(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: [request.actor.permission.clone()].into(),
            worlds: [world].into(),
        },
    );
    Ok(())
}

#[tokio::test]
async fn gpo10_channel_refuses_bad_input_expiry_and_out_of_profile_controls()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let valid = gpo10_request()?;
    gpo10_enable(&mut agent, &valid)?;
    for (index, expected) in [
        E::AdmInvalidParams,
        E::AdmInvalidParams,
        E::AdmExpired,
        E::AdmPreconditionFailed,
        E::EventFamilyDenied,
        E::WindowOutsideRetention,
        E::AdmInvalidParams,
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = valid.clone();
        match index {
            0 => request.params["unknown"] = json!(true),
            1 => request.params["preview_digest"] = json!("stale"),
            2 => {
                request.issued_at = "2026-11-05T11:59:00Z".into();
                request.expires_at = "2026-11-05T12:00:00Z".into();
            }
            3 => request.dry_run = true,
            4 => request.params["event_families"] = json!(["session_transition"]),
            5 => request.params["from"] = request.params["through"].clone(),
            6 => request.target.node_id = request.target.world_id.clone(),
            _ => return Err("missing case".into()),
        }
        request.nonce = URL_SAFE_NO_PAD.encode([u8::try_from(index)?; 16]);
        resign(&mut request)?;
        let refusal = agent
            .process(&request)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            refusal.error.map(|e| e.code),
            Some(expected),
            "case {index}"
        );
        assert!(refusal.result.is_none());
        assert!(refusal.dry_run_preview.is_none());
    }
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}

#[test]
fn gpo10_fixture_signatures_and_closed_result_match_catalog() -> Result<(), WireError> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/gpo-10");
    let op = Operation::IncidentEvidenceTimelineList;
    let mut samples = 0;
    for path in std::fs::read_dir(root)? {
        let path = path?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let body = parse_json(&std::fs::read(&path)?)?;
        let signature = body["signature"].as_str().ok_or("fixture signature")?;
        verify_signature(&body, signature, &key().verifying_key())?;
        if body.get("contract").is_some() {
            let request: Request = serde_json::from_value(body.clone())?;
            assert_eq!(request.operation, op.name());
            op.validate_versioned_params(request.operation_version, &request.params)?;
            assert_eq!(canonical(&request)?, canonical(&body)?);
        } else {
            let response: Response = serde_json::from_value(body.clone())?;
            if response.status == Status::Succeeded {
                op.validate_result(&body["result"])?;
                let mut open = body["result"].clone();
                open["unversioned_member"] = json!(false);
                assert!(op.validate_result(&open).is_err());
            } else {
                let error = response.error.as_ref().ok_or("fixture refusal")?;
                assert_eq!(error.retryable, error.code.retryable());
            }
            assert_eq!(canonical(&response)?, canonical(&body)?);
        }
        samples += 1;
    }
    assert_eq!(samples, 26);
    Ok(())
}

#[tokio::test]
async fn writer_outage_posts_the_bad_signature_refusal_without_a_ledger() -> Result<(), WireError> {
    let mut agent = agent()?;
    enable_environment_trust(
        &mut agent,
        "staging",
        &ed25519_dalek::SigningKey::from_bytes(&[17; 32]),
        NOW - 1,
        NOW + 60,
    )?;
    let mut request = alert_ack_request(&mut agent)?;
    request.signature.clear();
    agent.store.writer_offline.store(true, Ordering::Relaxed);
    for denied in [false, true] {
        agent.store.deny_publication = denied;
        agent
            .deliver(json!([&request]))
            .await
            .map_err(|e| format!("{e:?}"))?;
        let posts = agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?;
        if denied {
            assert!(posts.is_empty(), "an explicit publication denial must win");
        } else {
            let [body] = posts.as_slice() else {
                return Err("writer outage suppressed the bad-signature refusal".into());
            };
            assert_eq!(body["request_id"], request.request_id);
            assert_eq!(body["admin_operation_id"], request.admin_operation_id);
            assert_eq!(body["error"]["code"], "ADM_BAD_SIGNATURE");
            assert!(body["game_ledger_id"].is_null());
            verify_signature(
                body,
                body["signature"].as_str().ok_or("missing signature")?,
                &agent.signing_key.verifying_key(),
            )?;
        }
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn writer_outage_posts_an_expired_signer_refusal_without_a_ledger() -> Result<(), WireError> {
    let mut agent = agent()?;
    enable_environment_trust(
        &mut agent,
        "staging",
        &ed25519_dalek::SigningKey::from_bytes(&[17; 32]),
        NOW - 1,
        NOW + 60,
    )?;
    let mut request = alert_ack_request(&mut agent)?;
    agent.policy.signers[0]
        .not_after
        .clone_from(&request.issued_at);
    request.issued_at = "2026-11-05T11:59:59Z".into();
    resign(&mut request)?;
    agent.store.writer_offline.store(true, Ordering::Relaxed);
    agent
        .deliver(json!([&request]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );
    agent
        .transport
        .batches
        .lock()
        .map_err(|_| "poisoned batches")?
        .push_back(json!([&request]));
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(6), agent.run())
            .await
            .is_err()
    );
    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    let [body] = posts.as_slice() else {
        return Err("writer outage suppressed the expired-signer refusal".into());
    };
    assert_eq!(body["request_id"], request.request_id);
    assert_eq!(body["admin_operation_id"], request.admin_operation_id);
    assert_eq!(body["error"]["code"], "ADM_SIGNER_UNTRUSTED");
    assert!(body["game_ledger_id"].is_null());
    verify_signature(
        body,
        body["signature"].as_str().ok_or("missing signature")?,
        &agent.signing_key.verifying_key(),
    )?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn writer_outage_retries_rollback_only_sanction_previews_without_redelivery()
-> Result<(), WireError> {
    let world = uuid::Uuid::now_v7().to_string();
    for (op, profile, prior) in [
        (Operation::SanctionBanAccount, "ban_account", None),
        (Operation::SanctionBanCharacter, "ban_character", None),
        (Operation::SanctionRevoke, "ban_account", Some(1)),
        (Operation::SanctionRevoke, "ban_character", Some(1)),
    ] {
        let mut agent = agent()?;
        agent.config.worlds = vec![world.clone()];
        agent.policy.operations.insert(
            op.name().into(),
            crate::policy::OperationPolicy {
                min_risk_class: op.minimum(),
                allowed_permissions: [op.permission().into()].into(),
                worlds: [world.clone()].into(),
            },
        );
        let mut r = request()?;
        r.operation = op.name().into();
        r.kind = Kind::Command;
        r.dry_run = true;
        r.risk_class = op.minimum();
        r.actor.permission = op.permission().into();
        r.actor.step_up_at = Some(r.issued_at.clone());
        r.reason = Some(Reason {
            code: "TEST".into(),
            text: "sanction preview".into(),
            ticket_ref: None,
        });
        r.target = if profile == "ban_account" {
            serde_json::from_value(json!({"account_ref": uuid::Uuid::now_v7().to_string()}))?
        } else {
            serde_json::from_value(
                json!({"world_id": world, "character_id": uuid::Uuid::now_v7().to_string()}),
            )?
        };
        let stream = uuid::Uuid::now_v7().to_string();
        r.params = json!({
            "operation_id": uuid::Uuid::now_v7().to_string(),
            "sanction_stream_id": stream, "decision_revision": prior.unwrap_or(0) + 1,
        });
        if let Some(prior) = prior {
            r.params["prior_decision_revision"] = json!(prior);
            r.params["profile"] = json!(profile);
        } else {
            r.params["effective_at_ms"] = json!(NOW * 1000);
        }
        resign(&mut r)?;
        let effects = vec![Effect {
            aggregate: "sanction_stream".into(),
            id: stream,
            before_revision: prior.map(|revision| revision.to_string()),
            after_revision: Some((prior.unwrap_or(0) + 1).to_string()),
        }];
        let preview = Preview {
            digest: digest(&effects)?,
            effects,
        };
        agent.store.sanction_preview = Some(preview.clone());
        agent.transport.reject_first_result = true;
        agent
            .transport
            .batches
            .lock()
            .map_err(|_| "poisoned batches")?
            .push_back(json!([&r]));
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(18), agent.run())
                .await
                .is_err()
        );
        assert!(
            agent.store.sanction_preview.is_none(),
            "{} {profile} never reached execution",
            r.operation
        );
        let posts = agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?;
        let [body, retry] = posts.as_slice() else {
            return Err(format!(
                "writer outage lost the {} {profile} preview retry",
                r.operation
            )
            .into());
        };
        assert_eq!(body, retry);
        assert_eq!(body["request_id"], r.request_id);
        assert_eq!(body["admin_operation_id"], r.admin_operation_id);
        assert_eq!(body["dry_run_preview"], serde_json::to_value(preview)?);
        assert!(body["game_ledger_id"].is_null());
        super::assert_platform_preview(body, &prior.unwrap_or(0).to_string());
        verify_signature(
            body,
            body["signature"].as_str().ok_or("missing signature")?,
            &key().verifying_key(),
        )?;
    }
    Ok(())
}

#[tokio::test]
async fn malformed_delivery_id_posts_a_signed_refusal_without_a_ledger() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut request = alert_ack_request(&mut agent)?;
    request.request_id = "invalid-delivery-id".into();
    resign(&mut request)?;

    agent
        .deliver(json!([&request]))
        .await
        .map_err(|e| format!("{e:?}"))?;

    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["request_id"], request.request_id);
    assert_eq!(posts[0]["error"]["code"], "ADM_INVALID_PARAMS");
    assert!(posts[0]["game_ledger_id"].is_null());
    verify_signature(
        &posts[0],
        posts[0]["signature"]
            .as_str()
            .ok_or("missing refusal signature")?,
        &agent.signing_key.verifying_key(),
    )?;
    assert_eq!(agent.store.rejected_audits, 0);
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned journal")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn live_redelivery_recovers_the_bodyless_legacy_receipt() -> Result<(), WireError> {
    let mut agent = agent()?;
    let request = alert_ack_request(&mut agent)?;
    agent.store.delay_ack_reply = true;
    let committed = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(committed.status, Status::Succeeded);
    assert!(
        agent.store.pending.lock().map_err(|_| "poisoned journal")?[&request.request_id]
            .row
            .body
            .is_none()
    );

    agent
        .deliver(json!([&request]))
        .await
        .map_err(|e| format!("{e:?}"))?;

    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(posts, [serde_json::to_value(committed)?]);
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned journal")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn channel_claimed_refusals_survive_writer_outage() -> Result<(), WireError> {
    use std::time::Duration;

    for (case, expected) in [
        ("expiry", "ADM_EXPIRED"),
        ("nonce", "ADM_TARGET_UNAVAILABLE"),
        ("operation", "ADM_UNKNOWN_OPERATION"),
        ("version", "ADM_UNKNOWN_OPERATION"),
        ("validation", "ADM_INVALID_PARAMS"),
        ("controls", "ADM_CONTROL_MISSING"),
        ("scope", "ADM_FORBIDDEN"),
        ("query", "ADM_INVALID_PARAMS"),
        ("incident", "ADM_INVALID_PARAMS"),
    ] {
        let mut a = agent()?;
        let mut r = match case {
            "incident" => {
                let r = gpo10_request()?;
                gpo10_enable(&mut a, &r)?;
                r
            }
            "query" => request()?,
            _ => alert_ack_request(&mut a)?,
        };
        match case {
            "expiry" => {}
            "nonce" => a.store.stall_nonce = true,
            "operation" => r.operation = "world.broadcast".into(),
            "version" => r.operation_version = 42,
            "controls" => r.reason = None,
            "scope" => r.target.world_id = Some(uuid::Uuid::now_v7().to_string()),
            _ => r.params["unknown"] = json!(true),
        }
        resign(&mut r)?;
        let clock = Arc::new(AtomicI64::new(NOW));
        let batch = if case == "expiry" {
            let mut first = request()?;
            first.request_id = uuid::Uuid::now_v7().to_string();
            first.admin_operation_id.clone_from(&first.request_id);
            first.nonce = URL_SAFE_NO_PAD.encode([42; 16]);
            resign(&mut first)?;
            a.transport.expire_after_result = Some((clock.clone(), a.store.writer_offline.clone()));
            json!([&first, &r])
        } else {
            a.store.writer_offline.store(true, Ordering::Relaxed);
            json!([&r])
        };
        a.transport
            .batches
            .lock()
            .map_err(|_| "poisoned")?
            .extend([batch, serde_json::Value::Null]);
        let mut a = Agent::new(
            a.config,
            a.policy,
            a.transport,
            a.read_pool,
            a.store,
            SharedClock(clock),
            a.signing_key,
        );
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(16), a.run()).await?,
            Err(E::AdmInvalidParams)
        );
        let mut posts = a.transport.take_results().map_err(|e| format!("{e:?}"))?;
        if case == "expiry" {
            assert_eq!(
                posts.first().ok_or("serial predecessor was never posted")?["status"],
                "succeeded"
            );
            posts.remove(0);
        }
        let [body] = posts.as_slice() else {
            return Err(format!("{case} posted {} refusals", posts.len()).into());
        };
        assert_eq!(body["request_id"], r.request_id);
        assert_eq!(body["error"]["code"], expected, "{case}");
        assert!(body["game_ledger_id"].is_null());
        verify_signature(
            body,
            body["signature"].as_str().ok_or("missing signature")?,
            &a.signing_key.verifying_key(),
        )?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn channel_transient_runner_failures_preserve_retry_and_claimed_tail() -> Result<(), WireError>
{
    use std::time::Duration;

    for heartbeat in [true, false] {
        let mut a = agent()?;
        let mut refusal = alert_ack_request(&mut a)?;
        refusal.signature.clear();
        let mut tail = request()?;
        tail.request_id = uuid::Uuid::now_v7().to_string();
        tail.admin_operation_id.clone_from(&tail.request_id);
        resign(&mut tail)?;
        a.transport.reject_first_result = true;
        a.transport
            .fail_heartbeat
            .store(heartbeat, Ordering::Relaxed);
        if heartbeat {
            let mut stalled = tail.clone();
            stalled.request_id = uuid::Uuid::now_v7().to_string();
            stalled.admin_operation_id.clone_from(&stalled.request_id);
            stalled.signature.clear();
            a.transport.stalled_result = Some(stalled.request_id.clone());
            // Keep the worker in the middle of the claimed batch at the failed heartbeat.
            a.transport
                .batches
                .lock()
                .map_err(|_| "poisoned")?
                .push_back(json!([&refusal, &stalled, &tail]));
        } else {
            a.transport.fail_poll_at = Some(2);
            a.transport
                .batches
                .lock()
                .map_err(|_| "poisoned")?
                .extend([json!([&refusal]), json!([&tail])]);
        }
        assert!(
            tokio::time::timeout(Duration::from_secs(38), a.run())
                .await
                .is_err(),
            "a transient failure stopped the runner"
        );
        let posts = a.transport.take_results().map_err(|e| format!("{e:?}"))?;
        let attempts: Vec<_> = posts
            .iter()
            .filter(|p| p["request_id"] == refusal.request_id)
            .collect();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0], attempts[1]);
        assert!(
            posts
                .iter()
                .any(|p| p["request_id"] == tail.request_id && p["status"] == "succeeded")
        );
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn channel_refusal_does_not_replace_occupied_or_replayed_query() -> Result<(), WireError> {
    for replay in [false, true] {
        let mut a = agent()?;
        let original = request()?;
        let retained = a.process(&original).await.map_err(|e| format!("{e:?}"))?;
        let retry_at = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        a.store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .get_mut(&original.request_id)
            .ok_or("missing original delivery")?
            .retry_at = retry_at;
        let mut delivery = original.clone();
        if !replay {
            delivery.nonce = URL_SAFE_NO_PAD.encode([42; 16]);
            delivery.params["extra"] = json!(true);
            resign(&mut delivery)?;
        }

        a.transport
            .batches
            .lock()
            .map_err(|_| "poisoned")?
            .extend([json!([delivery]), serde_json::Value::Null]);
        assert_eq!(a.run().await, Err(E::AdmInvalidParams));
        assert!(
            a.transport
                .take_results()
                .map_err(|e| format!("{e:?}"))?
                .is_empty()
        );

        a.store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .get_mut(&original.request_id)
            .ok_or("missing original delivery")?
            .retry_at = tokio::time::Instant::now();
        a.reconcile().await.map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            a.transport.take_results().map_err(|e| format!("{e:?}"))?,
            vec![serde_json::to_value(retained)?]
        );
    }
    Ok(())
}

#[test]
fn r4_dispatch_requires_a_trusted_preview_for_the_exact_effect_intent() -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(check_r4_preview_dispatch())
        })?
        .join()
        .map_err(|_| "R4 agent channel worker failed")?
}

async fn check_r4_preview_dispatch() -> Result<(), WireError> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{UnixListener, UnixStream},
    };
    struct SocketPath(std::path::PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let path =
        SocketPath(std::env::temp_dir().join(format!("adm-r4-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let node = "019a5620-0000-7000-8000-000000000012".to_owned();
    let world = "019a5620-0000-7000-8000-000000000011".to_owned();
    let op = Operation::WorldStateSet;
    let mut a = agent()?;
    a.config.worlds = vec![world.clone()];
    a.config.nodes = vec![node.clone()];
    a.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: world.clone(),
        node_id: node.clone(),
        node_uid: peer.peer_cred()?.uid(),
    });
    a.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R4,
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world.clone()].into(),
        },
    );
    let mut r = request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R4;
    r.actor.permission = op.permission().into();
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.reason = Some(Reason {
        code: "TEST".into(),
        text: "world maintenance".into(),
        ticket_ref: Some("case-1".into()),
    });
    r.approvals = vec![Approval {
        admin_id: "second-admin".into(),
        approval_id: "approval-1".into(),
        approved_at: r.issued_at.clone(),
    }];
    r.target.world_id = Some(world.clone());
    r.target.node_id = Some(node);
    r.params = json!({"state":"maintenance"});
    let preview = EffectPreview::new(
        &r,
        PreviewImpact::WorldState {
            world_id: world,
            previous_revision: None,
            previous_state: WorldState::Open,
            state: WorldState::Maintenance,
            sessions: Vec::new(),
        },
    )?;
    let signed = SignedEffectPreview::issue(preview.clone(), &key())?;
    signed.verify(&key().verifying_key())?;
    let pinned = parse_json(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/contracts/fixtures/adm-gpo-0-mutations/world-state-r4-preview.json"
    )))?;
    assert_eq!(serde_json::to_value(&signed)?, pinned);
    r.params["preview_digest"] = json!(signed.preview_digest);
    resign(&mut r)?;
    let absent = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        absent.error.map(|error| error.code),
        Some(E::AdmPreviewStale)
    );

    a.store.trusted_preview = Some(preview);
    r.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    r.params["state"] = json!("closed");
    resign(&mut r)?;
    let stale = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        stale.error.map(|error| error.code),
        Some(E::AdmPreviewStale)
    );

    r.nonce = URL_SAFE_NO_PAD.encode([4; 16]);
    r.params["state"] = json!("maintenance");
    resign(&mut r)?;
    let deliver = async {
        let result = a.process(&r).await.map_err(|e| format!("{e:?}"))?;
        assert_eq!(result.status, Status::Succeeded);
        Ok::<_, WireError>(())
    };
    let owner = async {
        let (mut stream, _) = listener.accept().await?;
        let size = stream.read_u32().await? as usize;
        assert!(size <= NODE_ADMIN_MAX_FRAME);
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes).await?;
        let sent: NodeAdminRequest = serde_json::from_slice(&bytes)?;
        assert_eq!(sent.request.signature, r.signature);
        let response = NodeAdminReply::Completed {
            receipt: Box::new(NodeReceipt {
                ledger_id: "019a5620-0000-7000-8000-000000000005".into(),
                request_id: sent.request.request_id,
                operation_id: sent.request.admin_operation_id,
                completed_at: r.issued_at.clone(),
                preview: None,
                preview_revision: None,
                result: NodeResult::WorldStateSet(WorldStateResult {
                    previous_state: WorldState::Open,
                    state: WorldState::Maintenance,
                    sessions_kicked: 0,
                }),
            }),
        };
        let bytes = serde_json::to_vec(&response)?;
        stream.write_u32(u32::try_from(bytes.len())?).await?;
        stream.write_all(&bytes).await?;
        Ok::<_, WireError>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::try_join!(deliver, owner)
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn item_correction_channel_advertises_the_lookup_only_in_a_configured_environment()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let op = Operation::CharacterItemConfiscate;
    let lookup = json!({"operation": Operation::PlayerInventoryGet.name(), "version": 2});
    agent.hello().await.map_err(|error| format!("{error:?}"))?;
    {
        let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        let baseline = calls.last().ok_or("missing hello")?.1["operations"]
            .as_array()
            .ok_or("missing operation list")?;
        assert!(!baseline.contains(&lookup));
        assert!(!baseline.contains(&json!({"operation": op.name(), "version": 1})));
    }
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 1, NOW + 1)?;
    let world_id = agent.config.worlds.first().ok_or("missing world")?.clone();
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: std::env::temp_dir().join(uuid::Uuid::now_v7().to_string()),
        world_id: world_id.clone(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: 0,
    });
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world_id].into(),
        },
    );
    agent.config.adm_g18_migrations = Some(crate::store::MigrationRoute {
        database_id: "game-eu1".into(),
        credential_file: "/unused".into(),
    });
    for operation in [Operation::PlayerGmGrant, Operation::DbMigrationsApply] {
        agent.policy.operations.insert(
            operation.name().into(),
            crate::policy::OperationPolicy {
                min_risk_class: operation.minimum(),
                allowed_permissions: [operation.permission().into()].into(),
                worlds: agent.config.worlds.iter().cloned().collect(),
            },
        );
    }
    for negotiate in [false, true] {
        agent.config.negotiate_wire_versions = negotiate;
        agent.transport.hello_reply = json!({
            "operations": [&lookup],
            "result_schema_revisions": [1, 2],
        });
        agent.hello().await.map_err(|error| format!("{error:?}"))?;
        let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        let active = calls.last().ok_or("missing hello")?.1["operations"]
            .as_array()
            .ok_or("missing operation list")?;
        assert_eq!(active.contains(&lookup), negotiate);
        for operation in [Operation::PlayerGmGrant, Operation::DbMigrationsApply] {
            assert_eq!(
                active.contains(&json!({"operation":operation.name(),"version":1})),
                negotiate
            );
        }
        if !negotiate {
            // The pinned Platform rejects any non-phase-2 pair absent from its
            // registered read and staff operation catalogs.
            for pair in active {
                let name = pair["operation"].as_str().ok_or("operation")?;
                let operation = Operation::parse(name).ok_or("catalog entry")?;
                assert!(
                    operation.phase() == 2
                        || operation.is_sanction_write()
                        || matches!(
                            name,
                            "admin.ledger.query"
                                | "admin.policy.get"
                                | "db.migrations.list"
                                | "db.status"
                                | "node.get"
                                | "node.list"
                                | "ops.overview.get"
                                | "player.character.get"
                                | "player.inventory.get"
                                | "player.search"
                                | "sanction.list"
                                | "world.get"
                                | "world.list"
                        ),
                    "unsupported legacy operation {name}"
                );
            }
        }
        assert!(!active.contains(&json!({"operation": op.name(), "version": 1})));
    }
    Ok(())
}

#[tokio::test]
async fn item_correction_channel_refuses_approval_on_confiscation_dry_run() -> Result<(), WireError>
{
    let mut agent = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 1, NOW + 1)?;
    let mut command: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json"
    ))?;
    let baseline = request()?;
    command.issued_at = baseline.issued_at.clone();
    command.expires_at = baseline.expires_at;
    command.actor.step_up_at = Some(baseline.issued_at.clone());
    command.signer_key_id = baseline.signer_key_id;
    command.approvals.push(Approval {
        admin_id: "other-admin".into(),
        approval_id: uuid::Uuid::now_v7().to_string(),
        approved_at: baseline.issued_at,
    });
    let world_id = command.target.world_id.clone().ok_or("missing World")?;
    agent.config.worlds = vec![world_id.clone()];
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: std::env::temp_dir().join(uuid::Uuid::now_v7().to_string()),
        world_id: world_id.clone(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: 0,
    });
    let op = Operation::CharacterItemConfiscate;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world_id].into(),
        },
    );
    resign(&mut command)?;
    assert!(matches!(
        agent.register_offline_character(command.clone()).await,
        Err(E::AdmControlMissing)
    ));
    assert!(
        !agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .contains_key(&command.request_id)
    );
    Ok(())
}

#[tokio::test]
async fn item_correction_channel_checks_current_lookup_scope_before_reading()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 1, NOW + 1)?;
    let correction: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json"
    ))?;
    let mut lookup = request()?;
    let op = Operation::PlayerInventoryGet;
    lookup.operation = op.name().into();
    lookup.operation_version = 2;
    lookup.risk_class = RiskClass::R1;
    lookup.actor.permission = op.permission().into();
    lookup.target = correction.target;
    lookup.params = json!({"kind": "compensation", "loss_id": correction.params["loss_id"]});
    let world_id = lookup.target.world_id.clone().ok_or("missing World")?;
    agent.config.worlds = vec![world_id.clone()];
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world_id.clone()].into(),
        },
    );
    for correction in [
        Operation::CharacterItemCompensate,
        Operation::CharacterItemConfiscate,
    ] {
        agent.policy.operations.insert(
            correction.name().into(),
            crate::policy::OperationPolicy {
                min_risk_class: correction.minimum(),
                allowed_permissions: [correction.permission().into()].into(),
                worlds: [world_id.clone()].into(),
            },
        );
    }
    resign(&mut lookup)?;
    for params in [
        lookup.params.clone(),
        json!({"kind": "confiscation", "item_instance_id": uuid::Uuid::now_v7().to_string()}),
    ] {
        let mut unsupported = lookup.clone();
        unsupported.params = params;
        resign(&mut unsupported)?;
        let response = agent
            .process(&unsupported)
            .await
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            response.error.map(|error| error.code),
            Some(E::AdmUnknownOperation)
        );
    }

    agent.config.negotiate_wire_versions = true;
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: std::env::temp_dir().join(uuid::Uuid::now_v7().to_string()),
        world_id: lookup.target.world_id.clone().ok_or("missing World")?,
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: 0,
    });
    agent.transport.hello_reply = json!({
        "operations": [{"operation": Operation::PlayerInventoryGet.name(), "version": 2}],
        "result_schema_revisions": [1, 2],
    });
    agent.hello().await.map_err(|error| format!("{error:?}"))?;
    let enabled = agent
        .process(&lookup)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        enabled.error.map(|error| error.code),
        Some(E::AdmTargetUnavailable)
    );

    let mut confiscation = lookup.clone();
    confiscation.params =
        json!({"kind":"confiscation", "item_instance_id":uuid::Uuid::now_v7().to_string()});
    confiscation.nonce = URL_SAFE_NO_PAD.encode([18; 16]);
    resign(&mut confiscation)?;
    let enabled = agent
        .process(&confiscation)
        .await
        .map_err(|code| format!("{code:?}"))?;
    assert_eq!(
        enabled.error.map(|error| error.code),
        Some(E::AdmTargetUnavailable)
    );

    agent
        .policy
        .operations
        .remove(Operation::CharacterItemCompensate.name());
    lookup.nonce = URL_SAFE_NO_PAD.encode([17; 16]);
    resign(&mut lookup)?;
    let disabled = agent
        .process(&lookup)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        disabled.error.map(|error| error.code),
        Some(E::AdmForbidden)
    );
    Ok(())
}

#[tokio::test]
async fn item_correction_channel_registers_only_through_the_offline_entry() -> Result<(), WireError>
{
    let mut agent = agent()?;
    let mut command: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json"
    ))?;
    let baseline = request()?;
    command.issued_at = baseline.issued_at.clone();
    command.expires_at = baseline.expires_at;
    command.actor.step_up_at = Some(baseline.issued_at);
    command.signer_key_id = baseline.signer_key_id;
    let world = command
        .target
        .world_id
        .clone()
        .ok_or("missing item World")?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 1, NOW + 1)?;
    agent.config.worlds = vec![world.clone()];
    let op = Operation::CharacterItemCompensate;
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world].into(),
        },
    );
    resign(&mut command)?;
    let normal = agent
        .process(&command)
        .await
        .map_err(|code| format!("{code:?}"))?;
    assert_eq!(
        normal.error.map(|error| error.code),
        Some(E::AdmUnknownOperation)
    );
    let registered = agent
        .register_offline_character(command.clone())
        .await
        .map_err(|code| format!("{code:?}"))?;
    assert_eq!(registered.request.signature, command.signature);
    let journal = agent.store.pending.lock().map_err(|_| "poisoned journal")?;
    let pending = journal.get(&command.request_id).ok_or("missing attempt")?;
    assert_eq!(pending.row.binding, node_command_binding(&command)?);
    Ok(())
}

#[tokio::test]
async fn review_delivery_prejournal_command_refusals_are_published() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut request = alert_ack_request(&mut agent)?;
    agent.store.effect_reconciliation = true;
    agent.config.negotiate_wire_versions = true;
    agent.transport.hello_reply = json!({
        "operations": [{"operation":"admin.policy.get", "version":1}],
        "result_schema_revisions": [1, 2]
    });
    agent.hello().await.map_err(|error| format!("{error:?}"))?;
    resign(&mut request)?;
    agent
        .deliver(json!([&request]))
        .await
        .map_err(|error| format!("{error:?}"))?;
    request.signature.clear();
    agent
        .deliver(json!([&request]))
        .await
        .map_err(|error| format!("{error:?}"))?;

    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let results: Vec<_> = calls
        .iter()
        .filter(|(endpoint, _)| endpoint == "results")
        .collect();
    assert_eq!(results.len(), 2);
    for ((_, body), error) in results
        .into_iter()
        .zip(["ADM_UNKNOWN_OPERATION", "ADM_BAD_SIGNATURE"])
    {
        assert_eq!(body["error"]["code"], error);
        assert_eq!(body["result_schema_revision"], 2);
        assert_eq!(body["request_id"], request.request_id);
        ResultSchemaRevision::V2.decode(body.clone(), &agent.signing_key.verifying_key())?;
    }
    assert!(agent.store.nonces.is_empty());
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn review_delivery_replay_does_not_close_a_pending_attempt() -> Result<(), WireError> {
    let mut agent = agent()?;
    let request = alert_ack_request(&mut agent)?;
    agent.store.effect_reconciliation = true;
    agent.store.nonces.insert(request.nonce.clone(), NOW + 60);
    agent
        .store
        .journal("agent", 1, &request, "pending")
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        agent.process(&request).await.err(),
        Some(E::AdmTargetUnavailable)
    );
    assert_eq!(agent.store.rejected_audits, 0);
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .contains_key(&request.request_id)
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn gpo0_outage_superseded_owner_does_not_post() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.store.effect_reconciliation = true;
    agent.store.delay_ack_reply = true;
    let request = alert_ack_request(&mut agent)?;
    let response = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let body = serde_json::to_value(response)?;
    agent.transport.superseded_result = Some(request.request_id.clone());

    let _ = agent.publish(&request, body.clone(), false).await;
    agent.store.writer_offline.store(true, Ordering::Relaxed);
    let _ = agent.publish(&request, body, false).await;

    assert_eq!(
        agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?
            .len(),
        1
    );
    let pending = agent.store.pending.lock().map_err(|_| "poisoned")?;
    assert!(
        pending.contains_key(&request.request_id),
        "the Platform 409 must leave the command for reconciliation"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn gpo0_outage_bound_current_owner_posts_once() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.store.effect_reconciliation = true;
    agent.store.delay_ack_reply = true;
    agent.transport.reject_first_result = true;
    let request = alert_ack_request(&mut agent)?;
    let response = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let body = serde_json::to_value(response)?;

    let _ = agent.publish(&request, body.clone(), false).await;
    agent.store.writer_offline.store(true, Ordering::Relaxed);
    let _ = agent.publish(&request, body.clone(), false).await;
    let _ = agent.publish(&request, body, false).await;

    let posts = agent
        .transport
        .take_results()
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        posts.len(),
        2,
        "one initial POST and one POST during the outage"
    );
    assert_eq!(posts[0], posts[1]);
    Ok(())
}

#[tokio::test]
async fn hello_qualifies_sanctions_against_the_pinned_world_policy() -> Result<(), WireError> {
    let mut agent = agent()?;
    let sanctions = Operation::ALL.into_iter().filter(|op| {
        op.is_sanction_write() && !op.is_staff_write() && *op != Operation::SanctionBanAccount
    });
    for operation in sanctions.clone() {
        agent.policy.operations.insert(
            operation.name().into(),
            crate::policy::OperationPolicy {
                min_risk_class: operation.minimum(),
                allowed_permissions: [operation.permission().into()].into(),
                worlds: ["unassigned-world".into()].into(),
            },
        );
    }
    agent.hello().await.map_err(|e| format!("{e:?}"))?;
    for operation in sanctions.clone() {
        agent
            .policy
            .operations
            .get_mut(operation.name())
            .ok_or("missing sanction policy")?
            .worlds
            .insert(agent.config.worlds[0].clone());
    }
    agent.hello().await.map_err(|e| format!("{e:?}"))?;

    let calls = agent.transport.calls.lock().map_err(|_| "poisoned calls")?;
    let [(_, unavailable), (_, qualified)] = calls.as_slice() else {
        return Err("missing hello requests".into());
    };
    for operation in sanctions {
        let pair = json!({"operation": operation.name(), "version": 1});
        assert!(
            !unavailable["operations"]
                .as_array()
                .ok_or("operations")?
                .contains(&pair)
        );
        assert!(
            qualified["operations"]
                .as_array()
                .ok_or("operations")?
                .contains(&pair)
        );
    }
    // The pinned Platform hello catalogue retains the legacy account-ban profile.
    let account = json!({"operation": Operation::SanctionBanAccount.name(), "version": 1});
    assert!(
        unavailable["operations"]
            .as_array()
            .ok_or("operations")?
            .contains(&account)
    );
    Ok(())
}

#[tokio::test]
async fn sanction_qualification_refusals_are_signed_and_bound_to_each_delivery()
-> Result<(), WireError> {
    let mut agent = agent()?;
    let fixtures = [
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.ban.account-valid.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.ban.character-valid.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.mute-valid.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.notation.add-valid.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.revoke-valid.json").as_slice(),
        include_bytes!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/sanction.unmute-valid.json").as_slice(),
    ];
    let mut requests = Vec::new();
    for fixture in fixtures {
        let vector = parse_json(fixture)?;
        requests.push(serde_json::from_value::<Request>(
            vector["request"].clone(),
        )?);
    }
    let mut namelock = requests[1].clone();
    namelock.operation = Operation::SanctionNamelock.name().into();
    namelock
        .params
        .as_object_mut()
        .ok_or("missing ban params")?
        .remove("expires_at_ms");
    requests.push(namelock);

    for request in &mut requests {
        let operation = Operation::parse(&request.operation).ok_or("unknown sanction fixture")?;
        agent.policy.operations.insert(
            request.operation.clone(),
            crate::policy::OperationPolicy {
                min_risk_class: operation.minimum(),
                allowed_permissions: [operation.permission().into()].into(),
                worlds: Default::default(),
            },
        );
        let delivery = uuid::Uuid::now_v7();
        request.request_id = delivery.to_string();
        request.nonce = URL_SAFE_NO_PAD.encode(delivery.as_bytes());
        request.actor.permission = operation.permission().into();
        resign(request)?;
        agent
            .deliver(json!([&*request]))
            .await
            .map_err(|e| format!("{e:?}"))?;
        let results = agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?;
        let [result] = results.as_slice() else {
            return Err(format!("missing result for {}", request.operation).into());
        };
        assert_eq!(result["request_id"], request.request_id);
        assert_eq!(result["admin_operation_id"], request.admin_operation_id);
        assert_eq!(result["status"], "rejected", "{}", request.operation);
        assert_eq!(
            result["error"]["code"], "ADM_FORBIDDEN",
            "{}",
            request.operation
        );
        assert!(result["result"].is_null());
        verify_signature(
            result,
            result["signature"]
                .as_str()
                .ok_or("missing result signature")?,
            &agent.signing_key.verifying_key(),
        )?;
    }
    assert!(!agent.store.commit_attempted.load(Ordering::Relaxed));
    Ok(())
}

#[tokio::test]
async fn adm01_reports_host_verbs_as_unknown_operations() -> Result<(), WireError> {
    let mut agent = agent()?;
    for verb in [
        "host.apply-nodespec",
        "host.clear-reconciliation",
        "host.deploy",
        "host.install-cert",
        "host.provision-node",
        "host.restart",
        "host.start",
        "host.status",
        "host.stop",
    ] {
        let mut request = request()?;
        request.operation = verb.into();
        request.kind = Kind::Command;
        resign(&mut request)?;
        agent
            .deliver(json!([&request]))
            .await
            .map_err(|e| format!("{e:?}"))?;
        let results = agent
            .transport
            .take_results()
            .map_err(|e| format!("{e:?}"))?;
        let [result] = results.as_slice() else {
            return Err(format!("missing refusal for {verb}").into());
        };
        assert_eq!(result["request_id"], request.request_id);
        assert_eq!(result["admin_operation_id"], request.admin_operation_id);
        assert_eq!(result["status"], "rejected", "{verb}");
        assert_eq!(result["error"]["code"], "ADM_UNKNOWN_OPERATION", "{verb}");
        verify_signature(
            result,
            result["signature"]
                .as_str()
                .ok_or("missing result signature")?,
            &agent.signing_key.verifying_key(),
        )?;
    }
    assert!(agent.store.nonces.is_empty());
    assert!(!agent.store.commit_attempted.load(Ordering::Relaxed));
    Ok(())
}
