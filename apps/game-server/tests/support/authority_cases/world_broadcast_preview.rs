use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, runtime};
use oteryn_admin_contracts::{
    BroadcastPublishParams, BroadcastRisk, BroadcastScope, EnforcementId, ErrorCode as E, Request,
    RiskClass, digest,
};
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use production_server::world_broadcast::{
    BroadcastPlanError, ResolvedBroadcastPlan, resolve_broadcast_plan,
};
use serde_json::json;
use sqlx::PgPool;

const WORLD: &str = "019b20b0-5ff0-7000-8000-000000000001";
const CHANNEL: &str = "019b20b0-5ff0-7000-8000-000000000002";
const OTHER_CHANNEL: &str = "019b20b0-5ff0-7000-8000-000000000042";
const STAGE: &str = "019b20b0-5ff0-7000-8000-000000000301";

async fn request(pool: &PgPool) -> TestResult<Request> {
    let mut request: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-2/preview-request.json"
    ))?;
    let (issued, expiry, start, end): (String, String, String, String) = sqlx::query_as(
        "SELECT to_char(n - interval '2 seconds', f), to_char(n + interval '5 minutes', f),
                to_char(n + interval '1 minute', f), to_char(n + interval '6 minutes', f)
           FROM (SELECT clock_timestamp() AT TIME ZONE 'UTC' n, 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"' f) c",
    )
    .fetch_one(pool)
    .await?;
    request.issued_at = issued.clone();
    request.actor.step_up_at = Some(issued);
    request.expires_at = expiry;
    request.params["starts_at"] = json!(start);
    request.params["broadcast_expires_at"] = json!(end);
    Ok(request)
}

async fn install_roster(pool: &PgPool, channels: &[&str]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_control")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_broadcast_topology (world_id, revision, channel_ids, valid_until)
         VALUES ($1::text::uuid, 42, $2::text[]::uuid[], clock_timestamp() + interval '10 minutes')",
    )
    .bind(WORLD)
    .bind(channels)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn plan(
    pool: &PgPool,
    request: &Request,
) -> TestResult<Result<ResolvedBroadcastPlan, BroadcastPlanError>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let result = resolve_broadcast_plan(&mut tx, request).await;
    tx.rollback().await?;
    Ok(result)
}

fn preview(
    result: Result<ResolvedBroadcastPlan, BroadcastPlanError>,
) -> TestResult<(oteryn_admin_contracts::BroadcastPreview, String)> {
    match result {
        Ok(ResolvedBroadcastPlan {
            preview,
            preview_digest,
        }) => Ok((preview, preview_digest)),
        other => Err(format!("expected Game preview, got {other:?}").into()),
    }
}

/// Sign the job Game expects for `scope`; returns the job ID an execution uses.
fn sign_job(request: &mut Request, scope: &BroadcastScope) -> TestResult<String> {
    let expires = request.params["broadcast_expires_at"]
        .as_str()
        .ok_or("no schedule end")?
        .to_owned();
    let ids = vec![EnforcementId::try_from(STAGE.to_owned())?];
    let job = BroadcastPublishParams::job_plan(&ids, &expires, scope)
        .map_err(|code| format!("{code:?}"))?;
    request.params["plan_expires_at"] = json!(expires);
    request.params["stage_ids"] = json!(ids);
    request.params["plan_digest"] = json!(job.digest().map_err(|e| e.to_string())?);
    Ok(job.job_id)
}

fn assert_refusal(result: Result<ResolvedBroadcastPlan, BroadcastPlanError>, code: E) {
    assert!(
        matches!(result, Err(BroadcastPlanError::NotIssued(actual)) if actual == code),
        "{result:?}"
    );
}

async fn assert_expired_schedule(pool: &PgPool, request: &Request) -> TestResult {
    let mut expired_schedule = request.clone();
    expired_schedule.params["starts_at"] = json!("2020-01-01T00:00:00Z");
    expired_schedule.params["broadcast_expires_at"] = json!("2020-01-01T00:15:00Z");
    assert_refusal(plan(pool, &expired_schedule).await?, E::BroadcastExpired);
    Ok(())
}

async fn preview_cases(pool: &PgPool) -> TestResult {
    install_roster(pool, &[OTHER_CHANNEL, CHANNEL]).await?;
    let mut request = request(pool).await?;
    assert_refusal(plan(pool, &request).await?, E::AudienceNotAllowed);

    sqlx::query("UPDATE game_broadcast_topology SET enabled = true, revision = 43")
        .execute(pool)
        .await?;
    request.params["expected_topology_revision"] = json!("43");
    assert_expired_schedule(pool, &request).await?;
    let mut unauthorized = request.clone();
    unauthorized.actor.permission = "game.world.ops".into();
    assert_refusal(plan(pool, &unauthorized).await?, E::AdmForbidden);
    let mut missing_case = request.clone();
    missing_case
        .reason
        .as_mut()
        .ok_or("fixture has no reason")?
        .ticket_ref = None;
    assert_refusal(plan(pool, &missing_case).await?, E::AdmControlMissing);
    let mut unknown_channel = request.clone();
    unknown_channel.params["audience"]["channel_id"] = json!(WORLD);
    assert_refusal(plan(pool, &unknown_channel).await?, E::AudienceNotAllowed);

    let mut locked = pool.begin().await?;
    sqlx::query("SELECT world_id FROM game_broadcast_topology FOR UPDATE")
        .execute(&mut *locked)
        .await?;
    assert_refusal(plan(pool, &request).await?, E::AdmBusy);
    locked.rollback().await?;
    let mut unauthorized_read = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *unauthorized_read)
        .await?;
    assert!(matches!(
        resolve_broadcast_plan(&mut unauthorized_read, &request).await,
        Err(BroadcastPlanError::ReadFailed(_))
    ));
    unauthorized_read.rollback().await?;

    let (shown, approval_digest) = preview(plan(pool, &request).await?)?;
    assert_eq!(shown.scope.world_id.0.as_str(), WORLD);
    assert_eq!(shown.scope.channel_ids.len(), 1);
    assert_eq!(shown.scope.channel_ids[0].0.as_str(), CHANNEL);
    assert!(!shown.scope.reaches_whole_world);
    assert_eq!(shown.scope.effective_risk, BroadcastRisk::R3);
    assert_eq!(shown.rendered_message, request.params["message"]["text"]);
    assert_eq!(
        shown.message_digest,
        digest(&shown.rendered_message).map_err(|e| e.to_string())?
    );
    assert_eq!(preview(plan(pool, &request).await?)?.1, approval_digest);

    // A preview without the job cannot be executed.
    let mut execute = request.clone();
    execute.dry_run = false;
    execute.params["preview_digest"] = json!(approval_digest);
    assert_refusal(plan(pool, &execute).await?, E::AdmInvalidParams);

    let mut signed = request.clone();
    let job_id = sign_job(&mut signed, &shown.scope)?;
    let (planned, signed_digest) = preview(plan(pool, &signed).await?)?;
    assert_eq!(json!(planned.plan_digest), signed.params["plan_digest"]);
    assert_ne!(signed_digest, approval_digest);
    let approval_digest = signed_digest;
    let mut execute = signed;
    execute.dry_run = false;
    execute.admin_operation_id = job_id;
    execute.params["preview_digest"] = json!(approval_digest);
    assert_eq!(preview(plan(pool, &execute).await?)?.1, approval_digest);
    execute.params["message"]["text"] = json!("A different announcement");
    assert_refusal(plan(pool, &execute).await?, E::AdmPreviewStale);
    request.params["message"]["text"] = json!("Line 1\nLine 2");
    assert_refusal(plan(pool, &request).await?, E::MessageInvalid);

    let at_wire_limit = "é".repeat(MAX_SERVER_MOTD_BYTES / 2) + "!";
    request.params["message"]["text"] = json!(at_wire_limit);
    assert_eq!(
        preview(plan(pool, &request).await?)?.0.rendered_message,
        at_wire_limit
    );
    request.params["message"]["text"] = json!(at_wire_limit + "!");
    assert_refusal(plan(pool, &request).await?, E::MessageInvalid);

    request.params["message"]["text"] = json!("One channel now");
    sqlx::query(
        "UPDATE game_broadcast_topology SET channel_ids = ARRAY[$1::text::uuid], revision = 44",
    )
    .bind(CHANNEL)
    .execute(pool)
    .await?;
    assert_refusal(plan(pool, &execute).await?, E::AdmPreviewStale);
    request.params["expected_topology_revision"] = json!("44");
    assert_refusal(plan(pool, &request).await?, E::AdmRiskClassMismatch);
    request.risk_class = RiskClass::R4;
    let (single, _) = preview(plan(pool, &request).await?)?;
    assert!(single.scope.reaches_whole_world);
    assert_eq!(single.scope.effective_risk, BroadcastRisk::R4);
    request.params["audience"] = json!({"kind":"WORLD"});
    assert_eq!(
        preview(plan(pool, &request).await?)?
            .0
            .scope
            .channel_ids
            .len(),
        1
    );

    request.expires_at = "2020-01-01T00:00:00Z".into();
    assert_refusal(plan(pool, &request).await?, E::AdmExpired);
    sqlx::query("UPDATE game_broadcast_topology SET valid_until = clock_timestamp()")
        .execute(pool)
        .await?;
    assert_refusal(plan(pool, &request).await?, E::AudienceNotAllowed);
    Ok(())
}

async fn template_cases(pool: &PgPool) -> TestResult {
    install_roster(pool, &[CHANNEL]).await?;
    sqlx::query("UPDATE game_broadcast_topology SET enabled = true, revision = 43")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_broadcast_templates VALUES ('market_open', 'en-US', 7, 'Market in {town} is open.', true)",
    ).execute(pool).await?;
    let mut request = request(pool).await?;
    request.risk_class = RiskClass::R4;
    request.params["audience"] = json!({"kind":"WORLD"});
    request.params["expected_topology_revision"] = json!("43");
    request.params["message"] = json!({
        "kind":"TEMPLATE","template_id":"market_open","template_revision":"7",
        "substitutions":{"town":"Frosthaven"}
    });
    assert_expired_schedule(pool, &request).await?;
    let (shown, _) = preview(plan(pool, &request).await?)?;
    assert_eq!(shown.rendered_message, "Market in Frosthaven is open.");
    assert_eq!(
        shown
            .template
            .ok_or("expected template reference")?
            .template_revision,
        "7"
    );
    request.params["message"]["substitutions"]["unused"] = json!("unexpected");
    assert_refusal(plan(pool, &request).await?, E::MessageInvalid);
    request.params["message"]["substitutions"] = json!({"town":"Frosthaven"});
    sqlx::query("UPDATE game_broadcast_templates SET revision = 8, enabled = false")
        .execute(pool)
        .await?;
    assert_refusal(plan(pool, &request).await?, E::TemplateStale);
    Ok(())
}

#[test]
fn gpo2_broadcast_owner_disables_by_default_and_checks_risk_expiry_and_preview_binding()
-> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "gpo2_broadcast_preview", true).await?;
                    let result = preview_cases(&h.pool).await;
                    h.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "broadcast preview case thread panicked")??;
    Ok(())
}

#[test]
fn gpo2_broadcast_owner_renders_current_templates_and_refuses_stale_revisions() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "gpo2_broadcast_template", true).await?;
                    let result = template_cases(&h.pool).await;
                    h.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "broadcast template case thread panicked")??;
    Ok(())
}
