use crate::{
    config::Config,
    policy::Policy,
    store::{DATABASE_REPLY_BUDGET, FinishError, IdempotencyStore, NonceStore},
    verifier::{self, Evidence},
};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{ErrorCode as E, *};
use serde_json::{Value, json};
use std::{collections::BTreeSet, future::Future, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[cfg(test)]
#[path = "tests/channel/http_fixture.rs"]
pub(crate) mod http_fixture;

mod incident;

pub const PREFIX: &str = "/internal/v1/admin-control";
pub trait Transport {
    fn post(&self, endpoint: &str, body: Value) -> impl Future<Output = Result<Value, E>> + Send;
}
pub trait Clock {
    fn now(&self) -> i64;

    fn until(&self, expires: i64) -> Duration {
        Duration::from_secs(expires.saturating_sub(self.now()).max(0) as u64)
    }
}
#[derive(Clone)]
pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> i64 {
        OffsetDateTime::now_utc().unix_timestamp()
    }

    fn until(&self, expires: i64) -> Duration {
        OffsetDateTime::from_unix_timestamp(expires)
            .ok()
            .and_then(|at| Duration::try_from(at - OffsetDateTime::now_utc()).ok())
            .unwrap_or_default()
    }
}

#[derive(Clone)]
pub struct HttpsTransport {
    client: reqwest::Client,
    origin: String,
}
impl HttpsTransport {
    pub fn new(config: &Config) -> Result<Self, WireError> {
        let mut pem = std::fs::read(&config.mtls_certificate_path)?;
        pem.push(b'\n');
        pem.extend(std::fs::read(&config.mtls_private_key_path)?);
        let identity = reqwest::Identity::from_pem(&pem)?;
        let ca = reqwest::Certificate::from_pem(&std::fs::read(&config.mtls_ca_path)?)?;
        let client = reqwest::Client::builder()
            .identity(identity)
            .add_root_certificate(ca)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            client,
            origin: config.platform_endpoint.trim_end_matches('/').into(),
        })
    }
}
impl Transport for HttpsTransport {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, E> {
        let mut response = self
            .client
            .post(format!("{}{PREFIX}/{endpoint}", self.origin))
            .json(&body)
            .send()
            .await
            .map_err(|_| E::AdmTargetUnavailable)?;
        let conflict = response.status() == reqwest::StatusCode::CONFLICT;
        if conflict && endpoint != "results" {
            return Err(E::AdmAgentSuperseded);
        }
        if !conflict && !response.status().is_success() {
            return Err(E::AdmTargetUnavailable);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| E::AdmTargetUnavailable)?
        {
            if bytes.len() + chunk.len() > 1_048_576 {
                return Err(E::AdmLimitExceeded);
            }
            bytes.extend_from_slice(&chunk);
        }
        if conflict {
            return Err(
                if parse_json(&bytes)
                    .is_ok_and(|body| body["error"]["code"] == "ADM_AGENT_SUPERSEDED")
                {
                    E::AdmAgentSuperseded
                } else {
                    E::AdmTargetUnavailable
                },
            );
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        parse_json(&bytes).map_err(|_| E::AdmInvalidParams)
    }
}
/// Only implemented executors are advertised.
pub fn advertised() -> BTreeSet<String> {
    crate::read::IMPLEMENTED
        .iter()
        .copied()
        .chain(
            Operation::ALL
                .iter()
                .copied()
                .filter(|op| op.is_sanction_write()),
        )
        .map(|op| op.name().into())
        .collect()
}

#[derive(Clone)]
pub struct Agent<T, S, C> {
    pub config: Config,
    pub policy: Policy,
    pub transport: T,
    pub read_pool: Option<sqlx::PgPool>,
    pub store: S,
    pub clock: C,
    pub signing_key: SigningKey,
}
impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    fn clock_text(&self) -> Result<String, E> {
        OffsetDateTime::from_unix_timestamp(self.clock.now())
            .map_err(|_| E::AdmInternal)?
            .format(&Rfc3339)
            .map_err(|_| E::AdmInternal)
    }
    fn operations(&self) -> BTreeSet<String> {
        let mut operations = advertised();
        let deletion_status = Operation::CharacterDeletionStatusGet.name();
        if self
            .policy
            .operations
            .get(deletion_status)
            .is_some_and(|rule| {
                self.config
                    .worlds
                    .iter()
                    .any(|world| rule.worlds.contains(world))
            })
        {
            operations.insert(deletion_status.into());
        }
        operations.extend(crate::read::bazaar_custody::configured_operation(
            &self.config,
            &self.policy,
        ));
        if self
            .policy
            .operations
            .contains_key(Operation::DbQueryRead.name())
        {
            operations.insert(Operation::DbQueryRead.name().into());
        }
        operations
            .extend(crate::read::backup::advertised(&self.config, &self.policy).map(String::from));
        if self
            .policy
            .operations
            .get(incident::OP.name())
            .is_some_and(|rule| {
                rule.min_risk_class == RiskClass::R1
                    && self
                        .config
                        .worlds
                        .iter()
                        .any(|world| rule.worlds.contains(world))
            })
        {
            operations.insert(incident::OP.name().into());
        }
        if let Some(route) = &self.config.node_admin {
            operations.extend(
                ACTIVE_NODE_OPERATIONS
                    .iter()
                    .filter(|op| {
                        self.policy
                            .operations
                            .get(op.name())
                            .is_some_and(|rule| rule.worlds.contains(&route.world_id))
                    })
                    .map(|op| op.name().into()),
            );
        }
        operations
    }

    pub async fn hello(&self) -> Result<(), E> {
        let mut operations = self.operations();
        // Remove this gate when the Game ships its rescue authorization adapter.
        operations.remove(Operation::CharacterRescueTeleport.name());
        self.transport.post("hello", json!({
            "agent_id":self.config.agent_id, "build_revision":self.config.build_revision,
            "catalog_digest":digest(&schemas().map_err(|_| E::AdmInternal)?).map_err(|_| E::AdmInternal)?,
            "operations":operations.iter().map(|op| {
                json!({"operation":op,"version":if op == Operation::PlayerKick.name() { 2 } else { 1 }})
            }).collect::<Vec<_>>(),
            "worlds":self.config.worlds,"nodes":self.config.nodes,"owner_epoch":self.config.owner_epoch,"clock":self.clock_text()?
        })).await?;
        Ok(())
    }
    pub async fn heartbeat(&self) -> Result<(), E> {
        self.transport.post("heartbeat", json!({"agent_id":self.config.agent_id,"owner_epoch":self.config.owner_epoch,"clock":self.clock_text()?})).await?;
        Ok(())
    }
    fn response(
        &self,
        request: &Request,
        result: Result<Option<OperationResult>, E>,
    ) -> Result<Response, E> {
        let (status, error, result) = match result {
            Ok(value) => (Status::Succeeded, None, value),
            Err(code) => (
                if code == E::AdmExpired {
                    Status::Expired
                } else {
                    Status::Rejected
                },
                Some(ErrorDetail {
                    code,
                    message: format!("{code:?}"),
                    retryable: code.retryable(),
                }),
                None,
            ),
        };
        let effective_revision = match &result {
            Some(OperationResult::CharacterRenameStaff(rename)) => {
                Some(rename.character_revision.clone())
            }
            Some(OperationResult::WorldGet(world)) => world.admission_revision.clone(),
            _ => None,
        };
        let mut response = Response {
            request_id: request.request_id.clone(),
            admin_operation_id: request.admin_operation_id.clone(),
            status,
            error,
            result,
            dry_run_preview: None,
            game_ledger_id: Some(uuid::Uuid::now_v7().to_string()),
            audit_event_ids: Vec::new(),
            effective_revision,
            progress: None,
            completed_at: Some(self.clock_text()?),
            agent_id: self.config.agent_id.clone(),
            agent_build: self.config.build_revision.clone(),
            signature: String::new(),
        };
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }
    async fn process_inner(&mut self, r: &Request) -> Result<Response, FinishError> {
        let now = self.clock.now();
        let op = verifier::authenticate(r, &self.policy, &self.operations(), now)?;
        // Step 4 is atomic across agents/restarts; a failed later check still burns the nonce.
        let nonce_seen =
            !tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.claim_nonce(&r.nonce, now))
                .await
                .map_err(|_| E::AdmTargetUnavailable)??;
        let evidence = Evidence {
            nonce_seen,
            ..Evidence::default()
        };
        let params_digest = verifier::authorize(r, &self.policy, op, &evidence, now)?;
        if op == Operation::CharacterDeletionStatusGet {
            crate::read::character_deletion_status::validate(r)?;
        }
        if op == Operation::DbQueryRead {
            crate::read::sql_read::check_request(r, &self.config, &self.policy)?;
        }
        if op == Operation::AnalyticsQuery {
            crate::read::adm_g14::check_request(r, &self.config)?;
        }
        if op == Operation::PlayerKick && r.operation_version != 2 {
            return Err(E::AdmPreconditionFailed.into());
        }
        if op == incident::OP {
            return self.incident_execute(r).await;
        }
        let node_command = ACTIVE_NODE_OPERATIONS.contains(&op);
        // A targeted read's result belongs to its signed operation and scope.
        // Keep policy-only records from previous agents readable.
        let replay_digest = if node_command {
            node_command_binding(r).map_err(|_| E::AdmInvalidParams)?
        } else if op == Operation::AdminPolicyGet {
            params_digest
        } else {
            let rule = self
                .policy
                .operations
                .get(op.name())
                .ok_or(E::AdmForbidden)?;
            digest(&(
                &r.operation,
                r.operation_version,
                &r.target,
                &r.actor.admin_id,
                &rule.worlds,
                &self.config.worlds,
                &self.config.nodes,
                params_digest,
            ))
            .map_err(|_| E::AdmInternal)?
        };
        let replay_digest = match op {
            op if op == Operation::OpsAlertsAck || op.is_sanction_write() => {
                digest(&(replay_digest, r.dry_run)).map_err(|_| E::AdmInternal)?
            }
            Operation::AnalyticsQuery if r.params["query_id"] == "top_wealth" => {
                // Pre-release retained results used publicly derived identifiers.
                // Bind the privacy scheme before any retained response can be read back.
                digest(&(
                    replay_digest,
                    crate::read::analytics::WEALTH_METRIC_REVISION,
                ))
                .map_err(|_| E::AdmInternal)?
            }
            _ => replay_digest,
        };
        if r.target
            .world_id
            .as_ref()
            .is_some_and(|world| !self.config.worlds.contains(world))
        {
            return Err(E::AdmTargetNotFound.into());
        }

        let expires = crate::policy::timestamp(&r.expires_at).ok_or(E::AdmExpired)?;
        let deadline = tokio::time::Instant::now() + self.clock.until(expires);
        let retained = tokio::time::timeout_at(
            deadline,
            self.store
                .lookup_claim(&r.admin_operation_id, &replay_digest, node_command),
        )
        .await
        .map_err(|_| E::AdmExpired)??;
        crate::read::check_deadline(deadline)?;
        if node_command {
            self.journal(r, &replay_digest, deadline).await?;
            return self.process_node(op, r).await;
        }
        let response = tokio::time::timeout_at(deadline, async {
            // Recheck current visibility and offline state even on an identical replay.
            let snapshot =
                crate::read::preconditions(op, &r.target, self.read_pool.as_ref(), deadline)
                    .await?;
            if let Some(response) = retained {
                if op == Operation::CharacterDeletionStatusGet {
                    crate::read::character_deletion_status::recheck_replay_scope(
                        r,
                        self.read_pool.as_ref(),
                        deadline,
                    )
                    .await?;
                }
                if op == Operation::SanctionList {
                    crate::read::check_retained_sanctions(
                        r,
                        &self.config,
                        &self.policy,
                        self.read_pool.as_ref(),
                        deadline,
                        &response,
                    )
                    .await?;
                }
                return Ok((response, false));
            }
            let result = if op == Operation::OpsAlertsAck || op.is_sanction_write() {
                None
            } else {
                Some(
                    crate::read::execute(
                        op,
                        r,
                        (&self.config, &self.policy, &self.signing_key),
                        self.read_pool.as_ref(),
                        snapshot,
                        deadline,
                    )
                    .await?,
                )
            };
            Ok::<_, E>((self.response(r, Ok(result))?, true))
        })
        .await;
        crate::read::check_deadline(deadline)?;
        let (response, retain) = response.map_err(|_| E::AdmExpired)??;
        if !retain {
            return Ok(response);
        }
        self.journal(r, &replay_digest, deadline).await?;
        if op == Operation::DbQueryRead {
            crate::read::sql_read::authorize_receipt(
                r,
                &self.config,
                &self.policy,
                &self.operations(),
                self.clock.now(),
            )?;
        }
        let params_digest = replay_digest;
        let finished = if op == Operation::OpsAlertsAck || op.is_sanction_write() {
            let worlds = crate::read::scoped_worlds(op, &r.target, &self.config, &self.policy)?;
            let commit = crate::store::CommandCommit {
                request: r,
                replay_digest: &params_digest,
                response: &response,
                worlds: &worlds,
                nodes: &self.config.nodes,
                signing_key: &self.signing_key,
                now,
                deadline,
            };
            if op.is_sanction_write() {
                self.store.finish_sanction(commit).await
            } else {
                self.store.finish_ack(commit).await
            }
        } else {
            self.store
                .finish(r, &params_digest, &response, now, deadline)
                .await
        };
        if matches!(finished, Err(FinishError::CommitUnknown)) {
            // Recovery gets its own budget. The request was valid before COMMIT,
            // and an absent row can still belong to a transaction in flight.
            let retained = tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                self.store.lookup(&r.admin_operation_id),
            )
            .await;
            if let Ok(Ok(Some((binding, retained)))) = retained
                && binding == params_digest
            {
                return Ok(retained);
            }
        }
        finished
    }
    async fn journal(
        &mut self,
        request: &Request,
        binding: &str,
        deadline: tokio::time::Instant,
    ) -> Result<(), E> {
        tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + DATABASE_REPLY_BUDGET),
            self.store.journal(
                &self.config.agent_id,
                self.config.owner_epoch as i64,
                request,
                binding,
            ),
        )
        .await
        .map_err(|_| E::AdmTargetUnavailable)??;
        crate::read::check_deadline(deadline)
    }
    async fn process_node(
        &self,
        op: Operation,
        request: &Request,
    ) -> Result<Response, FinishError> {
        use crate::node_admin::Outcome;
        let route = self
            .config
            .node_admin
            .as_ref()
            .ok_or(E::AdmTargetUnavailable)?;
        let rule = self
            .policy
            .operations
            .get(op.name())
            .ok_or(E::AdmForbidden)?;
        if !rule.worlds.contains(&route.world_id)
            || request
                .target
                .world_id
                .as_ref()
                .is_some_and(|id| id != &route.world_id)
            || request
                .target
                .node_id
                .as_ref()
                .is_some_and(|id| id != &route.node_id)
        {
            return Err(E::AdmTargetNotFound.into());
        }
        let expires = crate::policy::timestamp(&request.expires_at).ok_or(E::AdmExpired)?;
        let deadline =
            tokio::time::Instant::now() + self.clock.until(expires).min(Duration::from_secs(5));
        let receipt =
            match crate::node_admin::execute(route, &self.config.agent_id, request, deadline).await
            {
                Outcome::CharacterDisconnectPending => {
                    return Err(FinishError::CharacterDisconnectPending);
                }
                Outcome::Completed(receipt) => receipt,
                Outcome::CharacterDisconnectPreview { preview } => {
                    let mut response = self.response(request, Ok(None))?;
                    response.game_ledger_id = None;
                    response.dry_run_preview = Some(preview);
                    response.signature =
                        sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                    return Ok(response);
                }
                Outcome::KickPreview {
                    generation,
                    preview,
                } => return self.kick_preview_response(request, generation, preview),
                Outcome::NotIssued(code) => return Err(code.into()),
                Outcome::ReadFailed => return Err(FinishError::ReadFailed),
                Outcome::IssuedUnknown => return Err(FinishError::IssuedUnknown),
            };
        self.node_response(op, request, *receipt)
    }

    pub(crate) fn kick_preview_response(
        &self,
        request: &Request,
        generation: String,
        preview: oteryn_admin_contracts::Preview,
    ) -> Result<Response, FinishError> {
        let mut response = self.response(request, Ok(None))?;
        response.game_ledger_id = None;
        response.finish_preview(generation, preview)?;
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }

    fn node_response(
        &self,
        op: Operation,
        request: &Request,
        receipt: NodeReceipt,
    ) -> Result<Response, FinishError> {
        let result = (!request.dry_run).then(|| receipt.result.into());
        let mut response = self.response(request, Ok(result))?;
        response.request_id = receipt.request_id;
        response.game_ledger_id = Some(receipt.ledger_id);
        response.completed_at = Some(receipt.completed_at);
        if let Some(preview) = receipt.preview {
            if op == Operation::WorldStateSet {
                // Receipts retained before preview_revision carried the observation
                // in the World admission effect.
                let revision = receipt
                    .preview_revision
                    .or_else(|| {
                        preview
                            .effects
                            .iter()
                            .find(|effect| effect.aggregate == "world_admission")
                            .map(|effect| {
                                effect.before_revision.clone().unwrap_or_else(|| "0".into())
                            })
                    })
                    .ok_or(E::AdmInternal)?;
                response.finish_preview(revision, preview)?;
            } else {
                response.dry_run_preview = Some(preview);
            }
        } else if op == Operation::WorldStateSet {
            response.effective_revision = Some(receipt.operation_id);
        }
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }

    pub async fn process(&mut self, request: &Request) -> Result<Response, E> {
        match self.process_inner(request).await {
            Ok(response) => Ok(response),
            // Leave delivery unresolved unless durable evidence establishes the outcome.
            Err(
                FinishError::CharacterDisconnectPending
                | FinishError::CommitUnknown
                | FinishError::IssuedUnknown
                | FinishError::ReadFailed,
            ) => Err(E::AdmTargetUnavailable),
            Err(FinishError::Rejected(error)) => {
                let mut response = self.response(request, Err(error))?;
                // A failure is audited without retaining an idempotent result.
                // If the DB itself is unavailable, report no ledger id rather than
                // claiming an audit row that could not be persisted.
                let params_digest = digest(&request.params).unwrap_or_default();
                if !matches!(
                    tokio::time::timeout(
                        DATABASE_REPLY_BUDGET,
                        self.store
                            .audit(request, &params_digest, &response, self.clock.now()),
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    response.game_ledger_id = None;
                }
                response.signature =
                    sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                Ok(response)
            }
        }
    }
    pub async fn deliver(&mut self, batch: Value) -> Result<(), E> {
        let requests = batch.as_array().ok_or(E::AdmInvalidParams)?;
        if requests.len() > 32 {
            return Err(E::AdmLimitExceeded);
        }
        for value in requests {
            let request: Request =
                serde_json::from_value(value.clone()).map_err(|_| E::AdmInvalidParams)?;
            let response = match self.process(&request).await {
                Ok(response) => response,
                Err(E::AdmTargetUnavailable) => continue,
                Err(error) => return Err(error),
            };
            if request.operation == incident::OP.name() {
                let body = serde_json::to_value(response).map_err(|_| E::AdmInternal)?;
                self.incident_publish(&request, body).await?;
                continue;
            }
            if let Ok(body) = self.wire(&request, response).await {
                self.save_and_publish(&request.request_id, body).await;
            }
        }
        Ok(())
    }
    async fn wire(&self, request: &Request, response: Response) -> Result<Value, E> {
        let op = Operation::parse(&request.operation);
        let original = if response.game_ledger_id.is_some()
            && !op.is_some_and(|op| ACTIVE_NODE_OPERATIONS.contains(&op))
        {
            tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.retained_wire(&response))
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
        } else {
            None
        };
        let mut body = match original {
            Some(body) => body,
            None => serde_json::to_value(response).map_err(|_| E::AdmInternal)?,
        };
        if close_read_body(op, &mut body) {
            body["signature"] = json!(sign(&body, &self.signing_key).map_err(|_| E::AdmInternal)?);
        }
        Ok(body)
    }

    async fn save_and_publish(&mut self, request_id: &str, body: Value) {
        let agent = &self.config.agent_id;
        let epoch = self.config.owner_epoch as i64;
        let stored = tokio::time::timeout(
            DATABASE_REPLY_BUDGET,
            self.store.save_delivery(agent, epoch, request_id, &body),
        )
        .await;
        // A definitive response can still be delivered during a journal outage.
        self.publish(request_id, stored.ok().and_then(Result::ok).unwrap_or(body))
            .await;
    }

    async fn publish(&mut self, request_id: &str, mut body: Value) {
        let agent = &self.config.agent_id;
        let epoch = self.config.owner_epoch as i64;
        // A same-epoch replacement can have a different signing key. Sign the
        // original durable payload so its completion time and result stay intact.
        let Ok(signature) = sign(&body, &self.signing_key) else {
            return;
        };
        let Some(fields) = body.as_object_mut() else {
            return;
        };
        fields.insert("signature".into(), json!(signature));
        match self.transport.post("results", body).await {
            // A 409 here can be specific to a World. Hello, channel and heartbeat
            // still decide whether the agent itself has lost ownership.
            Ok(_) | Err(E::AdmAgentSuperseded) => {
                let _ = tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.store.close_delivery(agent, epoch, request_id),
                )
                .await;
            }
            Err(_) => {} // Retry from the journal until it expires.
        }
    }

    pub(crate) async fn reconcile(&mut self) -> Result<(), E> {
        let epoch = self.config.owner_epoch as i64;
        for _ in 0..8 {
            let Some(pending) = tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                self.store
                    .due(&self.config.agent_id, epoch, self.clock.now()),
            )
            .await
            .map_err(|_| E::AdmTargetUnavailable)??
            else {
                break;
            };
            if pending.owner_epoch != epoch {
                continue;
            }
            if pending.request.operation == incident::OP.name() {
                self.incident_reconcile(pending).await?;
                continue;
            }
            let request = pending.request;
            let body = if let Some(body) = pending.body {
                body
            } else {
                let Ok(Some(response)) = tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.recover(&request, &pending.binding),
                )
                .await
                else {
                    continue;
                };
                let Ok(body) = self.wire(&request, response).await else {
                    continue;
                };
                body
            };
            self.publish(&request.request_id, body).await;
        }
        Ok(())
    }

    async fn recover(&mut self, request: &Request, binding: &str) -> Option<Response> {
        let op = Operation::parse(&request.operation)?;
        if ACTIVE_NODE_OPERATIONS.contains(&op) {
            let receipt = self.store.node_receipt(request, binding).await.ok()??;
            if receipt.request_id != request.request_id
                || receipt.operation_id != request.admin_operation_id
                || receipt.result.operation() != op
                || receipt.preview.is_some() != request.dry_run
            {
                return None;
            }
            return self.node_response(op, request, receipt).ok();
        }
        let (recorded_binding, response) = self
            .store
            .lookup(&request.admin_operation_id)
            .await
            .ok()??;
        (recorded_binding == binding
            && response.admin_operation_id == request.admin_operation_id
            && response.request_id == request.request_id)
            .then_some(response)
    }

    /// Heartbeat and journal recovery have independent schedules.
    /// The reconciler's store clone must access the same durable records.
    pub async fn run(&mut self) -> Result<(), E>
    where
        S: Clone,
    {
        self.hello().await?;
        let transport = self.transport.clone();
        let agent_id = self.config.agent_id.clone();
        let owner_epoch = self.config.owner_epoch;
        let clock = self.clock.clone();
        let heartbeat = async move {
            let mut interval = tokio::time::interval(Duration::from_secs(10));
            loop {
                interval.tick().await;
                let time = OffsetDateTime::from_unix_timestamp(clock.now())
                    .map_err(|_| E::AdmInternal)?
                    .format(&Rfc3339)
                    .map_err(|_| E::AdmInternal)?;
                transport
                    .post(
                        "heartbeat",
                        json!({"agent_id":agent_id,"owner_epoch":owner_epoch,"clock":time}),
                    )
                    .await?;
            }
        };
        let mut reconciler = self.clone();
        let reconciliation = async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                // The row limit bounds each pass and lets claimed rows finish
                // while channel polling continues independently.
                let _ = reconciler.reconcile().await;
            }
        };
        let worker = async {
            loop {
                let body = json!({"agent_id":self.config.agent_id,"owner_epoch":self.config.owner_epoch,"wait_seconds":25,"limit":32});
                let batch = self.transport.post("channel", body).await?;
                self.deliver(batch).await?;
            }
        };
        tokio::select! {
            result = worker => result,
            result = heartbeat => result,
            result = reconciliation => result,
        }
    }
}

// A retained body from the pre-release writer may still contain the removed members.
// Preserve the original bytes and signature of every already-compatible result.
fn close_read_body(op: Option<Operation>, body: &mut Value) -> bool {
    let result = &mut body["result"];
    match op {
        Some(Operation::WorldGet) => {
            let removed = result
                .as_object_mut()
                .and_then(|world| world.remove("admission_revision"));
            if let Some(revision) = removed {
                if !revision.is_null() && body["effective_revision"].is_null() {
                    body["effective_revision"] = revision;
                }
                return true;
            }
            false
        }
        Some(Operation::WorldList | Operation::OpsOverviewGet | Operation::PlayerSearch) => {
            let (rows, field) = if op == Some(Operation::PlayerSearch) {
                ("players", "live_session")
            } else {
                ("worlds", "admission_revision")
            };
            let mut changed = false;
            if let Some(rows) = result.get_mut(rows).and_then(Value::as_array_mut) {
                for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                    changed |= row.remove(field).is_some();
                }
            }
            changed
        }
        _ => false,
    }
}
