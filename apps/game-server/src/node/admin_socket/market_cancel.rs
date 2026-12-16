use super::{
    Effect, NodeAdminRequest, PgConnection, PgTransaction, Preview, Reply, Step, attempt_error,
    bind_effect_preview, check_expiry, read_error, refused, write_error,
};
use oteryn_admin_contracts::{
    ErrorCode as E, MarketCancelImpact, MarketCancelPreviewReceipt, MarketCancelResult,
    PreviewImpact, digest, signed_bytes,
};
use serde_json::{Value, json};
use sqlx::Acquire;

pub(super) enum MarketDispatch {
    Effect(MarketCancelResult),
    Preview(Preview),
}

pub(super) async fn handle(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
) -> Result<MarketDispatch, Reply> {
    let request = &envelope.request;
    let json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
    if request.dry_run {
        let impact: MarketCancelImpact = run(tx, &json, &envelope.agent_id, true).await?;
        let id = impact.offer_id.as_str().to_owned();
        let digest = bind_effect_preview(
            tx,
            request,
            PreviewImpact::MarketOfferCancel { plan: impact },
        )
        .await?;
        return Ok(MarketDispatch::Preview(Preview {
            effects: vec![Effect {
                aggregate: "market_offer".into(),
                id,
                before_revision: None,
                after_revision: None,
            }],
            digest,
        }));
    }

    let mut plan = tx.begin().await.map_err(read_error)?;
    let impact = run(&mut plan, &json, &envelope.agent_id, true).await?;
    plan.rollback().await.map_err(read_error)?;
    bind_effect_preview(
        tx,
        request,
        PreviewImpact::MarketOfferCancel { plan: impact },
    )
    .await?;
    Ok(MarketDispatch::Effect(
        run(tx, &json, &envelope.agent_id, false).await?,
    ))
}

async fn run<T: serde::de::DeserializeOwned + Send + Unpin + 'static>(
    tx: &mut PgConnection,
    request: &Value,
    agent: &str,
    plan_only: bool,
) -> Result<T, Reply> {
    let result: sqlx::types::Json<T> =
        sqlx::query_scalar("SELECT game_market_admin_cancel($1,$2,$3)")
            .bind(request)
            .bind(agent)
            .bind(plan_only)
            .fetch_one(tx)
            .await
            .map_err(translate_error)?;
    Ok(result.0)
}

pub(super) fn retained_preview(
    request: &oteryn_admin_contracts::Request,
    stored: &Value,
) -> Result<Reply, Reply> {
    let receipt: MarketCancelPreviewReceipt =
        serde_json::from_value(stored.clone()).map_err(|_| Reply::ReadFailed)?;
    if receipt.operation_id != request.admin_operation_id
        || receipt.request_id != request.request_id
    {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    Ok(Reply::MarketCancelPreview {
        receipt: Box::new(receipt),
    })
}

pub(super) async fn finish_preview<'a>(
    tx: &mut PgTransaction<'a>,
    envelope: &NodeAdminRequest,
    binding: String,
    preview: Preview,
) -> Result<Step, Reply> {
    let r = &envelope.request;
    let canonical = signed_bytes(r).map_err(|_| refused(E::AdmInvalidParams))?;
    let digest = digest(&r.params).map_err(|_| refused(E::AdmInvalidParams))?;
    let (ledger_id, completed_at): (String, String) = sqlx::query_as(
        r#"SELECT uuidv7()::text, to_char(clock_timestamp() AT TIME ZONE 'UTC',
                                      'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(write_error)?;
    sqlx::query(
        "INSERT INTO admin_command_ledger(
             ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
             canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
             started_at,finished_at,agent_id)
         VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,$4,1,$5,$6,$7,$8,$9,$10,
                'succeeded','[]',transaction_timestamp(),$11::text::timestamptz,$12)",
    )
    .bind(&ledger_id)
    .bind(&r.request_id)
    .bind(&r.admin_operation_id)
    .bind(&r.operation)
    .bind(digest)
    .bind(canonical)
    .bind(&r.signer_key_id)
    .bind(&r.actor.admin_id)
    .bind(format!("{:?}", r.risk_class))
    .bind(json!(&r.target))
    .bind(&completed_at)
    .bind(&envelope.agent_id)
    .execute(&mut **tx)
    .await
    .map_err(write_error)?;
    let receipt = MarketCancelPreviewReceipt {
        ledger_id,
        request_id: r.request_id.clone(),
        operation_id: r.admin_operation_id.clone(),
        completed_at,
        preview,
    };
    let receipt_json = serde_json::to_value(&receipt).map_err(|_| refused(E::AdmInternal))?;
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
         VALUES($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(&receipt.operation_id)
    .bind(&receipt.request_id)
    .bind(binding)
    .bind(&receipt_json)
    .execute(&mut **tx)
    .await
    .map_err(write_error)?;
    oteryn_gameplay_durability::admin_effects::record_effect_attempt(
        tx,
        &serde_json::to_value(r).map_err(|_| refused(E::AdmInternal))?,
        &envelope.agent_id,
        &receipt_json,
    )
    .await
    .map_err(attempt_error)?;
    check_expiry(tx, &r.expires_at).await?;
    Ok(Step::CommitThenReply(Reply::MarketCancelPreview {
        receipt: Box::new(receipt),
    }))
}

fn translate_error(error: sqlx::Error) -> Reply {
    let code = error.as_database_error().and_then(|db| db.code());
    refused(match code.as_deref() {
        Some("22023") => E::AdmInvalidParams,
        Some("OM901") => E::AdmTargetNotFound,
        Some("OM902") => E::AdmExpired,
        Some("OM903") => E::AdmIdempotencyConflict,
        Some("OM904") => E::AdmPreconditionFailed,
        Some("OM905") => E::AdmPreviewStale,
        Some("OM906") => E::AdmAgentSuperseded,
        Some("OM907") => E::AdmForbidden,
        _ => return read_error(error),
    })
}
