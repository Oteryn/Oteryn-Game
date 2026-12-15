//! Staff effects, their ADM proofs, and the pending handoff to Platform.
use super::*;
use oteryn_admin_contracts::{
    Effect, EffectPreview, EffectPreviewImpact, Operation, OperationResult, PendingAccountResult,
    Preview, RiskClass, StaffEnforcement, StaffExpiry, StaffParams, StaffResult, StaffResultKind,
    is_legacy_account_enforcement, sign,
};
use oteryn_gameplay_durability::{
    admin_effects::{authorize_effect, store_effect_preview},
    durability::platform_streams::enforcement::staff::{
        StaffAction, StaffDecision, StaffDecisionError, StaffEffect, StaffEffectKind, decide,
        decide_legacy_account,
    },
};
use serde_json::Value;
use sqlx::types::Json;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

impl PostgresStore {
    pub(super) async fn prepare_staff(
        &self,
        commit: &CommandCommit<'_>,
    ) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
        let request = commit.request;
        let intent = StaffIntent::parse(request)?;
        let decision = intent.decision(request, commit.worlds)?;
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        sqlx::query("SELECT set_config('statement_timeout','5s',true), set_config('lock_timeout','100ms',true), set_config('search_path','pg_catalog,public',true)")
            .execute(&mut *tx).await.map_err(ack_error)?;
        let envelope = serde_json::to_value(request).map_err(|_| E::AdmInternal)?;
        let attempt = lock_effect_attempt(&mut tx, &envelope, &commit.response.agent_id)
            .await
            .map_err(attempt_error)?;
        match attempt {
            Attempt::Registered => {}
            Attempt::Legacy => return Err(E::AdmForbidden),
            Attempt::Recorded | Attempt::ConflictRecorded => return Err(E::AdmIdempotencyConflict),
        }
        let effect = intent.resolve(&mut tx, &decision, true).await?;
        let targets: Json<Vec<Value>> =
            sqlx::query_scalar("SELECT game_admin_sanction_effect_targets($1::uuid,$2::uuid)")
                .bind(decision.account)
                .bind(decision.character)
                .fetch_one(&mut *tx)
                .await
                .map_err(ack_error)?;
        let mut targets = targets.0;
        if targets.is_empty() && effect.platform_account_pending() {
            // The signed account can have no Game portfolio. An exact account
            // grant then covers the handoff, including the signed World if supplied.
            targets.push(serde_json::to_value(&request.target).map_err(|_| E::AdmInternal)?);
        }
        authorize_effect(&mut tx, &envelope, &targets)
            .await
            .map_err(authority_error)?;
        let preview = EffectPreview::new(
            request,
            StaffImpact {
                operation: intent.operation,
                effect: &effect,
            },
        )
        .map_err(|_| E::AdmInternal)?;
        let mut response = if request.dry_run {
            let digest = preview.digest().map_err(|_| E::AdmInternal)?;
            store_effect_preview(
                &mut tx,
                &envelope,
                &digest,
                &serde_json::to_value(&preview).map_err(|_| E::AdmInternal)?,
            )
            .await
            .map_err(authority_error)?;
            preview_response(commit, &effect, digest)?
        } else {
            if request.risk_class == RiskClass::R4 {
                preview.require_match(request)?;
            }
            let applied = intent.resolve(&mut tx, &decision, false).await?;
            if applied != effect {
                return Err(E::AdmPreviewStale);
            }
            intent.result(commit, &applied)?
        };

        let receipt = ResultSchemaRevision::V2
            .encode(
                serde_json::to_value(&response).map_err(|_| E::AdmInternal)?,
                commit.signing_key,
            )
            .map_err(|_| E::AdmInternal)?;
        response.signature = receipt["signature"].as_str().ok_or(E::AdmInternal)?.into();
        let inserted = sqlx::query(
            "INSERT INTO admin_idempotency(admin_operation_id,params_digest,result)
             VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(&request.admin_operation_id)
        .bind(commit.replay_digest)
        .bind(&receipt)
        .execute(&mut *tx)
        .await
        .map_err(ack_error)?;
        if inserted.rows_affected() == 0 {
            return Err(E::AdmIdempotencyConflict);
        }
        let evidence =
            (!request.dry_run).then_some(LedgerEffect::StaffDecision { effect: &effect });
        append_ledger(
            &mut tx,
            request,
            &request.target,
            &digest(&request.params).map_err(|_| E::AdmInternal)?,
            &response,
            commit.now,
            evidence.as_slice(),
        )
        .await?;
        record_effect_attempt(&mut tx, &envelope, &response.agent_id, &receipt)
            .await
            .map_err(attempt_error)?;
        Ok((Some(tx), response))
    }
}

struct StaffIntent {
    operation: Operation,
    params: StaffParams,
    expires_at_ms: Option<i64>,
}

impl StaffIntent {
    fn parse(request: &Request) -> Result<Self, E> {
        if is_legacy_account_enforcement(request) {
            return Self::legacy(request);
        }
        let operation = Operation::parse(&request.operation)
            .filter(|op| op.is_staff_write())
            .ok_or(E::AdmUnknownOperation)?;
        let params: StaffParams =
            serde_json::from_value(request.params.clone()).map_err(|_| E::AdmInvalidParams)?;
        if request.risk_class != params.minimum(operation) {
            return Err(E::AdmRiskClassMismatch);
        }
        if request.actor.permission != operation.permission() {
            return Err(E::AdmForbidden);
        }
        if params.preview_digest.is_some()
            != (request.risk_class == RiskClass::R4 && !request.dry_run)
        {
            return Err(E::AdmInvalidParams);
        }
        let expires_at_ms = match &params.expires_at {
            StaffExpiry::Temporary(expiry) => {
                let time =
                    OffsetDateTime::parse(expiry, &Rfc3339).map_err(|_| E::AdmInvalidParams)?;
                if time.offset() != UtcOffset::UTC {
                    return Err(E::AdmInvalidParams);
                }
                Some(
                    i64::try_from(time.unix_timestamp_nanos().div_euclid(1_000_000))
                        .map_err(|_| E::AdmInvalidParams)?,
                )
            }
            StaffExpiry::Permanent | StaffExpiry::Absent => None,
        };
        Ok(Self {
            operation,
            params,
            expires_at_ms,
        })
    }

    fn legacy(request: &Request) -> Result<Self, E> {
        let operation = Operation::parse(&request.operation).ok_or(E::AdmUnknownOperation)?;
        let params = &request.params;
        let expires_at_ms = params["expires_at_ms"].as_i64();
        let permanent = operation == Operation::SanctionBanAccount && expires_at_ms.is_none();
        if request.risk_class
            != if permanent {
                RiskClass::R4
            } else {
                RiskClass::R3
            }
        {
            return Err(E::AdmRiskClassMismatch);
        }
        if request.actor.permission != operation.permission() {
            return Err(E::AdmForbidden);
        }
        if request.target.account_ref.is_none() || request.target.character_id.is_some() {
            return Err(E::AdmInvalidParams);
        }
        Ok(Self {
            operation,
            params: StaffParams {
                sanction_id: params["sanction_stream_id"]
                    .as_str()
                    .ok_or(E::AdmInvalidParams)?
                    .into(),
                sanction_revision: params["decision_revision"]
                    .as_i64()
                    .ok_or(E::AdmInvalidParams)?,
                evidence_refs: Vec::new(),
                expires_at: StaffExpiry::Absent,
                preview_digest: params["preview_digest"].as_str().map(str::to_owned),
            },
            expires_at_ms,
        })
    }

    async fn resolve(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        decision: &StaffDecision<'_>,
        dry_run: bool,
    ) -> Result<StaffEffect, E> {
        if self.operation.is_staff_write() {
            decide(tx, decision, dry_run).await
        } else {
            decide_legacy_account(tx, decision, dry_run).await
        }
        .map_err(decision_error)
    }

    fn decision<'a>(
        &'a self,
        request: &'a Request,
        worlds: &'a [String],
    ) -> Result<StaffDecision<'a>, E> {
        let expires_at_ms = self.expires_at_ms;
        let action = match self.operation {
            Operation::SanctionBanAccount | Operation::StaffBan => {
                StaffAction::Ban { expires_at_ms }
            }
            Operation::StaffNamelock => StaffAction::Namelock { expires_at_ms },
            Operation::StaffNotation => StaffAction::Notation,
            Operation::SanctionRevoke | Operation::StaffUnban => StaffAction::Unban,
            Operation::StaffWarning => StaffAction::Warning {
                message: &request.reason.as_ref().ok_or(E::AdmControlMissing)?.text,
            },
            _ => return Err(E::AdmUnknownOperation),
        };
        Ok(StaffDecision {
            operation_id: &request.admin_operation_id,
            sanction_id: &self.params.sanction_id,
            sanction_revision: self.params.sanction_revision,
            account: request
                .target
                .account_ref
                .as_deref()
                .ok_or(E::AdmInvalidParams)?,
            character: request.target.character_id.as_deref(),
            worlds,
            action,
        })
    }

    fn result(&self, commit: &CommandCommit<'_>, effect: &StaffEffect) -> Result<Response, E> {
        use StaffEffectKind::*;
        let mut response = commit.response.clone();
        let staff_result = match effect.kind {
            WarningPending => StaffResultKind::WarningRecorded,
            NotationStored => StaffResultKind::NotationRecorded,
            Namelocked => StaffResultKind::Namelocked,
            TemporaryBan => StaffResultKind::TemporaryBan,
            PermanentBan => StaffResultKind::PermanentBan,
            Unbanned => StaffResultKind::Unbanned,
            PlatformTemporaryBanPending | PlatformPermanentBanPending | PlatformUnbanPending => {
                return PendingAccountResult::PlatformAccountEnforcement
                    .sign(
                        commit.request,
                        &response.agent_id,
                        &response.agent_build,
                        response.game_ledger_id,
                        commit.signing_key,
                    )
                    .map_err(|_| E::AdmInternal);
            }
        };
        response.result = Some(OperationResult::Staff(StaffResult {
            staff_result,
            enforcement: StaffEnforcement::Applied,
            sanction_id: self.params.sanction_id.clone(),
            sanction_revision: effect.revision,
            evidence_refs: self.params.evidence_refs.clone(),
        }));
        response.effective_revision = Some(effect.revision.to_string());
        response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }
}

#[derive(serde::Serialize)]
struct StaffImpact<'a> {
    #[serde(skip)]
    operation: Operation,
    effect: &'a StaffEffect,
}

impl EffectPreviewImpact for StaffImpact<'_> {
    fn operation(&self) -> &str {
        self.operation.name()
    }
}

fn preview_response(
    commit: &CommandCommit<'_>,
    effect: &StaffEffect,
    digest: String,
) -> Result<Response, E> {
    let mut response = commit.response.clone();
    let mut effects = vec![Effect {
        aggregate: "sanction_stream".into(),
        id: effect.stream_id.clone(),
        before_revision: effect
            .previous_revision
            .map(|revision| revision.to_string()),
        after_revision: Some(effect.revision.to_string()),
    }];
    effects.extend(effect.sessions.iter().map(|session| Effect {
        aggregate: "session_fence".into(),
        id: session.game_session_id.clone(),
        before_revision: Some(session.generation.clone()),
        after_revision: None,
    }));
    response.dry_run_preview = Some(Preview { effects, digest });
    response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
    Ok(response)
}

fn decision_error(error: StaffDecisionError) -> E {
    match error {
        StaffDecisionError::Invalid => E::AdmInvalidParams,
        StaffDecisionError::Target => E::AdmTargetNotFound,
        StaffDecisionError::Stale => E::AdmPreconditionFailed,
        StaffDecisionError::Conflict => E::AdmIdempotencyConflict,
        StaffDecisionError::Busy => E::AdmBusy,
        StaffDecisionError::Database(_) => E::AdmTargetUnavailable,
    }
}
