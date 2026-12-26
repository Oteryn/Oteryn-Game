use crate::{
    config::Config,
    policy::Policy,
    store::{
        DATABASE_REPLY_BUDGET, DeliverySave, FinishError, IdempotencyStore, NonceStore,
        PostgresStore, StoredEffect,
    },
    verifier::{self, Evidence},
};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{ErrorCode as E, *};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    future::Future,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::mpsc;

#[cfg(test)]
#[path = "tests/channel/http_fixture.rs"]
pub(crate) mod http_fixture;

mod adm_g18_migrations;
mod incident;

mod market_cancel;

mod staff;

pub const PREFIX: &str = "/internal/v1/admin-control";
const RESULT_RETRY_CAPACITY: usize = 32;

// The expiry bounds how long a retained delivery can be retried. The digest
// binds the entire signed request, including both delivery and operation IDs.
type AttemptKey = (i64, String, u64, String);
type AttemptPublications =
    Arc<Mutex<BTreeMap<AttemptKey, Arc<tokio::sync::Mutex<AttemptPublication>>>>>;
type ResultRetry = (Request, Value, bool);

#[derive(Default)]
struct AttemptPublication {
    confirmed_body: Option<Value>,
    retired: bool,
}

impl AttemptPublication {
    fn retire(&mut self) {
        self.confirmed_body = None;
        self.retired = true;
    }
}

#[derive(PartialEq, Eq)]
enum DeliveryEvidence {
    BeforeNonce,
    BadSignature,
    NonceAdmitted,
    Replay,
    LegacyJournal,
    EffectJournal,
}

#[derive(serde::Deserialize)]
struct RollbackKickPreview {
    effective_revision: String,
    preview: Preview,
    completed_at: String,
}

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

/// The outbound client with this host's certificate. `only_ca` drops the
/// public roots.
pub(crate) fn mtls_client(
    certificate: &Path,
    private_key: &Path,
    ca: &Path,
    only_ca: bool,
) -> Result<reqwest::Client, WireError> {
    let mut pem = std::fs::read(certificate)?;
    pem.push(b'\n');
    pem.extend(std::fs::read(private_key)?);
    let identity = reqwest::Identity::from_pem(&pem)?;
    let ca = reqwest::Certificate::from_pem(&std::fs::read(ca)?)?;
    let client = reqwest::Client::builder()
        .identity(identity)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30));
    let client = if only_ca {
        client.tls_certs_only([ca])
    } else {
        client.add_root_certificate(ca)
    };
    Ok(client.build()?)
}

#[derive(Clone)]
pub struct HttpsTransport {
    client: reqwest::Client,
    origin: String,
}
impl HttpsTransport {
    pub fn new(config: &Config) -> Result<Self, WireError> {
        let client = mtls_client(
            &config.mtls_certificate_path,
            &config.mtls_private_key_path,
            &config.mtls_ca_path,
            config.environment_trust.is_some(),
        )?;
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
    negotiated: Option<NegotiatedWireVersions>,
    attempt_publications: AttemptPublications,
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
            attempt_publications: AttemptPublications::default(),
        }
    }
}
impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    fn clock_time(&self) -> Result<OffsetDateTime, E> {
        OffsetDateTime::from_unix_timestamp(self.clock.now()).map_err(|_| E::AdmInternal)
    }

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
        self.clock_time()?
            .format(&Rfc3339)
            .map_err(|_| E::AdmInternal)
    }
    pub(crate) fn operations(&self) -> BTreeSet<String> {
        let mut operations = advertised();
        operations.retain(|name| {
            !staff::needs_revision_two(name)
                || (self.config.negotiate_wire_versions
                    && self.config.environment_trust.is_some()
                    && self.policy.operations.contains_key(name))
        });
        operations.extend(crate::read::activity::catalog_registration());
        for op in [
            Operation::AccountSessionRevocationStatusGet,
            Operation::AdminAgentList,
            Operation::CharacterDeletionStatusGet,
            Operation::WorldEventDefinitionList,
            Operation::WorldEventInstanceList,
        ] {
            if self.policy.operations.get(op.name()).is_some_and(|rule| {
                self.config
                    .worlds
                    .iter()
                    .any(|world| rule.worlds.contains(world))
            }) {
                operations.insert(op.name().into());
            }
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
        for op in incident::OPS {
            if self.policy.operations.get(op.name()).is_some_and(|rule| {
                rule.min_risk_class == RiskClass::R1
                    && self
                        .config
                        .worlds
                        .iter()
                        .any(|world| rule.worlds.contains(world))
            }) {
                operations.insert(op.name().into());
            }
        }
        if self.config.adm_g18_migrations.is_some()
            && self.config.environment_trust.is_some()
            && self
                .policy
                .operations
                .contains_key(Operation::DbMigrationsApply.name())
        {
            operations.insert(Operation::DbMigrationsApply.name().into());
        }
        operations.extend(crate::read::adm_g12::available(
            &self.config,
            &self.policy,
            self.read_pool.is_some(),
        ));
        if let Some(route) = &self.config.node_admin {
            operations.extend(
                ACTIVE_NODE_OPERATIONS
                    .iter()
                    .filter(|op| {
                        (!matches!(
                            op,
                            Operation::GuildDisband
                                | Operation::GuildMemberRemove
                                | Operation::GuildRename
                                | Operation::HouseEvict
                                | Operation::HouseReset
                                | Operation::HouseTransfer
                                | Operation::MarketOfferCancel
                                | Operation::PlayerMessage
                                | Operation::WorldBroadcast
                                | Operation::WorldEventControl
                                | Operation::WorldMaintenanceControl
                                | Operation::WorldSaveNow
                                | Operation::PlayerGmGrant
                                | Operation::PlayerStatsSet
                        ) || self.config.environment_trust.is_some())
                            && self
                                .policy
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
        // Keep rescue out of Platform discovery until the Game ships its authorization adapter.
        let advertised_pairs = || {
            self.operation_pairs()
                .filter(|pair| pair.operation != Operation::CharacterRescueTeleport.name())
                .filter(|pair| {
                    let Some(op) = Operation::parse(&pair.operation) else {
                        return false;
                    };
                    // Retain the account-ban catalogue entry for historical receipts.
                    !op.is_sanction_write()
                        || op.is_staff_write()
                        || op == Operation::SanctionBanAccount
                        || self.policy.operations.get(op.name()).is_some_and(|rule| {
                            self.config
                                .worlds
                                .iter()
                                .any(|world| rule.worlds.contains(world))
                        })
                })
        };
        let legacy = WireVersions {
            operations: advertised_pairs()
                .filter(Self::legacy_pair)
                .filter(|pair| !staff::needs_revision_two(&pair.operation))
                .collect(),
            result_schema_revisions: [ResultSchemaRevision::V1.number()].into(),
        };
        let mut body = json!({
            "agent_id":self.config.agent_id, "build_revision":self.config.build_revision,
            "catalog_digest":crate::read::activity::catalog_digest()?,
            "operations":legacy.operations,
            "worlds":self.config.worlds,"nodes":self.config.nodes,"owner_epoch":self.config.owner_epoch,"clock":self.clock_text()?
        });
        if !self.config.negotiate_wire_versions {
            self.transport.post("hello", body).await?;
            return Ok(());
        }

        let offer = WireVersions {
            operations: advertised_pairs().collect(),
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
    pub(crate) fn response(
        &self,
        request: &Request,
        result: Result<Option<OperationResult>, E>,
    ) -> Result<Response, E> {
        self.response_at(request, result, self.clock_time()?)
    }

    fn response_at(
        &self,
        request: &Request,
        result: Result<Option<OperationResult>, E>,
        completed_at: OffsetDateTime,
    ) -> Result<Response, E> {
        let result = result.map_err(|code| {
            if self.config.event_error_codes_enabled {
                code
            } else {
                code.event_fallback()
            }
        });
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
            completed_at: Some(completed_at.format(&Rfc3339).map_err(|_| E::AdmInternal)?),
            agent_id: self.config.agent_id.clone(),
            agent_build: self.config.build_revision.clone(),
            signature: String::new(),
        };
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }
    async fn authorize_delivery(
        &mut self,
        r: &Request,
        op: Operation,
        now: i64,
        delivery_evidence: &mut DeliveryEvidence,
    ) -> Result<String, FinishError> {
        crate::read::activity::check_registration(op, r.operation_version)?;
        // Step 4 is atomic across agents/restarts; a failed later check still burns the nonce.
        let nonce_seen =
            !tokio::time::timeout(DATABASE_REPLY_BUDGET, self.store.claim_nonce(&r.nonce, now))
                .await
                .map_err(|_| E::AdmTargetUnavailable)??;
        *delivery_evidence = if nonce_seen {
            DeliveryEvidence::Replay
        } else {
            DeliveryEvidence::NonceAdmitted
        };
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
        match verifier::authorize(r, &self.policy, op, &evidence, now) {
            Err(error) if op == Operation::DbMigrationsApply && !nonce_seen => {
                if let Some(journaled) = self.journal_migration_refusal(r, error).await? {
                    *delivery_evidence = journaled;
                    return Err(FinishError::NotIssued(error));
                }
                Err(error.into())
            }
            authorized => authorized.map_err(Into::into),
        }
    }

    /// Verify and register a signed delivery for the local offline owner.
    pub async fn register_offline_character(
        &mut self,
        request: Request,
    ) -> Result<NodeAdminRequest, E> {
        self.check_environment_trust()?;
        if self.config.environment_trust.is_none() {
            return Err(E::AdmSignerUntrusted);
        }
        let operations = oteryn_admin_contracts::OFFLINE_CHARACTER_OPERATIONS
            .iter()
            .map(|op| op.name().to_owned())
            .collect();
        let now = self.clock.now();
        let op = verifier::authenticate(&request, &self.policy, &operations, now)?;
        if request
            .target
            .world_id
            .as_ref()
            .is_none_or(|world| !self.config.worlds.contains(world))
            || request.target.node_id.is_some()
        {
            return Err(E::AdmTargetNotFound);
        }
        if op.is_item_correction() && request.dry_run && !request.approvals.is_empty() {
            return Err(E::AdmControlMissing);
        }
        if matches!(
            self.reconcile_local_effect(&request, None).await?,
            StoredEffect::Evidence(_)
        ) {
            return Ok(NodeAdminRequest {
                agent_id: self.config.agent_id.clone(),
                request,
            });
        }
        let offline_error = |error| match error {
            FinishError::Rejected(code) | FinishError::NotIssued(code) => code,
            _ => E::AdmTargetUnavailable,
        };
        self.authorize_delivery(&request, op, now, &mut DeliveryEvidence::BeforeNonce)
            .await
            .map_err(offline_error)?;
        let expires = crate::policy::timestamp(&request.expires_at).ok_or(E::AdmExpired)?;
        let binding = node_command_binding(&request).map_err(|_| E::AdmInvalidParams)?;
        self.journal(
            &request,
            &binding,
            tokio::time::Instant::now() + self.clock.until(expires),
        )
        .await
        .map_err(offline_error)?;
        Ok(NodeAdminRequest {
            agent_id: self.config.agent_id.clone(),
            request,
        })
    }

    async fn process_inner(
        &mut self,
        r: &Request,
        op: Operation,
        now: i64,
        delivery_evidence: &mut DeliveryEvidence,
    ) -> Result<Response, FinishError> {
        let params_digest = self
            .authorize_delivery(r, op, now, delivery_evidence)
            .await?;
        if op == Operation::PlayerInventoryGet && r.operation_version == 2 {
            crate::read::item_correction::check_request_scope(&self.config, &self.policy, r)?;
        }
        if op == Operation::CharacterDeletionStatusGet {
            crate::read::character_deletion_status::validate(r)?;
        }
        if op == Operation::DbQueryRead {
            crate::read::sql_read::check_request(r, &self.config, &self.policy)?;
        }
        if op == Operation::AnalyticsQuery {
            crate::read::adm_g14::check_request(r, &self.config)?;
        }
        if incident::OPS.contains(&op) {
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
            op if retains_adm4_result(op)
                || crate::read::activity::handles(op, r.operation_version) =>
            {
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
                && !self.config.nodes.is_empty()
                && r.target
                    .node_id
                    .as_ref()
                    .is_some_and(|node| !self.config.nodes.contains(node)))
        {
            return Err(E::AdmTargetNotFound.into());
        }

        let expires = crate::policy::timestamp(&r.expires_at).ok_or(E::AdmExpired)?;
        let deadline = tokio::time::Instant::now() + self.clock.until(expires);
        // Before the journal, so a Node that was replaced is refused without an attempt.
        tokio::time::timeout_at(
            deadline,
            crate::read::check_live_node(
                op,
                &r.target,
                &self.config,
                &self.policy,
                self.read_pool.as_ref(),
                deadline,
            ),
        )
        .await
        .map_err(|_| E::AdmExpired)??;
        if r.kind == Kind::Command {
            *delivery_evidence = if self.journal(r, &replay_digest, deadline).await? {
                DeliveryEvidence::LegacyJournal
            } else {
                DeliveryEvidence::EffectJournal
            };
            if op.is_item_correction() && r.dry_run && !r.approvals.is_empty() {
                return Err(FinishError::NotIssued(E::AdmControlMissing));
            }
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
            let result = if crate::read::activity::handles(op, r.operation_version) && r.dry_run {
                crate::read::activity::validate_request(
                    op,
                    r,
                    &crate::read::scoped_worlds(op, &r.target, &self.config, &self.policy)?,
                )?;
                None
            } else if retains_adm4_result(op) {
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
        let finished = if retains_adm4_result(op) {
            let worlds = crate::read::scoped_worlds(op, &r.target, &self.config, &self.policy)
                .map_err(FinishError::NotIssued)?;
            let mut nodes = self.config.nodes.clone();
            if nodes.is_empty()
                && op == Operation::OpsAlertsAck
                && let Some(pool) = &self.read_pool
            {
                nodes = tokio::time::timeout_at(
                    deadline,
                    crate::read::live_nodes(&worlds, pool, deadline),
                )
                .await
                .map_err(|_| FinishError::NotIssued(E::AdmExpired))?
                .map_err(FinishError::NotIssued)?;
            }
            let commit = crate::store::CommandCommit {
                request: r,
                replay_digest: &params_digest,
                response: &response,
                worlds: &worlds,
                world_inventory: &self.config.worlds,
                nodes: &nodes,
                signing_key: &self.signing_key,
                now,
                deadline,
            };
            match op {
                Operation::DbMigrationsApply => {
                    let route = self
                        .config
                        .adm_g18_migrations
                        .as_ref()
                        .ok_or(E::AdmForbidden)?;
                    self.store.finish_g18_migrations(route, commit).await
                }
                Operation::OpsAlertsAck => self.store.finish_ack(commit).await,
                _ => self.store.finish_sanction(commit).await,
            }
        } else {
            self.store
                .finish(r, &params_digest, &response, now, deadline)
                .await
        };
        if matches!(finished, Err(FinishError::CommitUnknown))
            && let Ok(Some((response, _))) =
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
    ) -> Result<bool, FinishError> {
        let legacy_delivery = tokio::time::timeout_at(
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
        crate::read::check_deadline(deadline).map_err(FinishError::NotIssued)?;
        Ok(legacy_delivery)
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
            // Without a fixed list, `check_live_node` has matched the Node already,
            // and the node itself refuses a request for another Node.
            || (!self.config.nodes.is_empty()
                && request
                    .target
                    .node_id
                    .as_ref()
                    .is_some_and(|id| id != &route.node_id))
        {
            return Err(FinishError::NotIssued(E::AdmTargetNotFound));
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
                Outcome::MarketCancelPreview(receipt) => {
                    return self
                        .market_preview_response(request, *receipt)
                        .map_err(Into::into);
                }
                Outcome::KickPreview {
                    generation,
                    preview,
                } => return self.kick_preview_response(request, generation, preview),
                Outcome::NotIssued(code) => return Err(FinishError::NotIssued(code)),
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
        let metadata = oteryn_admin_contracts::adm_g10::result_metadata(&receipt.result)
            .map(|(event, revision)| (event.to_owned(), revision.to_owned()));
        let result = (!request.dry_run
            || op.is_item_correction()
            || matches!(
                op,
                Operation::WorldEventControl | Operation::WorldMaintenanceControl
            ))
        .then(|| receipt.result.into());
        let mut response = self.response(request, Ok(result))?;
        response.request_id = receipt.request_id;
        response.game_ledger_id = Some(receipt.ledger_id);
        response.completed_at = Some(receipt.completed_at);
        if let Some(preview) = receipt.preview {
            if matches!(
                op,
                Operation::NodeDrain | Operation::PlayerKick | Operation::WorldStateSet
            ) {
                // Receipts retained before preview_revision carried the observation
                // in the World admission effect.
                let revision = receipt
                    .preview_revision
                    .or_else(|| {
                        preview
                            .effects
                            .iter()
                            .find(|effect| match op {
                                Operation::NodeDrain | Operation::WorldStateSet => {
                                    effect.aggregate == "world_admission"
                                }
                                _ => effect.aggregate == "session_fence",
                            })
                            .map(|effect| {
                                effect.before_revision.clone().unwrap_or_else(|| "0".into())
                            })
                    })
                    .ok_or(E::AdmInternal)?;
                response.finish_preview(revision, preview)?;
            } else {
                response.dry_run_preview = Some(preview);
            }
        } else if let Some((event, revision)) = metadata {
            response.audit_event_ids.push(event);
            response.effective_revision = Some(revision);
        } else if op == Operation::WorldStateSet {
            response.effective_revision = Some(receipt.operation_id);
        }
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }

    pub async fn process(&mut self, request: &Request) -> Result<Response, E> {
        self.process_delivery(request, false)
            .await
            .map(|(response, _)| response)
    }

    async fn process_delivery(
        &mut self,
        request: &Request,
        fresh_channel_delivery: bool,
    ) -> Result<(Response, bool), E> {
        self.check_environment_trust()?;
        self.result_schema_revision()?;
        let mut evidence = DeliveryEvidence::BeforeNonce;
        let now = self.clock.now();
        let authenticated = verifier::authenticate(request, &self.policy, &self.operations(), now)
            .inspect_err(|code| {
                if *code == E::AdmBadSignature {
                    evidence = DeliveryEvidence::BadSignature;
                }
            });
        let outcome = match authenticated
            .and_then(|op| self.require_operation_version(op, request.operation_version))
        {
            Ok(op) => self.process_inner(request, op, now, &mut evidence).await,
            Err(code) => Err(code.into()),
        };
        match outcome {
            Ok(response) => Ok((response, evidence == DeliveryEvidence::LegacyJournal)),
            // Leave delivery unresolved unless durable evidence establishes the outcome.
            Err(
                FinishError::CharacterDisconnectPending
                | FinishError::CommitUnknown
                | FinishError::IssuedUnknown
                | FinishError::ReadFailed,
            ) => Err(E::AdmTargetUnavailable),
            Err(
                FinishError::Rejected(E::AdmAgentSuperseded)
                | FinishError::NotIssued(E::AdmAgentSuperseded),
            ) => Err(E::AdmAgentSuperseded),
            Err(failure @ (FinishError::Rejected(error) | FinishError::NotIssued(error))) => {
                let completed_at = self.clock_time()?;
                let has_delivery_id = verifier::is_canonical_v7(&request.request_id);
                // The poll's claim supplies freshness even before nonce admission.
                // An observed replay still needs its original outcome.
                let fresh_refusal = fresh_channel_delivery
                    && !matches!(
                        evidence,
                        DeliveryEvidence::Replay | DeliveryEvidence::EffectJournal
                    );
                let not_issued = matches!(failure, FinishError::NotIssued(_)).then_some(error);
                let fresh_not_issued =
                    evidence == DeliveryEvidence::LegacyJournal && not_issued.is_some();
                let mut publish_without_writer = fresh_not_issued
                    || ((fresh_refusal || evidence == DeliveryEvidence::BadSignature)
                        && verifier::is_canonical_v7(&request.admin_operation_id));
                if has_delivery_id && request.kind == Kind::Command {
                    match self.reconcile_local_effect(request, not_issued).await {
                        Ok(StoredEffect::Legacy(Some(binding))) => {
                            let receipt = tokio::time::timeout(
                                DATABASE_REPLY_BUDGET,
                                self.recover_receipt(request, &binding),
                            )
                            .await
                            .map_err(|_| E::AdmTargetUnavailable)
                            .and_then(|result| result);
                            match receipt {
                                Ok(Some(response)) => return Ok((response, true)),
                                Ok(None) => {}
                                Err(E::AdmTargetUnavailable) if fresh_not_issued => {}
                                Err(error) => return Err(error),
                            }
                            // An already journaled envelope needs its original outcome
                            // unless this invocation admitted its nonce and refused it.
                            if !matches!(
                                evidence,
                                DeliveryEvidence::NonceAdmitted | DeliveryEvidence::LegacyJournal
                            ) || matches!(failure, FinishError::Rejected(E::AdmExpired))
                            {
                                return Err(E::AdmTargetUnavailable);
                            }
                            publish_without_writer = true;
                        }
                        Ok(StoredEffect::Legacy(None) | StoredEffect::NoAttempt) => {}
                        Err(E::AdmTargetUnavailable) if publish_without_writer => {}
                        Err(error) => return Err(error),
                        Ok(StoredEffect::Unknown) => return Err(E::AdmTargetUnavailable),
                        Ok(StoredEffect::Evidence(proof)) => {
                            return self
                                .proof_response(request, &proof)
                                .map(|response| (response, false));
                        }
                    }
                }
                let mut response = self.response_at(request, Err(error), completed_at)?;
                // A failure is audited without retaining an idempotent result.
                // If the DB itself is unavailable, report no ledger id rather than
                // claiming an audit row that could not be persisted.
                let params_digest = digest(&request.params).unwrap_or_default();
                if !has_delivery_id
                    || !matches!(
                        tokio::time::timeout(
                            DATABASE_REPLY_BUDGET,
                            self.store.audit(
                                request,
                                &params_digest,
                                &response,
                                completed_at.unix_timestamp()
                            ),
                        )
                        .await,
                        Ok(Ok(()))
                    )
                {
                    response.game_ledger_id = None;
                }
                response.signature =
                    sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                Ok((response, publish_without_writer))
            }
        }
    }

    fn executor_versions(&self, operation: &str) -> &'static [u32] {
        match Operation::parse(operation) {
            Some(Operation::PlayerKick) => &[2],
            Some(Operation::AdminLedgerQuery) => &[1, 2],
            Some(Operation::AnalyticsQuery)
                if crate::read::activity::query_registration().is_some() =>
            {
                &[1, 2]
            }
            Some(Operation::PlayerInventoryGet)
                if self.config.environment_trust.is_some()
                    && self.config.node_admin.as_ref().is_some_and(|route| {
                        [COMPENSATE_OPERATION, CONFISCATE_OPERATION]
                            .iter()
                            .any(|operation| {
                                self.policy
                                    .operations
                                    .get(*operation)
                                    .is_some_and(|policy| policy.worlds.contains(&route.world_id))
                            })
                    }) =>
            {
                &[1, 2]
            }
            _ => &[1],
        }
    }

    fn operation_pairs(&self) -> impl Iterator<Item = OperationVersion> {
        self.operations().into_iter().flat_map(|operation| {
            self.executor_versions(&operation)
                .iter()
                .map(move |&version| OperationVersion {
                    operation: operation.clone(),
                    version,
                })
        })
    }

    fn legacy_pair(pair: &OperationVersion) -> bool {
        match Operation::parse(&pair.operation) {
            Some(Operation::AdminLedgerQuery | Operation::PlayerInventoryGet) => pair.version == 1,
            Some(
                Operation::CharacterItemCompensate
                | Operation::CharacterItemConfiscate
                | Operation::CharacterTransferPlacement
                | Operation::PlayerGmGrant
                | Operation::PlayerStatsSet
                | Operation::DbMigrationsApply,
            ) => false,
            Some(_) => true,
            None => false,
        }
    }

    fn require_operation_version(&self, op: Operation, version: u32) -> Result<Operation, E> {
        if op.is_staff_write() && self.result_schema_revision()? != ResultSchemaRevision::V2 {
            return Err(E::AdmUnknownOperation);
        }
        if op == Operation::AdminLedgerQuery
            && version == 2
            && self.result_schema_revision()? != ResultSchemaRevision::V2
        {
            return Err(E::AdmUnknownOperation);
        }
        match &self.negotiated {
            Some(versions) if versions.allows_operation(op.name(), version) => Ok(op),
            None if self
                .operation_pairs()
                .filter(Self::legacy_pair)
                .any(|pair| pair.operation == op.name() && pair.version == version) =>
            {
                Ok(op)
            }
            None if op == Operation::PlayerKick => Err(E::AdmPreconditionFailed),
            _ => Err(E::AdmUnknownOperation),
        }
    }

    pub async fn deliver(&mut self, batch: Value) -> Result<(), E> {
        for value in Self::batch_entries(batch)? {
            let request = serde_json::from_value(value).map_err(|_| E::AdmInvalidParams)?;
            self.deliver_request(request, None).await?;
        }
        Ok(())
    }

    fn batch_entries(batch: Value) -> Result<Vec<Value>, E> {
        let Value::Array(requests) = batch else {
            return Err(E::AdmInvalidParams);
        };
        if requests.len() > 32 {
            return Err(E::AdmLimitExceeded);
        }
        Ok(requests)
    }

    async fn deliver_request(
        &mut self,
        request: Request,
        channel_retry: Option<&mpsc::Sender<ResultRetry>>,
    ) -> Result<(), E> {
        let (response, publish_without_writer) = match self
            .process_delivery(&request, channel_retry.is_some())
            .await
        {
            Ok(result) => result,
            Err(E::AdmTargetUnavailable) => return Ok(()),
            Err(error) => return Err(error),
        };
        if request.kind == Kind::Query
            && response
                .error
                .as_ref()
                .is_some_and(|error| error.code == E::AdmReplay)
        {
            // Reconciliation owns recovery of the original query result.
            return Ok(());
        }
        if incident::is_page(&request) && response.status == Status::Succeeded {
            let body = serde_json::to_value(response).map_err(|_| E::AdmInternal)?;
            return self.incident_publish_page(&request, body).await;
        }
        if let Ok(body) = self.wire(&request, response).await
            && let Some(body) = self.publish(&request, body, publish_without_writer).await
            && let Some(retry) = channel_retry
        {
            retry
                .send((request, body, publish_without_writer))
                .await
                .map_err(|_| E::AdmTargetUnavailable)?;
        }
        Ok(())
    }

    fn is_strict_adm4_delivery(&self, request: &Request, op: Option<Operation>) -> bool {
        self.config.environment_trust.is_some()
            && request.kind == Kind::Command
            && op.is_some_and(retains_adm4_result)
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
        if self.is_strict_adm4_delivery(request, op) {
            if response.admin_operation_id != request.admin_operation_id {
                return Err(E::AdmInternal);
            }
            if response.request_id != request.request_id {
                // The retained signature and ledger belong to the original
                // delivery. This delivery has its own terminal refusal.
                let completed_at = self.clock_time()?;
                let expires_at = OffsetDateTime::parse(&request.expires_at, &Rfc3339)
                    .map_err(|_| E::AdmExpired)?;
                let code = if completed_at >= expires_at {
                    E::AdmExpired
                } else {
                    E::AdmIdempotencyConflict
                };
                let mut refusal = self.response_at(request, Err(code), completed_at)?;
                refusal.game_ledger_id = None;
                refusal.signature =
                    sign(&refusal, &self.signing_key).map_err(|_| E::AdmInternal)?;
                let body = serde_json::to_value(refusal).map_err(|_| E::AdmInternal)?;
                return self
                    .result_schema_revision()?
                    .encode(body, &self.signing_key)
                    .map_err(|_| E::AdmInvalidParams);
            }
        }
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
        let revision = self.result_schema_revision()?;
        if ResultSchemaRevision::from_envelope(&body).map_err(|_| E::AdmInvalidParams)?
            == ResultSchemaRevision::V2
        {
            revision
                .decode(body.clone(), &self.signing_key.verifying_key())
                .map_err(|_| E::AdmInvalidParams)?;
            return Ok(body);
        }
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
            && delivery_ids_match(request, body)
            && staff::receipt_time(request, revision, body).is_some_and(|time| trust.contains(time))
            && body["signature"]
                .as_str()
                .is_some_and(|sig| verify_signature(body, sig, &trust.public_key).is_ok())
    }

    async fn save_delivery(&mut self, request: &Request, body: &Value) -> Result<DeliverySave, E> {
        tokio::time::timeout(
            DATABASE_REPLY_BUDGET,
            self.store.save_delivery(
                &self.config.agent_id,
                self.config.owner_epoch,
                request,
                body,
            ),
        )
        .await
        .map_err(|_| E::AdmTargetUnavailable)?
    }

    pub(crate) async fn publish(
        &mut self,
        request: &Request,
        body: Value,
        publish_without_writer: bool,
    ) -> Option<Value> {
        if self.config.environment_trust.is_some() && !delivery_ids_match(request, &body) {
            return None;
        }
        let has_delivery_id = verifier::is_canonical_v7(&request.request_id);
        if has_delivery_id && request.kind == Kind::Command && !publish_without_writer {
            return self.publish_attempt(request, body).await;
        }
        let bound_fallback = publish_without_writer
            && body["agent_id"] == self.config.agent_id
            && delivery_ids_match(request, &body);
        let completed_preview =
            request.kind == Kind::Command && request.dry_run && body["dry_run_preview"].is_object();
        let completed_query = request.kind == Kind::Query && body["status"] == "succeeded";
        let (mut stored, durable, retry_save) = if has_delivery_id {
            match self.save_delivery(request, &body).await {
                Ok(DeliverySave::Exact(stored)) => (stored, true, false),
                Ok(DeliverySave::Absent) if !completed_preview => (body, false, false),
                Err(error) if completed_preview || completed_query => {
                    // Confirm the original open delivery if only its body write failed.
                    match tokio::time::timeout(
                        DATABASE_REPLY_BUDGET,
                        self.store.bound_delivery_body(
                            &self.config.agent_id,
                            self.config.owner_epoch,
                            request,
                            &body,
                        ),
                    )
                    .await
                    {
                        Ok(Ok(Some(stored)))
                            if !completed_query || delivery_ids_match(request, &stored) =>
                        {
                            (stored, false, true)
                        }
                        Err(_) | Ok(Err(E::AdmTargetUnavailable))
                            if bound_fallback && error == E::AdmTargetUnavailable =>
                        {
                            (body, false, false)
                        }
                        _ => return None,
                    }
                }
                Err(E::AdmTargetUnavailable) if bound_fallback => (body, false, false),
                Err(E::AdmBusy) if bound_fallback => return Some(body),
                Ok(
                    DeliverySave::Absent
                    | DeliverySave::Occupied
                    | DeliverySave::Closed
                    | DeliverySave::Pending,
                )
                | Err(_) => return None,
            }
        } else {
            // Invalid delivery IDs cannot address the journal.
            (body, false, false)
        };
        if !self.result_can_be_published(request, &stored) {
            return None;
        }
        // A same-epoch legacy replacement may have rotated the signing key.
        // Negotiated and environment-bound envelopes keep their verified signature.
        if self.config.environment_trust.is_none()
            && matches!(
                ResultSchemaRevision::from_envelope(&stored),
                Ok(ResultSchemaRevision::V1)
            )
        {
            let signature = sign(&stored, &self.signing_key).ok()?;
            stored
                .as_object_mut()?
                .insert("signature".into(), json!(signature));
        }
        let bound_fallback = bound_fallback
            && stored["agent_id"] == self.config.agent_id
            && delivery_ids_match(request, &stored);
        let needs_retry = has_delivery_id && bound_fallback && !durable;
        if has_delivery_id && request.kind == Kind::Command {
            match tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                self.store.can_publish_attempt(
                    request,
                    &self.config.agent_id,
                    self.config.owner_epoch,
                ),
            )
            .await
            {
                Ok(Ok(true)) => {}
                Err(_) | Ok(Err(E::AdmTargetUnavailable)) if bound_fallback => {}
                Ok(Err(E::AdmBusy)) if needs_retry => return Some(stored),
                _ => return None,
            }
        }
        let retry = (needs_retry || retry_save).then(|| stored.clone());
        let outcome = self.transport.post("results", stored).await;
        let close = match outcome {
            Ok(ack) => ack == json!({"status":"recorded"}),
            Err(E::AdmAgentSuperseded) => true,
            Err(_) => false,
        };
        if has_delivery_id && close {
            let _ = tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                self.store
                    .close_delivery(&self.config.agent_id, self.config.owner_epoch, request),
            )
            .await;
        } else if retry_save
            && let Some(body) = &retry
            && matches!(
                self.save_delivery(request, body).await,
                Ok(DeliverySave::Exact(_))
            )
        {
            // Hand an unacknowledged result to durable reconciliation if the writer recovered.
            return None;
        }
        if close { None } else { retry }
    }

    async fn publish_attempt(&mut self, request: &Request, body: Value) -> Option<Value> {
        if !self.result_can_be_published(request, &body) {
            return None;
        }
        let expiry = crate::policy::timestamp(&request.expires_at)?
            .saturating_add(crate::store::JOURNAL_LATE_GRACE_SECONDS);
        let now = self.clock.now();
        if now >= expiry {
            return None;
        }
        let key = (
            expiry,
            self.config.agent_id.clone(),
            self.config.owner_epoch,
            digest(request).ok()?,
        );
        let entry = {
            let mut entries = self.attempt_publications.lock().ok()?;
            entries.retain(|key, _| key.0 > now);
            Arc::clone(entries.entry(key).or_default())
        };
        // The worker and reconciliation clones can compete for the same
        // delivery. Serialize only that delivery, including its Platform ACK.
        let mut state = entry.lock().await;
        if state.retired {
            return None;
        }

        let owner = tokio::time::timeout(
            DATABASE_REPLY_BUDGET,
            self.store
                .can_publish_attempt(request, &self.config.agent_id, self.config.owner_epoch),
        )
        .await;
        let (stored, confirmed_online) = match owner {
            Ok(Ok(true)) => match self.save_delivery(request, &body).await {
                Ok(DeliverySave::Exact(stored)) => (stored, true),
                Ok(DeliverySave::Absent)
                    if matches!(body["status"].as_str(), Some("rejected" | "expired")) =>
                {
                    (body, false)
                }
                Ok(DeliverySave::Occupied | DeliverySave::Closed | DeliverySave::Pending) => {
                    state.confirmed_body = None;
                    return None;
                }
                _ => return None,
            },
            Err(_) | Ok(Err(E::AdmTargetUnavailable)) => {
                // Consume one previously confirmed exact binding. A new
                // fallback requires another positive current-owner check.
                (state.confirmed_body.take()?, false)
            }
            Ok(Ok(false)) => {
                if state.confirmed_body.is_some() {
                    state.retire();
                }
                return None;
            }
            Ok(Err(_)) => return None,
        };
        if !delivery_ids_match(request, &stored)
            || stored["agent_id"] != self.config.agent_id
            || !self.result_can_be_published(request, &stored)
        {
            state.confirmed_body = None;
            return None;
        }
        if confirmed_online {
            state.confirmed_body = Some(stored.clone());
        }
        match self.transport.post("results", stored).await {
            Ok(ack) if ack == json!({"status":"recorded"}) => {
                state.retire();
                let _ = tokio::time::timeout(
                    DATABASE_REPLY_BUDGET,
                    self.store.close_delivery(
                        &self.config.agent_id,
                        self.config.owner_epoch,
                        request,
                    ),
                )
                .await;
                None
            }
            Err(E::AdmAgentSuperseded) => {
                state.retire();
                // Keep the unacknowledged journal available for reconciliation.
                // The Platform's fence does not prove that the effect failed.
                let _ = self.reconcile_local_effect(request, None).await;
                None
            }
            _ => state.confirmed_body.clone(),
        }
    }

    pub(crate) async fn reconcile(&mut self) -> Result<(), E> {
        self.check_environment_trust()?;
        let epoch = i64::try_from(self.config.owner_epoch).map_err(|_| E::AdmInvalidParams)?;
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
            if incident::is_page(&pending.request)
                && !pending.body.as_ref().is_some_and(|body| {
                    matches!(body["status"].as_str(), Some("rejected" | "expired"))
                })
            {
                self.incident_reconcile(pending).await?;
                continue;
            }
            let request = pending.request;
            let (body, legacy_delivery) = if let Some(body) = pending.body.filter(|body| {
                !self.is_strict_adm4_delivery(&request, Operation::parse(&request.operation))
                    || delivery_ids_match(&request, body)
            }) {
                let legacy = request.kind == Kind::Command
                    && matches!(
                        self.reconcile_local_effect(&request, None).await,
                        Ok(StoredEffect::Legacy(Some(binding))) if binding == pending.binding
                    );
                (body, legacy)
            } else {
                let Ok(Some((response, legacy_delivery))) = tokio::time::timeout(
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
                (body, legacy_delivery)
            };
            let _ = self.publish(&request, body, legacy_delivery).await;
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
            (EffectLedgerStatus::Committed, Some(EffectLedgerReceipt::RevisionTwo(receipt))) => {
                receipt.response().map_err(|_| E::AdmTargetUnavailable)
            }
            (
                EffectLedgerStatus::Committed,
                Some(EffectLedgerReceipt::MarketCancelPreview(receipt)),
            ) => self.market_preview_response(request, (**receipt).clone()),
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

    async fn recover(&mut self, request: &Request, binding: &str) -> Option<(Response, bool)> {
        let legacy_delivery = if request.kind == Kind::Command {
            match self.reconcile_local_effect(request, None).await.ok()? {
                StoredEffect::Legacy(exact_binding) => exact_binding.as_deref() == Some(binding),
                StoredEffect::NoAttempt | StoredEffect::Unknown => return None,
                StoredEffect::Evidence(proof) => {
                    return self
                        .proof_response(request, &proof)
                        .ok()
                        .map(|response| (response, false));
                }
            }
        } else {
            false
        };

        self.recover_receipt(request, binding)
            .await
            .ok()
            .flatten()
            .map(|response| (response, legacy_delivery))
    }

    async fn recover_receipt(
        &mut self,
        request: &Request,
        binding: &str,
    ) -> Result<Option<Response>, E> {
        let Some(op) = Operation::parse(&request.operation) else {
            return Ok(None);
        };
        let kick_v2 = op == Operation::PlayerKick && request.operation_version == 2;
        if request.kind == Kind::Command
            && request.dry_run
            && (kick_v2 || op.is_sanction_write())
            // The store exposes its PostgreSQL writer pool for incident evidence.
            && let Some(pool) = self.store.incident_pool()
            && let Some(projection) = PostgresStore::rollback_preview(
                pool,
                &self.config.agent_id,
                self.config.owner_epoch,
                request,
                binding,
            )
            .await?
        {
            if kick_v2 {
                let evidence: RollbackKickPreview =
                    serde_json::from_value(projection).map_err(|_| E::AdmInternal)?;
                let mut response = self.response(request, Ok(None))?;
                response.game_ledger_id = None;
                response.completed_at = Some(evidence.completed_at);
                response.finish_preview(evidence.effective_revision, evidence.preview)?;
                response.signature =
                    sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
                return Ok(Some(response));
            }
            if !delivery_ids_match(request, &projection)
                || projection["agent_id"] != self.config.agent_id
            {
                return Err(E::AdmInternal);
            }
            return serde_json::from_value(projection)
                .map(Some)
                .map_err(|_| E::AdmInternal);
        }
        if op == Operation::CharacterSessionDisconnect && request.dry_run {
            let Some(evidence) = self
                .store
                .disconnect_preview(
                    &self.config.agent_id,
                    self.config.owner_epoch,
                    request,
                    binding,
                )
                .await?
            else {
                return Ok(None);
            };
            let mut response = self.response(request, Ok(None))?;
            response.game_ledger_id = None;
            response.completed_at = Some(evidence.completed_at);
            response.dry_run_preview = Some(evidence.preview);
            response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
            return Ok(Some(response));
        }
        if ACTIVE_NODE_OPERATIONS.contains(&op) {
            let Some(receipt) = self.store.node_receipt(request, binding).await? else {
                return Ok(None);
            };
            if receipt.request_id != request.request_id
                || receipt.operation_id != request.admin_operation_id
                || receipt.result.operation() != op
                || receipt.preview.is_some() != request.dry_run
            {
                return Ok(None);
            }
            return self
                .node_response(op, request, receipt)
                .map(Some)
                .map_err(|_| E::AdmTargetUnavailable);
        }
        let Some((recorded_binding, response)) =
            self.store.lookup(&request.admin_operation_id).await?
        else {
            return Ok(None);
        };
        Ok((recorded_binding == binding
            && response.admin_operation_id == request.admin_operation_id
            && (response.request_id == request.request_id
                || self.is_strict_adm4_delivery(request, Some(op))))
        .then_some(response))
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
        let presence = self.store.clone();
        let config = self.config.clone();
        let catalog_digest = crate::read::activity::catalog_digest()?;
        let heartbeat = async move {
            let mut interval = tokio::time::interval(Duration::from_secs(10));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let time = OffsetDateTime::from_unix_timestamp(clock.now())
                    .map_err(|_| E::AdmInternal)?
                    .format(&Rfc3339)
                    .map_err(|_| E::AdmInternal)?;
                match transport
                    .post(
                        "heartbeat",
                        json!({"agent_id":agent_id,"owner_epoch":owner_epoch,"clock":time}),
                    )
                    .await
                {
                    Ok(_) => {
                        // A slow database must not delay the next heartbeat.
                        let _ = tokio::time::timeout(
                            crate::store::DATABASE_REPLY_BUDGET,
                            presence.record_presence(&config, &catalog_digest),
                        )
                        .await;
                    }
                    Err(E::AdmTargetUnavailable | E::AdmBusy) => {}
                    Err(error) => return Err(error),
                }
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
        // Bound both the input channel and the round-robin queue. Saturation
        // backpressures the worker while the retry loop and heartbeat stay live.
        let (retry_tx, mut retry_rx) = mpsc::channel(RESULT_RETRY_CAPACITY);
        let mut publisher = self.clone();
        let retry_results = async move {
            let mut pending = VecDeque::<ResultRetry>::new();
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    Some(result) = retry_rx.recv(), if pending.len() < RESULT_RETRY_CAPACITY => {
                        pending.push_back(result);
                    }
                    _ = interval.tick() => {
                        if let Some((request, body, legacy)) = pending.pop_front()
                            && let Some(body) = publisher.publish(&request, body, legacy).await
                        {
                            pending.push_back((request, body, legacy));
                        }
                    }
                }
            }
        };
        let mut migrations = self.clone();
        let (migration_queue, mut pending_migrations) = mpsc::channel::<Request>(32);
        let migration_retry = retry_tx.clone();
        let migration_worker = async {
            while let Some(request) = pending_migrations.recv().await {
                migrations
                    .deliver_request(request, Some(&migration_retry))
                    .await?;
            }
            Ok(())
        };
        let worker = async {
            loop {
                self.check_environment_trust()?;
                let body = json!({"agent_id":self.config.agent_id,"owner_epoch":self.config.owner_epoch,"wait_seconds":25,"limit":32});
                match self.transport.post("channel", body).await {
                    Ok(batch) => {
                        for value in Self::batch_entries(batch)? {
                            let request: Request =
                                serde_json::from_value(value).map_err(|_| E::AdmInvalidParams)?;
                            if request.operation == Operation::DbMigrationsApply.name()
                                && self.config.adm_g18_migrations.is_some()
                            {
                                // A full queue leaves the delivery unacknowledged with Platform.
                                let _ = migration_queue.try_send(request);
                            } else {
                                self.deliver_request(request, Some(&retry_tx)).await?;
                            }
                        }
                    }
                    Err(E::AdmTargetUnavailable | E::AdmBusy) => {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        tokio::select! {
            result = worker => result,
            result = heartbeat => result,
            result = reconciliation => result,
            result = retry_results => result,
            result = migration_worker => result,
        }
    }
}

fn retains_adm4_result(op: Operation) -> bool {
    matches!(op, Operation::DbMigrationsApply | Operation::OpsAlertsAck) || op.is_sanction_write()
}

fn delivery_ids_match(request: &Request, body: &Value) -> bool {
    body["request_id"] == request.request_id
        && body["admin_operation_id"] == request.admin_operation_id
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
