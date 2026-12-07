use crate::{
    config::Config,
    policy::Policy,
    store::{DATABASE_REPLY_BUDGET, FinishError, IdempotencyStore, NonceStore, StoredEffect},
    verifier::{self, Evidence},
};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{ErrorCode as E, *};
use serde_json::{Value, json};
use std::{collections::BTreeSet, future::Future, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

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
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30));
        let client = if config.environment_trust.is_some() {
            client.tls_certs_only([ca])
        } else {
            client.add_root_certificate(ca)
        }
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

/// The first implemented version is the one sent in the legacy hello.
fn executor_versions(operation: &str) -> &'static [u32] {
    if operation == Operation::PlayerKick.name() {
        &[2]
    } else {
        &[1]
    }
}

pub struct Agent<T, S, C> {
    pub config: Config,
    pub policy: Policy,
    pub transport: T,
    pub read_pool: Option<sqlx::PgPool>,
    pub store: S,
    pub clock: C,
    pub signing_key: SigningKey,
    negotiated: Option<NegotiatedWireVersions>,
}
impl<T, S, C> Agent<T, S, C> {
    pub fn new(
        config: Config,
        policy: Policy,
        transport: T,
        read_pool: Option<sqlx::PgPool>,
        store: S,
        clock: C,
        signing_key: SigningKey,
    ) -> Self {
        Self {
            config,
            policy,
            transport,
            read_pool,
            store,
            clock,
            signing_key,
            negotiated: None,
        }
    }
}
impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    fn check_environment_trust(&self) -> Result<(), E> {
        match &self.config.environment_trust {
            None if self.policy.environment.is_none() => Ok(()),
            Some(trust)
                if self.policy.environment == Some(trust.environment)
                    && trust.contains(self.clock.now())
                    && trust.public_key == self.signing_key.verifying_key()
                    && !self
                        .policy
                        .signers
                        .iter()
                        .any(|s| s.key() == Some(trust.public_key)) =>
            {
                Ok(())
            }
            _ => Err(E::AdmSignerUntrusted),
        }
    }

    fn clock_text(&self) -> Result<String, E> {
        OffsetDateTime::from_unix_timestamp(self.clock.now())
            .map_err(|_| E::AdmInternal)?
            .format(&Rfc3339)
            .map_err(|_| E::AdmInternal)
    }
    fn operations(&self) -> BTreeSet<String> {
        let mut operations = advertised();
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

    pub async fn hello(&mut self) -> Result<(), E> {
        self.negotiated = None;
        self.check_environment_trust()?;
        let operations = self.operations();
        let legacy = WireVersions {
            operations: operations
                .iter()
                .map(|operation| OperationVersion {
                    operation: operation.clone(),
                    version: executor_versions(operation)[0],
                })
                .collect(),
            result_schema_revisions: [ResultSchemaRevision::V1.number()].into(),
        };
        let mut body = json!({
            "agent_id":self.config.agent_id, "build_revision":self.config.build_revision,
            "catalog_digest":digest(&schemas().map_err(|_| E::AdmInternal)?).map_err(|_| E::AdmInternal)?,
            "operations":legacy.operations,
            "worlds":self.config.worlds,"nodes":self.config.nodes,"owner_epoch":self.config.owner_epoch,"clock":self.clock_text()?
        });
        if !self.config.negotiate_wire_versions {
            self.transport.post("hello", body).await?;
            return Ok(());
        }

        let offer = WireVersions {
            operations: operations
                .iter()
                .flat_map(|operation| {
                    executor_versions(operation)
                        .iter()
                        .map(|&version| OperationVersion {
                            operation: operation.clone(),
                            version,
                        })
                })
                .collect(),
            result_schema_revisions: ResultSchemaRevision::ALL
                .iter()
                .map(|r| r.number())
                .collect(),
        };
        body["operations"] = json!(offer.operations);
        body["result_schema_revisions"] = json!(offer.result_schema_revisions);
        let reply = self.transport.post("hello", body).await?;
        let negotiated = if reply.is_null() {
            legacy.clone().negotiate(&legacy)
        } else {
            let peer: WireVersions =
                serde_json::from_value(reply).map_err(|_| E::AdmInvalidParams)?;
            offer.negotiate(&peer)
        };
        self.negotiated = Some(negotiated.map_err(|_| E::AdmInvalidParams)?);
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
    async fn process_inner(
        &mut self,
        r: &Request,
        op: Operation,
        now: i64,
    ) -> Result<Response, FinishError> {
        // Step 4 is atomic across agents/restarts; a failed later check still burns the nonce.
        let nonce_seen =
            !tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.claim_nonce(&r.nonce, now))
                .await
                .map_err(|_| E::AdmTargetUnavailable)??;
        let preview_digest = if !nonce_seen && verifier::r4_approval_required(r) {
            tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.trusted_effect_preview(r))
                .await
                .map_err(|_| FinishError::ReadFailed)?
                .map_err(|_| FinishError::ReadFailed)?
        } else {
            None
        };
        let evidence = Evidence {
            nonce_seen,
            preview_digest,
            ..Evidence::default()
        };
        let params_digest = verifier::authorize(r, &self.policy, op, &evidence, now)?;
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
            || (self.config.environment_trust.is_some()
                && r.target
                    .node_id
                    .as_ref()
                    .is_some_and(|node| !self.config.nodes.contains(node)))
        {
            return Err(E::AdmTargetNotFound.into());
        }

        let expires = crate::policy::timestamp(&r.expires_at).ok_or(E::AdmExpired)?;
        let deadline = tokio::time::Instant::now() + self.clock.until(expires);
        if r.kind == Kind::Command {
            self.journal(r, &replay_digest, deadline).await?;
        }
        let retained = tokio::time::timeout_at(
            deadline,
            self.store
                .lookup_claim(&r.admin_operation_id, &replay_digest, node_command),
        )
        .await
        .map_err(|_| FinishError::NotIssued(E::AdmExpired))?
        .map_err(FinishError::NotIssued)?;
        crate::read::check_deadline(deadline).map_err(FinishError::NotIssued)?;
        if node_command {
            return self.process_node(op, r).await;
        }
        let response = tokio::time::timeout_at(deadline, async {
            // Recheck current visibility and offline state even on an identical replay.
            let snapshot =
                crate::read::preconditions(op, &r.target, self.read_pool.as_ref(), deadline)
                    .await?;
            if let Some(response) = retained {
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
        crate::read::check_deadline(deadline).map_err(FinishError::NotIssued)?;
        let (response, retain) = response
            .map_err(|_| FinishError::NotIssued(E::AdmExpired))?
            .map_err(FinishError::NotIssued)?;
        if !retain {
            return Ok(response);
        }
        if r.kind == Kind::Query {
            self.journal(r, &replay_digest, deadline).await?;
        }
        let params_digest = replay_digest;
        let finished = if op == Operation::OpsAlertsAck || op.is_sanction_write() {
            let worlds = crate::read::scoped_worlds(op, &r.target, &self.config, &self.policy)
                .map_err(FinishError::NotIssued)?;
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
        if matches!(finished, Err(FinishError::CommitUnknown))
            && let Ok(Some(response)) =
                tokio::time::timeout(DATABASE_REPLY_BUDGET, self.recover(r, &params_digest)).await
        {
            return Ok(response);
        }
        finished
    }
    async fn journal(
        &mut self,
        request: &Request,
        binding: &str,
        deadline: tokio::time::Instant,
    ) -> Result<(), FinishError> {
        tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + DATABASE_REPLY_BUDGET),
            self.store.journal(
                &self.config.agent_id,
                self.config.owner_epoch,
                request,
                binding,
            ),
        )
        .await
        .map_err(|_| E::AdmTargetUnavailable)??;
        crate::read::check_deadline(deadline).map_err(FinishError::NotIssued)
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
            .ok_or(FinishError::NotIssued(E::AdmTargetUnavailable))?;
        let rule = self
            .policy
            .operations
            .get(op.name())
            .ok_or(FinishError::NotIssued(E::AdmForbidden))?;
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
            return Err(FinishError::NotIssued(E::AdmTargetNotFound));
        }
        let expires = crate::policy::timestamp(&request.expires_at).ok_or(E::AdmExpired)?;
        let deadline =
            tokio::time::Instant::now() + self.clock.until(expires).min(Duration::from_secs(5));
        let receipt =
            match crate::node_admin::execute(route, &self.config.agent_id, request, deadline).await
            {
                Outcome::Completed(receipt) => receipt,
                Outcome::KickPreview { preview } => {
                    let mut response = self.response(request, Ok(None))?;
                    response.game_ledger_id = None;
                    response.dry_run_preview = Some(preview);
                    response.signature =
                        sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                    return Ok(response);
                }
                Outcome::NotIssued(code) => return Err(FinishError::NotIssued(code)),
                Outcome::ReadFailed => return Err(FinishError::ReadFailed),
                Outcome::IssuedUnknown => return Err(FinishError::IssuedUnknown),
            };
        self.node_response(op, request, *receipt)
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
            response.dry_run_preview = Some(preview);
        } else if op == Operation::WorldStateSet {
            response.effective_revision = Some(receipt.operation_id);
        }
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }

    pub async fn process(&mut self, request: &Request) -> Result<Response, E> {
        self.check_environment_trust()?;
        if self.config.negotiate_wire_versions && self.negotiated.is_none() {
            return Err(E::AdmTargetUnavailable);
        }
        let now = self.clock.now();
        let authentication = verifier::authenticate(request, &self.policy, &self.operations(), now);
        let outcome = match authentication
            .and_then(|op| self.require_operation_version(op, request.operation_version))
        {
            Ok(op) => self.process_inner(request, op, now).await,
            Err(code) => Err(code.into()),
        };
        match outcome {
            Ok(response) => Ok(response),
            // Leave delivery unresolved unless durable evidence establishes the outcome.
            Err(
                FinishError::CommitUnknown | FinishError::IssuedUnknown | FinishError::ReadFailed,
            ) => Err(E::AdmTargetUnavailable),
            Err(
                FinishError::Rejected(E::AdmAgentSuperseded)
                | FinishError::NotIssued(E::AdmAgentSuperseded),
            ) => Err(E::AdmAgentSuperseded),
            Err(failure @ (FinishError::Rejected(error) | FinishError::NotIssued(error))) => {
                let journalable = uuid::Uuid::try_parse(&request.request_id).is_ok();
                if request.kind == Kind::Command && journalable {
                    let not_issued = matches!(failure, FinishError::NotIssued(_)).then_some(error);
                    match self.reconcile_local_effect(request, not_issued).await? {
                        StoredEffect::Legacy if error == E::AdmReplay => {
                            let binding = tokio::time::timeout(
                                DATABASE_REPLY_BUDGET,
                                self.store
                                    .legacy_delivery_binding(&self.config.agent_id, request),
                            )
                            .await
                            .map_err(|_| E::AdmTargetUnavailable)??;
                            if let Some(binding) = binding {
                                return tokio::time::timeout(
                                    DATABASE_REPLY_BUDGET,
                                    self.recover_legacy(request, &binding),
                                )
                                .await
                                .ok()
                                .flatten()
                                .ok_or(E::AdmTargetUnavailable);
                            }
                        }
                        StoredEffect::Legacy | StoredEffect::NoAttempt => {}
                        StoredEffect::Unknown => return Err(E::AdmTargetUnavailable),
                        StoredEffect::Evidence(proof) => {
                            return self.proof_response(request, &proof);
                        }
                    }
                }
                let mut response = self.response(request, Err(error))?;
                // A failure is audited without retaining an idempotent result.
                // If the DB itself is unavailable, report no ledger id rather than
                // claiming an audit row that could not be persisted.
                let params_digest = digest(&request.params).unwrap_or_default();
                if !journalable
                    || !matches!(
                        tokio::time::timeout(
                            DATABASE_REPLY_BUDGET,
                            self.store
                                .audit(request, &params_digest, &response, self.clock.now()),
                        )
                        .await,
                        Ok(Ok(()))
                    )
                {
                    response.game_ledger_id = None;
                }
                response.signature =
                    sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                Ok(response)
            }
        }
    }

    fn require_operation_version(&self, op: Operation, version: u32) -> Result<Operation, E> {
        match &self.negotiated {
            Some(versions) if versions.allows_operation(op.name(), version) => Ok(op),
            None if Some(&version) == executor_versions(op.name()).first() => Ok(op),
            None if op == Operation::PlayerKick => Err(E::AdmPreconditionFailed),
            _ => Err(E::AdmUnknownOperation),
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
            if let Ok(body) = self.wire(&request, response).await {
                self.publish(&request, &body).await?;
            }
        }
        Ok(())
    }
    /// Build a signed pending delivery for an admitted account command.
    /// The executor owns its delivery and terminal receipt lifecycle.
    pub fn pending_account_result(
        &self,
        request: &Request,
        pending: PendingAccountResult,
        game_ledger_id: Option<String>,
    ) -> Result<Value, E> {
        self.check_environment_trust()?;
        let revision = self.result_schema_revision()?;
        let response = pending
            .sign(
                request,
                &self.config.agent_id,
                &self.config.build_revision,
                game_ledger_id,
                &self.signing_key,
            )
            .map_err(|_| E::AdmInvalidParams)?;
        let body = serde_json::to_value(response).map_err(|_| E::AdmInternal)?;
        revision
            .encode(body, &self.signing_key)
            .map_err(|_| E::AdmInvalidParams)
    }

    fn result_schema_revision(&self) -> Result<ResultSchemaRevision, E> {
        match &self.negotiated {
            Some(versions) => Ok(versions.result_schema_revision()),
            None if !self.config.negotiate_wire_versions => Ok(ResultSchemaRevision::V1),
            None => Err(E::AdmTargetUnavailable),
        }
    }

    async fn wire(&self, request: &Request, response: Response) -> Result<Value, E> {
        let op = Operation::parse(&request.operation);
        let original = if response.game_ledger_id.is_some()
            && !op.is_some_and(|op| ACTIVE_NODE_OPERATIONS.contains(&op))
        {
            tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.retained_wire(&response))
                .await
                .map_err(|_| E::AdmTargetUnavailable)??
        } else {
            None
        };
        let mut body = match original {
            Some(body) => body,
            None => serde_json::to_value(response).map_err(|_| E::AdmInternal)?,
        };
        let revision = self.result_schema_revision()?;
        if close_read_body(op, &mut body) {
            if self.config.environment_trust.is_some() || revision == ResultSchemaRevision::V2 {
                return Err(E::AdmInvalidParams);
            }
            body["signature"] = json!(sign(&body, &self.signing_key).map_err(|_| E::AdmInternal)?);
        }
        revision
            .encode(body, &self.signing_key)
            .map_err(|_| E::AdmInvalidParams)
    }

    fn result_can_be_published(&self, request: &Request, body: &Value) -> bool {
        let Ok(revision) = ResultSchemaRevision::from_envelope(body) else {
            return false;
        };
        let shared = match &self.negotiated {
            Some(versions) => versions.allows_result_schema(revision),
            None => !self.config.negotiate_wire_versions && revision == ResultSchemaRevision::V1,
        };
        if !shared {
            return false;
        }
        let Some(trust) = &self.config.environment_trust else {
            return revision == ResultSchemaRevision::V1
                || body["signature"].as_str().is_some_and(|sig| {
                    verify_signature(body, sig, &self.signing_key.verifying_key()).is_ok()
                });
        };
        trust.contains(self.clock.now())
            && body["agent_id"] == self.config.agent_id
            && body["request_id"] == request.request_id
            && body["admin_operation_id"] == request.admin_operation_id
            && body["completed_at"]
                .as_str()
                .and_then(crate::policy::timestamp)
                .is_some_and(|completed| trust.contains(completed))
            && body["signature"]
                .as_str()
                .is_some_and(|sig| verify_signature(body, sig, &trust.public_key).is_ok())
    }

    async fn publish(&mut self, request: &Request, body: &Value) -> Result<(), E> {
        if !self.result_can_be_published(request, body) {
            return Ok(());
        }
        let journalable = uuid::Uuid::try_parse(&request.request_id).is_ok();
        let stored = if journalable {
            let stored = tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                self.store.save_delivery(
                    &self.config.agent_id,
                    self.config.owner_epoch,
                    request,
                    body,
                ),
            )
            .await;
            let Ok(Ok(stored)) = stored else {
                return Ok(());
            };
            stored
        } else if matches!(body["status"].as_str(), Some("rejected" | "expired")) {
            // No attempt or journal can exist for a non-UUID request ID.
            body.clone()
        } else {
            return Ok(());
        };
        // The journal may already hold a different envelope. Verify what we send.
        if !self.result_can_be_published(request, &stored) {
            return Ok(());
        }
        if journalable
            && request.kind == Kind::Command
            && !matches!(
                tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.store.can_publish_attempt(
                        request,
                        &self.config.agent_id,
                        self.config.owner_epoch
                    ),
                )
                .await,
                Ok(Ok(true))
            )
        {
            return Ok(());
        }
        match self.transport.post("results", stored).await {
            Ok(ack) if journalable && ack == json!({"status":"recorded"}) => {
                let _ = tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.store.acknowledge(&self.config.agent_id, request),
                )
                .await;
            }
            Err(E::AdmAgentSuperseded) => return Err(E::AdmAgentSuperseded),
            Ok(_) | Err(_) => {} // Keep the signed body until the peer records it.
        }
        Ok(())
    }

    pub(crate) async fn reconcile(&mut self) -> Result<(), E> {
        self.check_environment_trust()?;
        let due =
            tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.due(&self.config.agent_id))
                .await;
        let Ok(Ok(due)) = due else {
            return Ok(());
        };
        for pending in due {
            let request = pending.request;
            let body = if let Some(body) = pending.body {
                body
            } else {
                let evidence = tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.recover(&request, &pending.binding),
                )
                .await;
                let Ok(Some(response)) = evidence else {
                    continue;
                };
                let Ok(body) = self.wire(&request, response).await else {
                    continue;
                };
                body
            };
            self.publish(&request, &body).await?;
        }
        Ok(())
    }

    async fn reconcile_local_effect(
        &self,
        request: &Request,
        close: Option<E>,
    ) -> Result<StoredEffect, E> {
        tokio::time::timeout(
            DATABASE_REPLY_BUDGET,
            self.store.reconcile_local_effect(
                request,
                &self.config.agent_id,
                self.config.owner_epoch,
                close,
            ),
        )
        .await
        .map_err(|_| E::AdmTargetUnavailable)?
    }

    fn proof_response(
        &self,
        request: &Request,
        proof: &EffectLedgerEvidence,
    ) -> Result<Response, E> {
        if proof.request_id != request.request_id
            || proof.admin_operation_id != request.admin_operation_id
            || proof.original_agent_id != self.config.agent_id
            || proof.original_owner_epoch != self.config.owner_epoch
            || proof.current_agent_id != self.config.agent_id
            || proof.current_owner_epoch != self.config.owner_epoch
        {
            return Err(E::AdmTargetUnavailable);
        }
        match (proof.status, &proof.receipt) {
            (EffectLedgerStatus::Committed, Some(EffectLedgerReceipt::Agent(receipt))) => {
                Ok((**receipt).clone())
            }
            (EffectLedgerStatus::Committed, Some(EffectLedgerReceipt::Node(receipt))) => {
                let op = Operation::parse(&request.operation).ok_or(E::AdmUnknownOperation)?;
                self.node_response(op, request, (**receipt).clone())
                    .map_err(|_| E::AdmTargetUnavailable)
            }
            (EffectLedgerStatus::NoEffect, Some(EffectLedgerReceipt::NoEffect(receipt))) => {
                let mut response = self.response(request, Err(receipt.reason))?;
                response.game_ledger_id = Some(receipt.ledger_id.clone());
                response.completed_at = Some(receipt.closed_at.clone());
                response.signature =
                    sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                Ok(response)
            }
            _ => Err(E::AdmTargetUnavailable),
        }
    }

    async fn recover(&mut self, request: &Request, binding: &str) -> Option<Response> {
        if request.kind == Kind::Command {
            match self.reconcile_local_effect(request, None).await.ok()? {
                StoredEffect::Legacy => {}
                StoredEffect::NoAttempt | StoredEffect::Unknown => return None,
                StoredEffect::Evidence(proof) => return self.proof_response(request, &proof).ok(),
            }
        }

        self.recover_legacy(request, binding).await
    }

    async fn recover_legacy(&mut self, request: &Request, binding: &str) -> Option<Response> {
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

    /// Heartbeats run independently during both polling and batch processing.
    /// Any supersession response terminates the session immediately.
    pub async fn run(&mut self) -> Result<(), E> {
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
        let worker = async {
            let transport = self.transport.clone();
            let mut retry = tokio::time::interval(Duration::from_secs(5));
            retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                self.check_environment_trust()?;
                let body = json!({"agent_id":self.config.agent_id,"owner_epoch":self.config.owner_epoch,"wait_seconds":25,"limit":32});
                let mut poll = std::pin::pin!(transport.post("channel", body));
                let batch = loop {
                    tokio::select! {
                        batch = &mut poll => break batch?,
                        _ = retry.tick() => self.reconcile().await?,
                    }
                };
                self.deliver(batch).await?;
            }
        };
        tokio::select! {
            result = worker => result,
            result = heartbeat => result,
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
