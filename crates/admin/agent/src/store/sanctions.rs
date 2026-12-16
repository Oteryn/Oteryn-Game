use super::*;
use oteryn_admin_contracts::{
    Effect, ErrorDetail, Operation, OperationResult, Preview, RiskClass, Status, sign,
};
use oteryn_gameplay_durability::durability::platform_streams::{
    enforcement::{AdminDecision, AdminDecisionError, AdminProfile, decide_admin_enforcement},
    enforcement_wire::{Code, Command, EnforcementResult, RuntimeEffect, StreamState},
};
use serde_json::{Value, json};
use sqlx::types::Json;

impl PostgresStore {
    pub(super) async fn prepare_sanction(
        &self,
        commit: &CommandCommit<'_>,
    ) -> Result<(Option<Transaction<'static, Postgres>>, Response), E> {
        let r = commit.request;
        let op = Operation::parse(&r.operation)
            .filter(|op| op.is_sanction_write())
            .ok_or(E::AdmUnknownOperation)?;
        if r.dry_run && op.minimum() < RiskClass::R3 {
            return Err(E::AdmPreconditionFailed);
        }
        let mute = mute_command(op, &r.params)?;
        let decision = decision(op, commit, mute.as_ref())?;
        let mut tx = self.pool.begin().await.map_err(ack_error)?;
        sqlx::query("SELECT set_config('statement_timeout','5s',true), set_config('lock_timeout','100ms',true), set_config('search_path','pg_catalog,public',true)")
            .execute(&mut *tx).await.map_err(ack_error)?;
        let request_json = serde_json::to_value(r).map_err(|_| E::AdmInternal)?;
        let attempt = lock_effect_attempt(&mut tx, &request_json, &commit.response.agent_id)
            .await
            .map_err(attempt_error)?;
        let locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_xact_lock(hashtextextended('admin-sanction:'||$1,0))",
        )
        .bind(&r.admin_operation_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(ack_error)?;
        if !locked {
            return Err(E::AdmBusy);
        }
        let prior: Option<(String, Value)> = sqlx::query_as(
            "SELECT params_digest,result FROM admin_idempotency WHERE admin_operation_id=$1::uuid",
        )
        .bind(&r.admin_operation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ack_error)?;
        if let Some((digest, value)) = prior {
            if digest != commit.replay_digest {
                return Err(E::AdmIdempotencyConflict);
            }
            return Ok((
                None,
                serde_json::from_value(value).map_err(|_| E::AdmInternal)?,
            ));
        }
        if attempt == Attempt::Recorded {
            return Err(E::AdmIdempotencyConflict);
        }
        if attempt != Attempt::Legacy && r.risk_class == RiskClass::R4 && !r.dry_run {
            // The legacy sanction preview lacks a Game-owned canonical impact.
            return Err(E::AdmControlMissing);
        }
        let legacy_preview = r.dry_run && attempt == Attempt::Legacy;
        if legacy_preview {
            sqlx::query("SAVEPOINT admin_sanction_preview")
                .execute(&mut *tx)
                .await
                .map_err(ack_error)?;
        }
        let (outcome, fenced) =
            decide_admin_enforcement(&mut tx, &decision)
                .await
                .map_err(|error| match error {
                    AdminDecisionError::Busy => E::AdmBusy,
                    AdminDecisionError::Invalid => E::AdmInvalidParams,
                    AdminDecisionError::Database(_) => E::AdmTargetUnavailable,
                })?;
        let mut response = commit.response.clone();
        match outcome.result_code {
            Code::Ok => {
                let targets: Json<Vec<Value>> = sqlx::query_scalar(
                    "SELECT game_admin_sanction_effect_targets($1::uuid, $2::uuid)",
                )
                .bind(decision.account)
                .bind(decision.character)
                .fetch_one(&mut *tx)
                .await
                .map_err(ack_error)?;
                authorize_legacy_effect(&mut tx, &request_json, &targets.0)
                    .await
                    .map_err(authority_error)?;
                response.result = Some(public_result(op, &decision, &outcome)?);
            }
            other => {
                let code = match other {
                    Code::OperationConflict => E::AdmIdempotencyConflict,
                    Code::TargetMismatch | Code::TargetNotApplicable => E::AdmTargetNotFound,
                    _ => E::AdmPreconditionFailed,
                };
                response.status = Status::Rejected;
                response.error = Some(ErrorDetail {
                    code,
                    message: format!("{code:?}"),
                    retryable: code.retryable(),
                });
            }
        }
        finish_sanction_projection(r, &decision, &mut response, fenced)?;
        if r.dry_run {
            response.game_ledger_id = None;
            response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
            if legacy_preview && response.dry_run_preview.is_some() {
                sqlx::query("ROLLBACK TO SAVEPOINT admin_sanction_preview")
                    .execute(&mut *tx)
                    .await
                    .map_err(ack_error)?;
                let Json(response) = sqlx::query_scalar(
                    "UPDATE public.admin_result_delivery AS d
                     SET rollback_preview=COALESCE(d.rollback_preview,$5)
                     WHERE d.agent_id=$1 AND d.request_id=$2::uuid
                       AND d.request=$3 AND d.binding=$4 AND d.retry_at <> 'infinity'
                     RETURNING d.rollback_preview",
                )
                .bind(&response.agent_id)
                .bind(&r.request_id)
                .bind(&request_json)
                .bind(commit.replay_digest)
                .bind(Json(&response))
                .fetch_optional(&mut *tx)
                .await
                .map_err(ack_error)?
                .ok_or(E::AdmIdempotencyConflict)?;
                return Ok((Some(tx), response));
            }
            tx.rollback().await.map_err(ack_error)?;
            if legacy_preview {
                return Ok((None, response));
            }
            // The sanction simulation has rolled back. Retain only its
            // signed response so recovery can deliver it without resimulation.
            let mut preview = self.pool.begin().await.map_err(ack_error)?;
            record_effect_attempt(
                &mut preview,
                &request_json,
                &response.agent_id,
                &serde_json::to_value(&response).map_err(|_| E::AdmInternal)?,
            )
            .await
            .map_err(attempt_error)?;
            return Ok((Some(preview), response));
        }
        response.signature = sign(&response, commit.signing_key).map_err(|_| E::AdmInternal)?;
        let inserted = sqlx::query(
            "INSERT INTO admin_idempotency(admin_operation_id,params_digest,result)
             VALUES($1::uuid,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(&r.admin_operation_id)
        .bind(commit.replay_digest)
        .bind(serde_json::to_value(&response).map_err(|_| E::AdmInternal)?)
        .execute(&mut *tx)
        .await
        .map_err(ack_error)?;
        if inserted.rows_affected() == 0 {
            return Err(E::AdmIdempotencyConflict);
        }
        let effects = response
            .result
            .as_ref()
            .map(|result| LedgerEffect::SanctionDecision { result });
        append_ledger(
            &mut tx,
            r,
            &r.target,
            &digest(&r.params).map_err(|_| E::AdmInternal)?,
            &response,
            commit.now,
            effects.as_slice(),
        )
        .await?;
        record_effect_attempt(
            &mut tx,
            &request_json,
            &response.agent_id,
            &serde_json::to_value(&response).map_err(|_| E::AdmInternal)?,
        )
        .await
        .map_err(attempt_error)?;
        Ok((Some(tx), response))
    }
}

pub(crate) fn finish_sanction_projection(
    r: &Request,
    decision: &AdminDecision<'_>,
    response: &mut Response,
    fenced: Vec<String>,
) -> Result<(), E> {
    if let Some(result) = response.result.as_ref()
        && (r.dry_run || r.params.get("preview_digest").is_some())
    {
        let mut effects = vec![Effect {
            aggregate: "sanction_stream".into(),
            id: decision.stream.into(),
            before_revision: decision.prior.map(|revision| revision.to_string()),
            after_revision: Some(decision.revision.to_string()),
        }];
        effects.extend(fenced.into_iter().map(|id| Effect {
            aggregate: "session_fence".into(),
            id,
            before_revision: None,
            after_revision: None,
        }));
        let mut params = r.params.as_object().ok_or(E::AdmInvalidParams)?.clone();
        let approved = params.remove("preview_digest");
        let preview_digest =
            digest(&(&r.target, params, result, &effects)).map_err(|_| E::AdmInternal)?;
        if r.dry_run {
            // On success the locked stream matched prior (or was absent for an apply).
            response.finish_preview(
                decision.prior.unwrap_or(0).to_string(),
                Preview {
                    effects,
                    digest: preview_digest,
                },
            )?;
        } else if approved.as_ref().and_then(Value::as_str) != Some(preview_digest.as_str()) {
            return Err(E::AdmPreviewStale);
        }
    }
    Ok(())
}

fn mute_command(op: Operation, params: &Value) -> Result<Option<Command>, E> {
    if !matches!(op, Operation::SanctionMute | Operation::SanctionUnmute) {
        return Ok(None);
    }
    let mut params = params.as_object().ok_or(E::AdmInvalidParams)?.clone();
    params.remove("preview_digest");
    serde_json::from_value(Value::Object(params))
        .map(Some)
        .map_err(|_| E::AdmInvalidParams)
}

fn decision<'a>(
    op: Operation,
    commit: &'a CommandCommit<'_>,
    mute: Option<&'a Command>,
) -> Result<AdminDecision<'a>, E> {
    let r = commit.request;
    let params = &r.params;
    let profile = match op {
        Operation::SanctionBanAccount => AdminProfile::BanAccount,
        Operation::SanctionBanCharacter => AdminProfile::BanCharacter,
        Operation::SanctionMute | Operation::SanctionUnmute => AdminProfile::Mute,
        Operation::SanctionNamelock => AdminProfile::Namelock,
        Operation::SanctionNotationAdd => AdminProfile::Notation,
        Operation::SanctionRevoke => match params["profile"].as_str() {
            Some("ban_account") => AdminProfile::BanAccount,
            Some("ban_character") => AdminProfile::BanCharacter,
            Some("namelock") => AdminProfile::Namelock,
            _ => return Err(E::AdmInvalidParams),
        },
        _ => return Err(E::AdmUnknownOperation),
    };
    let character = r.target.character_id.as_deref();
    let mut account = r.target.account_ref.as_deref();
    if let Some(mute) = mute {
        if character != Some(mute.character_id.as_str())
            || account.is_some_and(|id| id != mute.account_id)
        {
            return Err(E::AdmInvalidParams);
        }
        account = Some(&mute.account_id);
    }
    if (profile == AdminProfile::BanAccount && (character.is_some() || account.is_none()))
        || (matches!(profile, AdminProfile::Mute | AdminProfile::BanCharacter)
            && character.is_none())
        || (profile == AdminProfile::Namelock && character.is_none())
        || (character.is_none() && account.is_none())
    {
        return Err(E::AdmInvalidParams);
    }
    let (operation, stream, revision) = if profile == AdminProfile::Notation {
        (
            r.admin_operation_id.as_str(),
            r.admin_operation_id.as_str(),
            1,
        )
    } else {
        let operation = params["operation_id"].as_str().ok_or(E::AdmInvalidParams)?;
        if !r.dry_run && operation != r.admin_operation_id {
            return Err(E::AdmInvalidParams);
        }
        (
            operation,
            params["sanction_stream_id"]
                .as_str()
                .ok_or(E::AdmInvalidParams)?,
            params["decision_revision"]
                .as_i64()
                .ok_or(E::AdmInvalidParams)?,
        )
    };
    Ok(AdminDecision {
        operation,
        stream,
        revision,
        prior: params["prior_decision_revision"].as_i64(),
        profile,
        account,
        character,
        worlds: commit.worlds,
        start: params["effective_at_ms"].as_i64(),
        end: params["expires_at_ms"].as_i64(),
        mute,
        binding_digest: commit.replay_digest,
    })
}

fn public_result(
    op: Operation,
    decision: &AdminDecision<'_>,
    result: &EnforcementResult,
) -> Result<OperationResult, E> {
    use OperationResult as R;
    let profile = match decision.profile {
        AdminProfile::BanAccount => "ban_account",
        AdminProfile::BanCharacter => "ban_character",
        AdminProfile::Mute => "mute",
        AdminProfile::Namelock => "namelock",
        AdminProfile::Notation => {
            return Ok(R::SanctionNotationAdd(
                oteryn_admin_contracts::NotationResult {
                    notation_id: result.operation_id.clone(),
                },
            ));
        }
    };
    let state = match result.stream_state {
        StreamState::Active => "active",
        StreamState::Revoked => "revoked",
        _ => return Err(E::AdmPreconditionFailed),
    };
    let effect = match result.runtime_effect {
        RuntimeEffect::OnlineApplied => "online_applied",
        RuntimeEffect::OnNextAdmission => "on_next_admission",
        RuntimeEffect::None => "none",
    };
    let value = json!({
        "operation_id": result.operation_id, "sanction_stream_id": result.sanction_stream_id,
        "decision_revision": result.accepted_decision_revision, "profile": profile,
        "sanction_state": state, "runtime_effect": effect,
    });
    let invalid = |_| E::AdmInternal;
    match op {
        Operation::SanctionBanAccount => serde_json::from_value(value)
            .map(R::SanctionBanAccount)
            .map_err(invalid),
        Operation::SanctionBanCharacter => serde_json::from_value(value)
            .map(R::SanctionBanCharacter)
            .map_err(invalid),
        Operation::SanctionMute => serde_json::from_value(value)
            .map(R::SanctionMute)
            .map_err(invalid),
        Operation::SanctionUnmute => serde_json::from_value(value)
            .map(R::SanctionUnmute)
            .map_err(invalid),
        Operation::SanctionNamelock => serde_json::from_value(value)
            .map(R::SanctionNamelock)
            .map_err(invalid),
        Operation::SanctionRevoke => serde_json::from_value(value)
            .map(R::SanctionRevoke)
            .map_err(invalid),
        _ => Err(E::AdmInternal),
    }
}
