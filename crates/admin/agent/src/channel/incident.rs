//! Restricted incident evidence: the case receipt timeline and the activity list. Every disclosure passes the same Game-owned
//! case fence, including recovery from a lost commit or HTTP acknowledgement.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Postgres, Transaction, types::Json};
use tokio::time::Instant;
use uuid::Uuid;

pub(super) const OPS: [Operation; 2] = [
    Operation::IncidentEvidenceActivityList,
    Operation::IncidentEvidenceTimelineList,
];
const FAMILY: &str = "case_linked_game_receipt";
const RETENTION: i64 = 30 * 86_400;
const WINDOW: i64 = 7 * 86_400;
const RESTRICTED_FIELDS: &[&str] = &["source_event_ref", "evidence_ref"];

pub(super) fn is_page(request: &Request) -> bool {
    OPS.iter().any(|op| op.name() == request.operation)
}

struct Query {
    op: Operation,
    families: Vec<&'static str>,
    scope: Uuid,
    case: Uuid,
    world: Uuid,
    character: Uuid,
    from: i64,
    through: i64,
    expires: i64,
    // Preserve typed params for both the result and the cursor binding.
    params: IncidentTimelineParams,
}

fn canonical_uuid(text: &str) -> Result<Uuid, E> {
    Uuid::parse_str(text)
        .ok()
        .filter(|id| !id.is_nil() && id.to_string() == text)
        .ok_or(E::AdmInvalidParams)
}

fn utc_second(text: &str) -> Result<i64, E> {
    let seconds = crate::policy::timestamp(text).ok_or(E::AdmInvalidParams)?;
    if time_text(seconds)? != text {
        return Err(E::AdmInvalidParams);
    }
    Ok(seconds)
}

fn time_text(seconds: i64) -> Result<String, E> {
    OffsetDateTime::from_unix_timestamp(seconds)
        .map_err(|_| E::AdmInvalidParams)?
        .format(&Rfc3339)
        .map_err(|_| E::AdmInvalidParams)
}

impl Query {
    fn parse(request: &Request) -> Result<Self, E> {
        let op = Operation::parse(&request.operation)
            .filter(|op| OPS.contains(op))
            .ok_or(E::AdmUnknownOperation)?;
        if request.dry_run || !request.approvals.is_empty() {
            return Err(E::AdmPreconditionFailed);
        }
        if request.risk_class != RiskClass::R1 {
            return Err(E::AdmRiskClassMismatch);
        }
        let params: IncidentTimelineParams =
            serde_json::from_value(request.params.clone()).map_err(|_| E::AdmInvalidParams)?;
        if request.target.world_id.as_deref() != Some(params.world_id.as_str())
            || request.target.node_id.is_some()
            || request.target.character_id.is_some()
            || request.target.account_ref.is_some()
            || request.actor.admin_id.is_empty()
            || request.actor.admin_id.len() > 128
            || !(1..=100).contains(&params.page_size)
            || params.event_families.is_empty()
            || params.event_families.len() > 3
        {
            return Err(E::AdmInvalidParams);
        }
        let families = families(op, &params.event_families).ok_or(E::EventFamilyDenied)?;
        let from = utc_second(&params.from)?;
        let through = utc_second(&params.through)?;
        if from >= through || through - from > WINDOW {
            return Err(E::WindowOutsideRetention);
        }
        let subject = canonical_uuid(&params.subject_id)?;
        if params.subject_type != IncidentSubject::Character {
            return Err(E::CaseScopeRequired);
        }
        Ok(Self {
            op,
            families,
            scope: canonical_uuid(&params.retention_scope_ref)?,
            case: canonical_uuid(&params.case_id)?,
            world: canonical_uuid(&params.world_id)?,
            character: subject,
            from,
            through,
            expires: crate::policy::timestamp(&request.expires_at).ok_or(E::AdmExpired)?,
            params,
        })
    }

    fn check_window(&self, now: i64, retention: i64) -> Result<(), E> {
        if self.expires <= now {
            return Err(E::AdmExpired);
        }
        if self.from <= now - retention || self.through >= now {
            return Err(E::WindowOutsideRetention);
        }
        Ok(())
    }
}

/// The requested families in one fixed order. `None` for a repeated or foreign family.
fn families(op: Operation, requested: &[IncidentEventFamily]) -> Option<Vec<&'static str>> {
    let mut families = requested
        .iter()
        .map(|family| match (op, family) {
            (
                Operation::IncidentEvidenceTimelineList,
                IncidentEventFamily::CaseLinkedGameReceipt,
            ) => Some(FAMILY),
            (Operation::IncidentEvidenceActivityList, IncidentEventFamily::SanctionTransition) => {
                Some("sanction_transition")
            }
            (Operation::IncidentEvidenceActivityList, IncidentEventFamily::SessionTransition) => {
                Some("session_transition")
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    families.sort_unstable();
    families.dedup();
    (families.len() == requested.len()).then_some(families)
}

#[derive(sqlx::FromRow)]
struct Scope {
    evidence_epoch: Uuid,
    source_revision: i64,
    policy_revision: Uuid,
    grant_revision: Uuid,
    restricted_allowed: bool,
    covered_from_seconds: i64,
    #[sqlx(skip)]
    retention: i64,
    #[sqlx(skip)]
    gap: bool,
}

/// The activity policy of a scope. It replaces the values of the receipt timeline.
#[derive(sqlx::FromRow)]
struct ActivityPolicy {
    families: Vec<String>,
    source_revision: i64,
    policy_revision: Uuid,
    covered_from_seconds: i64,
    retention_seconds: i64,
    gap: bool,
}

async fn lock_scope(tx: &mut PgConnection, q: &Query, actor: &str) -> Result<Scope, FinishError> {
    let mut scope: Scope =
        sqlx::query_as("SELECT * FROM incident_evidence_lock_scope($1,$2,$3,$4,$5)")
            .bind(q.scope)
            .bind(q.case)
            .bind(q.world)
            .bind(q.character)
            .bind(actor)
            .fetch_optional(&mut *tx)
            .await
            .map_err(read_error)?
            .ok_or(E::CaseScopeRequired)?;
    if q.op == Operation::IncidentEvidenceTimelineList {
        scope.retention = RETENTION;
        return Ok(scope);
    }
    let policy: ActivityPolicy =
        sqlx::query_as("SELECT * FROM incident_activity_lock_policy($1,$2,$3,$4)")
            .bind(q.scope)
            .bind(&q.families)
            .bind(q.from)
            .bind(q.through)
            .fetch_optional(tx)
            .await
            .map_err(read_error)?
            .ok_or(E::EventFamilyDenied)?;
    if !q
        .families
        .iter()
        .all(|family| policy.families.iter().any(|allowed| allowed == family))
    {
        return Err(E::EventFamilyDenied.into());
    }
    scope.source_revision = policy.source_revision;
    scope.policy_revision = policy.policy_revision;
    scope.covered_from_seconds = policy.covered_from_seconds;
    scope.retention = policy.retention_seconds;
    scope.gap = policy.gap;
    Ok(scope)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    binding: String,
    cut: String,
    after: String,
    signature: String,
}

fn open_cursor(token: &str, binding: &str, head: i64, key: &SigningKey) -> Result<(i64, i64), E> {
    if token.len() > 512 {
        return Err(E::CursorStale);
    }
    let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| E::CursorStale)?;
    let parsed = parse_json(&bytes).map_err(|_| E::CursorStale)?;
    let cursor: Cursor = serde_json::from_value(parsed).map_err(|_| E::CursorStale)?;
    verify_signature(&cursor, &cursor.signature, &key.verifying_key())
        .map_err(|_| E::CursorStale)?;
    let cut = cursor.cut.parse::<i64>().map_err(|_| E::CursorStale)?;
    let after = cursor.after.parse::<i64>().map_err(|_| E::CursorStale)?;
    if cursor.binding != binding || after <= 0 || after > cut || cut > head {
        return Err(E::CursorStale);
    }
    Ok((cut, after))
}

fn seal_cursor(binding: String, cut: i64, after: i64, key: &SigningKey) -> Result<String, E> {
    let mut cursor = Cursor {
        binding,
        cut: cut.to_string(),
        after: after.to_string(),
        signature: String::new(),
    };
    cursor.signature = sign(&cursor, key).map_err(|_| E::AdmInternal)?;
    Ok(URL_SAFE_NO_PAD.encode(canonical(&cursor).map_err(|_| E::AdmInternal)?))
}

fn intent(r: &Request) -> Result<String, E> {
    // ADM v1 has one Platform issuer. The logical operation ID is the shared
    // SQL claim key. Delivery timestamps, signer rotation and nonces may vary.
    digest(&(
        "incident-evidence-intent-v1",
        &r.contract,
        &r.operation,
        r.operation_version,
        r.kind,
        &r.actor.admin_id,
        &r.actor.permission,
        r.risk_class,
        &r.target,
        &r.params,
        &r.reason,
        r.dry_run,
    ))
    .map_err(|_| E::AdmInvalidParams)
}

fn read_error(error: sqlx::Error) -> FinishError {
    match error {
        sqlx::Error::Database(ref db) if matches!(db.code().as_deref(), Some("55P03")) => {
            E::AdmBusy.into()
        }
        sqlx::Error::Database(ref db) if crate::store::identity_conflict(db.as_ref()) => {
            E::AdmIdempotencyConflict.into()
        }
        _ => FinishError::ReadFailed,
    }
}

async fn db_now(tx: &mut PgConnection) -> Result<i64, FinishError> {
    sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(tx)
        .await
        .map_err(read_error)
}

async fn set_bounds(tx: &mut PgConnection) -> Result<(), FinishError> {
    sqlx::query(
        "SELECT set_config('search_path','pg_catalog,public',true),
                set_config('statement_timeout','5s',true),
                set_config('lock_timeout','100ms',true)",
    )
    .execute(tx)
    .await
    .map_err(read_error)?;
    Ok(())
}

enum PageWork {
    Execute,
    Recover,
}

struct Prepared {
    tx: Transaction<'static, Postgres>,
    response: Response,
    writes_receipt: bool,
}

impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    pub(super) async fn incident_execute(&mut self, r: &Request) -> Result<Response, FinishError> {
        let query = Query::parse(r)?;
        let deadline = Instant::now() + self.clock.until(query.expires);
        if !self.config.worlds.contains(&query.params.world_id) {
            return Err(E::AdmForbidden.into());
        }
        let binding = intent(r)?;
        self.journal(r, &binding, deadline).await?;
        self.incident_page(r, &query, &binding, deadline, PageWork::Execute)
            .await
    }

    async fn incident_page(
        &self,
        r: &Request,
        query: &Query,
        binding: &str,
        deadline: Instant,
        work: PageWork,
    ) -> Result<Response, FinishError> {
        let prepared = tokio::time::timeout_at(
            deadline.min(Instant::now() + DATABASE_REPLY_BUDGET),
            self.prepare_incident(r, query, binding, work),
        )
        .await
        .map_err(|_| {
            if Instant::now() >= deadline {
                E::AdmExpired.into()
            } else {
                FinishError::ReadFailed
            }
        })??;
        crate::read::check_deadline(deadline)?;
        // Database row locks held by prepare_incident preserve case assignment,
        // disclosure grant and scope through this final policy/time check.
        self.check_incident_authority(r)?;
        let outcome_unknown = if prepared.writes_receipt {
            FinishError::CommitUnknown
        } else {
            FinishError::ReadFailed
        };
        tokio::time::timeout(DATABASE_REPLY_BUDGET, prepared.tx.commit())
            .await
            .map_err(|_| outcome_unknown)?
            .map_err(|_| outcome_unknown)?;
        Ok(prepared.response)
    }

    fn check_incident_authority(&self, r: &Request) -> Result<(), E> {
        let now = self.clock.now();
        verifier::authenticate(r, &self.policy, &self.operations(), now)?;
        let op = Operation::parse(&r.operation).ok_or(E::AdmUnknownOperation)?;
        verifier::authorize(r, &self.policy, op, &Evidence::default(), now)?;
        if !self
            .config
            .worlds
            .iter()
            .any(|w| Some(w) == r.target.world_id.as_ref())
        {
            return Err(E::AdmForbidden);
        }
        Ok(())
    }

    async fn prepare_incident(
        &self,
        r: &Request,
        q: &Query,
        binding: &str,
        work: PageWork,
    ) -> Result<Prepared, FinishError> {
        let pool: &PgPool = self.store.incident_pool().ok_or(E::AdmTargetUnavailable)?;
        let mut tx = pool.begin().await.map_err(read_error)?;
        set_bounds(&mut tx).await?;
        // The same logical read serializes across agents before locking its scope.
        let locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_xact_lock(hashtextextended('incident-evidence:' || $1,0))",
        )
        .bind(&r.admin_operation_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(read_error)?;
        if !locked {
            return Err(E::AdmBusy.into());
        }
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT binding FROM admin_command_claims WHERE operation_id=$1::uuid",
        )
        .bind(&r.admin_operation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(read_error)?;
        if existing.as_deref().is_some_and(|prior| prior != binding) {
            return Err(E::AdmIdempotencyConflict.into());
        }
        if existing.is_none() && matches!(work, PageWork::Recover) {
            return Err(FinishError::ReadFailed);
        }
        let scope = lock_scope(&mut tx, q, &r.actor.admin_id).await?;
        let disclose = q.params.include_restricted;
        if disclose && !scope.restricted_allowed {
            return Err(E::AdmForbidden.into());
        }
        q.check_window(db_now(&mut tx).await?, scope.retention)?;
        if q.from < scope.covered_from_seconds || scope.gap {
            return Err(E::EvidenceCutIncomplete.into());
        }
        let access_revision = digest(&(
            scope.evidence_epoch.as_bytes(),
            scope.policy_revision.as_bytes(),
            scope.grant_revision.as_bytes(),
            disclose,
        ))
        .map_err(|_| E::AdmInternal)?;
        let cursor_binding = digest(&(
            "incident-evidence-cursor-v1",
            &r.actor.admin_id,
            &r.contract,
            &access_revision,
            q.scope.as_bytes(),
            q.world.as_bytes(),
            q.case.as_bytes(),
            q.character.as_bytes(),
            q.from,
            q.through,
            q.params.page_size,
            q.families.join(","),
        ))
        .map_err(|_| E::AdmInternal)?;
        let (cut, after) =
            q.params
                .cursor
                .as_deref()
                .map_or(Ok((scope.source_revision, 0)), |cursor| {
                    open_cursor(
                        cursor,
                        &cursor_binding,
                        scope.source_revision,
                        &self.signing_key,
                    )
                })?;
        if existing.is_some() {
            let retained: Option<(String, Json<Response>)> = sqlx::query_as(
                "SELECT access_revision,response FROM incident_evidence_page_receipts
                 WHERE operation_id=$1::uuid AND expires_at > clock_timestamp()",
            )
            .bind(&r.admin_operation_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(read_error)?;
            let (prior_access, Json(mut response)) = retained.ok_or(E::AdmExpired)?;
            if prior_access != access_revision {
                return Err(E::CaseScopeRequired.into());
            }
            if disclose {
                restore_disclosure(&mut tx, q, scope.evidence_epoch, &mut response).await?;
            }
            q.check_window(db_now(&mut tx).await?, scope.retention)?;
            return Ok(Prepared {
                tx,
                response,
                writes_receipt: false,
            });
        }
        let result = read_page(
            &mut tx,
            q,
            &scope,
            cut,
            after,
            cursor_binding,
            &self.signing_key,
        )
        .await?;
        let mut response = self.response(r, Ok(Some(result)))?;
        let audit_id = response.game_ledger_id.clone().ok_or(E::AdmInternal)?;
        response.audit_event_ids.push(audit_id);
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        write_receipt(&mut tx, r, q, binding, &access_revision, &scope, &response).await?;
        q.check_window(db_now(&mut tx).await?, scope.retention)?;
        Ok(Prepared {
            tx,
            response,
            writes_receipt: true,
        })
    }

    pub(super) async fn incident_publish_page(
        &mut self,
        request: &Request,
        body: Value,
    ) -> Result<(), E> {
        // A queued ADM delivery contains only the signed request and its binding.
        // Never copy a private response into the generic outbox body.
        let body = self
            .result_schema_revision()?
            .encode(body, &self.signing_key)
            .map_err(|_| E::AdmInvalidParams)?;
        if !self.result_can_be_published(request, &body) {
            return Ok(());
        }
        if let Some(pool) = self.store.incident_pool()
            && verifier::is_canonical_v7(&request.request_id)
        {
            let epoch = i64::try_from(self.config.owner_epoch).map_err(|_| E::AdmInvalidParams)?;
            let available = tokio::time::timeout(
                DATABASE_REPLY_BUDGET,
                sqlx::query_scalar::<_, bool>(
                    "SELECT NOT EXISTS(SELECT 1 FROM admin_result_delivery
                     WHERE agent_id=$1 AND request_id=$2::uuid
                       AND (owner_epoch<>$3 OR request IS DISTINCT FROM $4 OR retry_at='infinity'))",
                )
                .bind(&self.config.agent_id)
                .bind(&request.request_id)
                .bind(epoch)
                .bind(Json(request))
                .fetch_one(pool),
            )
            .await;
            if !matches!(available, Ok(Ok(true))) {
                return Ok(());
            }
        }
        match self.transport.post("results", body).await {
            Ok(_) => self.incident_ack(request).await,
            Err(E::AdmAgentSuperseded) => return Err(E::AdmAgentSuperseded),
            Err(_) => {}
        }
        Ok(())
    }

    async fn incident_ack(&mut self, request: &Request) {
        let _ = tokio::time::timeout(
            DATABASE_REPLY_BUDGET,
            self.store
                .close_delivery(&self.config.agent_id, self.config.owner_epoch, request),
        )
        .await;
    }

    pub(super) async fn incident_reconcile(
        &mut self,
        pending: crate::store::PendingResult,
    ) -> Result<(), E> {
        let r = &pending.request;
        if self.check_incident_authority(r).is_err() {
            self.incident_ack(r).await;
            return Ok(());
        }
        let Ok(query) = Query::parse(r) else {
            self.incident_ack(r).await;
            return Ok(());
        };
        if intent(r)? != pending.binding {
            self.incident_ack(r).await;
            return Ok(());
        }
        let deadline = Instant::now() + self.clock.until(query.expires);
        match self
            .incident_page(r, &query, &pending.binding, deadline, PageWork::Recover)
            .await
        {
            Ok(response) => {
                let body = serde_json::to_value(response).map_err(|_| E::AdmInternal)?;
                self.incident_publish_page(r, body).await?;
            }
            Err(FinishError::Rejected(code)) if !code.retryable() => self.incident_ack(r).await,
            Err(_) => {}
        }
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct EventRow {
    event_id: Uuid,
    occurred_at: String,
    source_revision: i64,
    source_event_ref: Option<String>,
    evidence_ref: Option<String>,
    #[sqlx(default)]
    event: Option<Json<ActivityFacts>>,
}

#[derive(Deserialize)]
struct ActivityFacts {
    event_type: IncidentActivityFamily,
    transition: IncidentActivityTransition,
}

const RECEIPT_PAGE: &str = r#"SELECT event_id,
       to_char(occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS occurred_at,
       source_revision,
       CASE WHEN $7 THEN source_operation_id::text END AS source_event_ref,
       CASE WHEN $7 THEN source_ledger_id::text END AS evidence_ref
   FROM incident_evidence_events
   WHERE scope_ref=$1 AND source_revision > $2 AND source_revision <= $3
     AND occurred_at >= to_timestamp($4::double precision)
     AND occurred_at < to_timestamp($5::double precision)
     AND evidence_epoch=$8 AND 'case_linked_game_receipt'=ANY($9)
   ORDER BY source_revision LIMIT $6"#;

const ACTIVITY_PAGE: &str = r#"SELECT event_id,
       to_char(occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS occurred_at,
       source_revision,
       CASE WHEN $7 THEN source_event_ref::text END AS source_event_ref,
       CASE WHEN $7 THEN encode(source_digest,'hex') END AS evidence_ref,
       jsonb_build_object('event_type',family,'transition',jsonb_strip_nulls(jsonb_build_object(
           'kind',kind,'session_generation',session_generation::text,'sanction_kind',sanction_kind)))
           AS event
   FROM incident_activity_events
   WHERE scope_ref=$1 AND source_revision > $2 AND source_revision <= $3
     AND occurred_at >= to_timestamp($4::double precision)
     AND occurred_at < to_timestamp($5::double precision)
     AND evidence_epoch=$8 AND family=ANY($9)
   ORDER BY source_revision LIMIT $6"#;

async fn read_page(
    tx: &mut PgConnection,
    q: &Query,
    scope: &Scope,
    cut: i64,
    after: i64,
    binding: String,
    key: &SigningKey,
) -> Result<OperationResult, FinishError> {
    let receipts = q.op == Operation::IncidentEvidenceTimelineList;
    let mut rows: Vec<EventRow> = sqlx::query_as(if receipts {
        RECEIPT_PAGE
    } else {
        ACTIVITY_PAGE
    })
    .bind(q.scope)
    .bind(after)
    .bind(cut)
    .bind(q.from as f64)
    .bind(q.through as f64)
    .bind(i64::from(q.params.page_size) + 1)
    .bind(q.params.include_restricted)
    .bind(scope.evidence_epoch)
    .bind(&q.families)
    .fetch_all(tx)
    .await
    .map_err(read_error)?;
    let next_cursor = if rows.len() > usize::from(q.params.page_size) {
        rows.pop();
        let last = rows.last().ok_or(E::AdmInternal)?;
        Some(seal_cursor(binding, cut, last.source_revision, key)?)
    } else {
        None
    };
    let watermark = IncidentWatermark {
        evidence_epoch: scope.evidence_epoch.to_string(),
        source_revision: cut.to_string(),
        covered_through: q.params.through.clone(),
    };
    let evidence_epoch = scope.evidence_epoch.to_string();
    if receipts {
        return Ok(OperationResult::IncidentEvidenceTimelineList(
            IncidentTimelinePage {
                events: rows
                    .into_iter()
                    .map(|row| {
                        let (redaction, restricted) =
                            disclosed(row.source_event_ref, row.evidence_ref);
                        IncidentEvidenceEvent {
                            event_id: row.event_id.to_string(),
                            event_type: IncidentEventFamily::CaseLinkedGameReceipt,
                            occurred_at: row.occurred_at,
                            redaction,
                            evidence_epoch: evidence_epoch.clone(),
                            source_revision: row.source_revision.to_string(),
                            restricted,
                        }
                    })
                    .collect(),
                watermark,
                cut_state: IncidentCutState::Complete,
                next_cursor,
            },
        ));
    }
    let events = rows
        .into_iter()
        .map(|row| {
            let Json(facts) = row.event.ok_or(E::AdmInternal)?;
            let (redaction, restricted) = disclosed(row.source_event_ref, row.evidence_ref);
            Ok(IncidentActivityEvent {
                event_id: row.event_id.to_string(),
                event_type: facts.event_type,
                transition: facts.transition,
                occurred_at: row.occurred_at,
                redaction,
                evidence_epoch: evidence_epoch.clone(),
                source_revision: row.source_revision.to_string(),
                restricted,
            })
        })
        .collect::<Result<_, E>>()?;
    Ok(OperationResult::IncidentEvidenceActivityList(
        IncidentActivityPage {
            events,
            watermark,
            cut_state: IncidentCutState::Complete,
            covered_from: time_text(scope.covered_from_seconds)?,
            next_cursor,
        },
    ))
}

fn disclosed(
    source: Option<String>,
    evidence: Option<String>,
) -> (IncidentRedaction, Option<IncidentRestrictedRefs>) {
    match source.zip(evidence) {
        Some((source_event_ref, evidence_ref)) => (
            IncidentRedaction::Revealed,
            Some(IncidentRestrictedRefs {
                source_event_ref,
                evidence_ref,
            }),
        ),
        None => (IncidentRedaction::Masked, None),
    }
}

/// The ID and the restricted references of every event of a page.
fn page_events(
    response: &mut Response,
) -> Result<Vec<(&str, &mut Option<IncidentRestrictedRefs>)>, E> {
    match &mut response.result {
        Some(OperationResult::IncidentEvidenceTimelineList(page)) => Ok(page
            .events
            .iter_mut()
            .map(|event| (event.event_id.as_str(), &mut event.restricted))
            .collect()),
        Some(OperationResult::IncidentEvidenceActivityList(page)) => Ok(page
            .events
            .iter_mut()
            .map(|event| (event.event_id.as_str(), &mut event.restricted))
            .collect()),
        _ => Err(E::AdmInternal),
    }
}

async fn write_receipt(
    tx: &mut PgConnection,
    r: &Request,
    q: &Query,
    binding: &str,
    access_revision: &str,
    scope: &Scope,
    response: &Response,
) -> Result<(), FinishError> {
    let mut retained = response.clone();
    let mut events = page_events(&mut retained)?;
    // The original signature covers the full result. Retention stores the signed envelope with
    // the restricted keys omitted, and recovery restores them only from the same immutable,
    // still-retained event rows.
    for (_, restricted) in &mut events {
        **restricted = None;
    }
    let returned = events.len();
    let audit_id = response.game_ledger_id.as_deref().ok_or(E::AdmInternal)?;
    let cursor_digest = q
        .params
        .cursor
        .as_ref()
        .map(digest)
        .transpose()
        .map_err(|_| E::AdmInternal)?;
    let revealed = if q.params.include_restricted && returned > 0 {
        RESTRICTED_FIELDS
    } else {
        &[]
    };
    // The shared trigger reserves both ADM identities. Its public-to-Game
    // claim carries only the request ID and the intent digest.
    let inserted = sqlx::query(
        "INSERT INTO admin_idempotency(admin_operation_id,params_digest,result)
         VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(&r.admin_operation_id)
    .bind(binding)
    .bind(Json(json!({"request_id":r.request_id})))
    .execute(&mut *tx)
    .await
    .map_err(read_error)?;
    if inserted.rows_affected() == 0 {
        return Err(E::AdmIdempotencyConflict.into());
    }
    sqlx::query(
        "INSERT INTO incident_evidence_read_audit(audit_id,operation_id,actor_id,world_id,case_id,character_id,
            scope_ref,window_from,window_through,event_families,returned_count,revealed_field_classes,
            policy_revision,cursor_digest)
         VALUES ($1::uuid,$2::uuid,$3,$4,$5,$6,$7,to_timestamp($8::double precision),
            to_timestamp($9::double precision),$10,$11,$12,$13,$14)",
    )
    .bind(audit_id)
    .bind(&r.admin_operation_id)
    .bind(&r.actor.admin_id)
    .bind(q.world)
    .bind(q.case)
    .bind(q.character)
    .bind(q.scope)
    .bind(q.from as f64)
    .bind(q.through as f64)
    .bind(&q.families)
    .bind(i32::try_from(returned).map_err(|_| E::AdmInternal)?)
    .bind(revealed)
    .bind(scope.policy_revision)
    .bind(cursor_digest)
    .execute(&mut *tx)
    .await
    .map_err(read_error)?;
    sqlx::query(
        "INSERT INTO incident_evidence_page_receipts(operation_id,access_revision,expires_at,response)
         VALUES ($1::uuid,$2,LEAST($3::text::timestamptz,to_timestamp($4::double precision)),$5)",
    )
    .bind(&r.admin_operation_id)
    .bind(access_revision)
    .bind(&r.expires_at)
    .bind((q.from + scope.retention) as f64)
    .bind(Json(retained))
    .execute(tx)
    .await
    .map_err(read_error)?;
    Ok(())
}

async fn restore_disclosure(
    tx: &mut PgConnection,
    q: &Query,
    evidence_epoch: Uuid,
    response: &mut Response,
) -> Result<(), FinishError> {
    let mut events = page_events(response)?;
    let ids = events
        .iter()
        .map(|(id, _)| canonical_uuid(id))
        .collect::<Result<Vec<_>, _>>()?;
    let rows: Vec<(String, String)> =
        sqlx::query_as(if q.op == Operation::IncidentEvidenceTimelineList {
            "SELECT e.source_operation_id::text, e.source_ledger_id::text
             FROM unnest($1::uuid[]) WITH ORDINALITY AS requested(id, position)
             JOIN incident_evidence_events e ON e.event_id=requested.id AND e.scope_ref=$2
               AND e.evidence_epoch=$3
             ORDER BY requested.position"
        } else {
            "SELECT e.source_event_ref::text, encode(e.source_digest,'hex')
             FROM unnest($1::uuid[]) WITH ORDINALITY AS requested(id, position)
             JOIN incident_activity_events e ON e.event_id=requested.id AND e.scope_ref=$2
               AND e.evidence_epoch=$3
             ORDER BY requested.position"
        })
        .bind(&ids)
        .bind(q.scope)
        .bind(evidence_epoch)
        .fetch_all(tx)
        .await
        .map_err(read_error)?;
    if rows.len() != events.len() {
        return Err(E::EvidenceCutIncomplete.into());
    }
    for ((_, restricted), (source_event_ref, evidence_ref)) in events.iter_mut().zip(rows) {
        **restricted = Some(IncidentRestrictedRefs {
            source_event_ref,
            evidence_ref,
        });
    }
    Ok(())
}
