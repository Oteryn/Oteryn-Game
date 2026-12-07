use super::read_executors::{CHARACTER, WORLD};
use super::*;
use crate::{
    channel::{Agent, SystemClock},
    policy::OperationPolicy,
};
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const CASE: &str = "019a5620-0000-7000-8000-000000000081";
const SCOPE: &str = "019a5620-0000-7000-8000-000000000082";
const OP: Operation = Operation::IncidentEvidenceTimelineList;

#[test]
fn gpo10_postgres_masks_pages_replays_and_rechecks_current_authority() -> Result<(), WireError> {
    run_optional(pages)
}

fn refresh(r: &mut Request, new_operation: bool) -> Result<(), WireError> {
    let id = Uuid::now_v7();
    if new_operation {
        r.request_id = id.to_string();
        r.admin_operation_id.clone_from(&r.request_id);
    }
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
    sign_current(r)
}

fn sign_current(r: &mut Request) -> Result<(), WireError> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    r.issued_at = utc(now)?;
    r.expires_at = utc(now + 60)?;
    if r.actor.step_up_at.is_some() {
        r.actor.step_up_at = Some(r.issued_at.clone());
    }
    resign(r)
}

fn timeline() -> Result<Request, WireError> {
    let mut r: Request = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-10/request.json"
    ))?;
    refresh(&mut r, true)?;
    Ok(r)
}

fn utc(seconds: i64) -> Result<String, WireError> {
    Ok(OffsetDateTime::from_unix_timestamp(seconds)?.format(&Rfc3339)?)
}

async fn pages(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let base = super::sanctions::setup(pool).await?;
    let mut agent = Agent {
        config: base.config,
        policy: base.policy,
        transport: base.transport,
        read_pool: base.read_pool,
        store: base.store,
        clock: SystemClock,
        signing_key: base.signing_key,
    };
    for signer in &mut agent.policy.signers {
        signer.not_after = "2100-01-01T00:00:00Z".into();
    }
    agent.policy.operations.insert(
        OP.name().into(),
        OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: [OP.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
    let mut read = timeline()?;
    let covered_from: i64 = sqlx::query_scalar(
        "INSERT INTO incident_evidence_scopes(scope_ref, case_id, world_id, character_id, enabled)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid,true)
         RETURNING ceil(extract(epoch FROM covered_from))::bigint",
    )
    .bind(SCOPE)
    .bind(CASE)
    .bind(WORLD)
    .bind(CHARACTER)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO incident_evidence_assignments(scope_ref,actor_id,restricted_allowed)
         VALUES ($1::uuid,$2,true)",
    )
    .bind(SCOPE)
    .bind(&read.actor.admin_id)
    .execute(pool)
    .await?;

    // Our query starts one whole second before the first event. Wait until
    // that bound falls within the coverage the scope actually established.
    wait_db_after(pool, covered_from).await?;
    let mut source = vec![];
    for note in ["Private first notation", "Private second notation"] {
        source.push(append_case_receipt(&mut agent, note).await?);
    }

    let (from, through): (i64, i64) = sqlx::query_as(
        "SELECT floor(extract(epoch FROM min(occurred_at)))::bigint - 1,
                floor(extract(epoch FROM max(occurred_at)))::bigint + 1
         FROM incident_evidence_events WHERE scope_ref=$1::uuid",
    )
    .bind(SCOPE)
    .fetch_one(pool)
    .await?;
    wait_db_after(pool, through).await?;
    read.params["from"] = json!(utc(from)?);
    read.params["through"] = json!(utc(through)?);
    sign_current(&mut read)?;

    assert_missing_scope(&mut agent, &read).await?;
    let mut before_coverage = read.clone();
    before_coverage.params["from"] = json!(utc(from - 7200)?);
    refresh(&mut before_coverage, true)?;
    let gap = agent.process(&before_coverage).await.map_err(code)?;
    assert_eq!(
        gap.error.map(|e| e.code),
        Some(ErrorCode::EvidenceCutIncomplete)
    );
    let first = agent.process(&read).await.map_err(code)?;
    assert_eq!(first.status, Status::Succeeded, "{:?}", first.error);
    let event_body = serde_json::to_value(&first.result)?;
    assert_eq!(event_body["events"][0]["source_revision"], "1");
    assert_eq!(event_body["events"][0]["redaction"], "masked");
    assert!(event_body["events"][0].get("restricted").is_none());
    assert!(!event_body.to_string().contains("Private first notation"));
    assert!(!event_body.to_string().contains(&source[0].0));
    assert_eq!(event_body["watermark"]["source_revision"], "2");
    verify_signature(&first, &first.signature, &key().verifying_key())?;
    let cursor = event_body["next_cursor"].as_str().ok_or("missing cursor")?;

    let mut replay = read.clone();
    refresh(&mut replay, false)?;
    let agent_id = agent.config.agent_id.clone();
    let epoch = agent.config.owner_epoch;
    agent.deliver(json!([&replay])).await.map_err(code)?;
    assert!(
        agent
            .transport
            .calls
            .lock()
            .map_err(|_| "transport log")?
            .iter()
            .all(|(route, _)| route != "results")
    );
    // The competing envelope leaves the original delivery open and unchanged.
    let pending: Value =
        sqlx::query_scalar("SELECT request FROM admin_result_delivery WHERE request_id=$1::uuid")
            .bind(&read.request_id)
            .fetch_one(pool)
            .await?;
    assert_eq!(pending, serde_json::to_value(&read)?);
    let retire_closed = |request: &Request| {
        sqlx::query("DELETE FROM admin_result_delivery WHERE request_id=$1::uuid AND retry_at='infinity'")
            .bind(request.request_id.clone())
    };
    // Simulate retirement of the acknowledged delivery while retaining its receipt.
    agent.store.close_delivery(&agent_id, epoch, &read).await.map_err(code)?;
    assert_eq!(retire_closed(&read).execute(pool).await?.rows_affected(), 1);
    refresh(&mut replay, false)?;
    let replayed = agent.process(&replay).await.map_err(code)?;
    assert_eq!(replayed.signature, first.signature, "{:?}", replayed.error);
    assert_eq!(canonical(&replayed)?, canonical(&first)?);
    agent.store.close_delivery(&agent_id, epoch, &replay).await.map_err(code)?;
    assert_eq!(retire_closed(&replay).execute(pool).await?.rows_affected(), 1);
    replay.params["page_size"] = json!(2);
    refresh(&mut replay, false)?;
    let conflict = agent.process(&replay).await.map_err(code)?;
    assert_eq!(
        conflict.error.map(|e| e.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );

    let mut next = read.clone();
    next.params["cursor"] = json!(cursor);
    refresh(&mut next, true)?;
    let later = serde_json::to_value(&agent.process(&next).await.map_err(code)?.result)?;
    assert_eq!(later["events"][0]["source_revision"], "2");
    assert_eq!(later["watermark"], event_body["watermark"]);
    assert!(later["next_cursor"].is_null());

    let mut restricted = read.clone();
    restricted.params["include_restricted"] = json!(true);
    refresh(&mut restricted, true)?;
    let revealed = agent.process(&restricted).await.map_err(code)?;
    let body = serde_json::to_value(&revealed.result)?;
    assert_eq!(
        body["events"][0]["restricted"]["source_event_ref"],
        source[0].0
    );
    assert_eq!(
        body["events"][0]["restricted"]["evidence_ref"],
        json!(source[0].1)
    );
    agent.store.close_delivery(&agent_id, epoch, &restricted).await.map_err(code)?;
    assert_eq!(retire_closed(&restricted).execute(pool).await?.rows_affected(), 1);
    refresh(&mut restricted, false)?;
    assert_eq!(
        canonical(&agent.process(&restricted).await.map_err(code)?)?,
        canonical(&revealed)?,
    );
    let stored: (Vec<String>, Value) = sqlx::query_as(
        "SELECT a.revealed_field_classes,r.response
         FROM incident_evidence_read_audit a JOIN incident_evidence_page_receipts r USING(operation_id)
         WHERE a.operation_id=$1::uuid",
    )
    .bind(&restricted.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(stored.0, ["source_event_ref", "evidence_ref"]);
    assert!(stored.1["result"]["events"][0].get("restricted").is_none());

    // A pending HTTP recovery reconstructs the same signed body without using
    // the generic delivery path that retains private body bytes.
    let retry_only = |r: &Request| {
        sqlx::query(
            "UPDATE admin_result_delivery SET retry_at =
                     CASE WHEN request_id=$1::uuid THEN '-infinity'::timestamptz
                          ELSE clock_timestamp()+interval '1 hour' END
             WHERE retry_at <> 'infinity'",
        )
        .bind(r.request_id.clone())
    };
    retry_only(&restricted).execute(pool).await?;
    agent.reconcile().await.map_err(code)?;
    let deliveries = || -> Result<Vec<Value>, WireError> {
        Ok(agent
            .transport
            .calls
            .lock()
            .map_err(|_| "transport log")?
            .iter()
            .filter(|(route, _)| route == "results")
            .map(|(_, body)| body.clone())
            .collect())
    };
    let delivered = deliveries()?;
    assert_eq!(delivered, [serde_json::to_value(&revealed)?]);
    let closed_without_body: bool =
        sqlx::query_scalar("SELECT retry_at='infinity' AND body IS NULL FROM admin_result_delivery WHERE request_id=$1::uuid")
            .bind(&restricted.request_id)
            .fetch_one(pool)
            .await?;
    assert!(closed_without_body);

    // Leave a second restricted reply pending. Revocation prevents disclosure.
    refresh(&mut restricted, true)?;
    assert_eq!(
        agent.process(&restricted).await.map_err(code)?.status,
        Status::Succeeded
    );
    retry_only(&restricted).execute(pool).await?;
    sqlx::query("UPDATE incident_evidence_assignments SET restricted_allowed=false WHERE scope_ref=$1::uuid")
        .bind(SCOPE).execute(pool).await?;
    agent.reconcile().await.map_err(code)?;
    let after_revocation: Vec<_> = agent
        .transport
        .calls
        .lock()
        .map_err(|_| "transport log")?
        .iter()
        .filter(|(route, _)| route == "results")
        .map(|(_, body)| body.clone())
        .collect();
    assert_eq!(after_revocation, delivered);
    assert_eq!(retire_closed(&restricted).execute(pool).await?.rows_affected(), 1);
    refresh(&mut restricted, false)?;
    let refused = agent.process(&restricted).await.map_err(code)?;
    assert_eq!(refused.error.map(|e| e.code), Some(ErrorCode::AdmForbidden));
    refresh(&mut next, true)?;
    let stale = agent.process(&next).await.map_err(code)?;
    assert_eq!(stale.error.map(|e| e.code), Some(ErrorCode::CursorStale));

    let original_operation = read.admin_operation_id.clone();
    let mut rollback = read;
    refresh(&mut rollback, true)?;
    sqlx::raw_sql(
        "CREATE FUNCTION reject_incident_audit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'incident audit unavailable'; END $$;
         CREATE TRIGGER reject_incident_audit BEFORE INSERT ON incident_evidence_read_audit
         FOR EACH ROW EXECUTE FUNCTION reject_incident_audit()",
    )
    .execute(pool)
    .await?;
    assert_eq!(
        agent.process(&rollback).await.err(),
        Some(ErrorCode::AdmTargetUnavailable),
    );
    let committed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM admin_command_claims WHERE operation_id=$1::uuid)",
    )
    .bind(&rollback.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert!(!committed);

    sqlx::query("UPDATE incident_evidence_scopes SET enabled=false WHERE scope_ref=$1::uuid")
        .bind(SCOPE)
        .execute(pool)
        .await?;
    let (operation, _) =
        append_case_receipt(&mut agent, "Private receipt while timeline disabled").await?;
    let captured: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM incident_evidence_events WHERE source_operation_id=$1::uuid)",
    )
    .bind(operation)
    .fetch_one(pool)
    .await?;
    assert!(!captured);
    refresh(&mut rollback, true)?;
    let denied = agent.process(&rollback).await.map_err(code)?;
    assert_eq!(
        denied.error.map(|e| e.code),
        Some(ErrorCode::CaseScopeRequired)
    );
    sqlx::query("UPDATE incident_evidence_scopes SET enabled=true WHERE scope_ref=$1::uuid")
        .bind(SCOPE)
        .execute(pool)
        .await?;
    refresh(&mut rollback, true)?;
    let gap = agent.process(&rollback).await.map_err(code)?;
    assert_eq!(
        gap.error.map(|e| e.code),
        Some(ErrorCode::EvidenceCutIncomplete)
    );
    assert_elapsed_retention_purges_private_rows(pool, &original_operation).await
}

async fn wait_db_after(pool: &sqlx::PgPool, second: i64) -> Result<(), WireError> {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let ready: bool = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint > $1",
            )
            .bind(second)
            .fetch_one(pool)
            .await?;
            if ready {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await??;
    Ok(())
}

async fn assert_elapsed_retention_purges_private_rows(
    pool: &sqlx::PgPool,
    operation: &str,
) -> Result<(), WireError> {
    let mut tx = pool.begin().await?;
    tx.execute("SET LOCAL TIME ZONE 'America/New_York'").await?;
    // Deliberately bracket the elapsed cutoff while keeping these fixture rows
    // outside of the live timeline's capture sequence.
    let retained: Vec<(Uuid, bool)> = sqlx::query_as(
        "INSERT INTO incident_evidence_events(scope_ref,source_revision,evidence_epoch,
            occurred_at,source_operation_id,source_ledger_id,source_digest)
         SELECT scope_ref,source_revision+step,evidence_epoch,
            clock_timestamp()-make_interval(hours => 718+step::integer),
            gen_random_uuid(),gen_random_uuid(),sha256('retention fixture'::bytea)
         FROM incident_evidence_scopes CROSS JOIN generate_series(1,3,2) AS gs(step)
         WHERE scope_ref=$1::uuid
         RETURNING event_id, occurred_at >= clock_timestamp()-interval '720 hours'",
    )
    .bind(SCOPE)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE incident_evidence_page_receipts SET expires_at=clock_timestamp()-interval '1 minute'
         WHERE operation_id=$1::uuid",
    )
    .bind(operation)
    .execute(&mut *tx)
    .await?;
    tx.execute("SELECT incident_evidence_purge_expired()")
        .await?;
    assert_eq!(retained.len(), 2);
    for (event, should_keep) in retained {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM incident_evidence_events WHERE event_id=$1)",
        )
        .bind(event)
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(exists, should_keep);
    }
    let (audit, receipt): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT FROM incident_evidence_read_audit WHERE operation_id=$1::uuid),
                EXISTS(SELECT FROM incident_evidence_page_receipts WHERE operation_id=$1::uuid)",
    )
    .bind(operation)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!((audit, receipt), (true, false));
    tx.rollback().await?;
    Ok(())
}

async fn append_case_receipt(
    agent: &mut Agent<crate::tests::channel::FakeTransport, PostgresStore, SystemClock>,
    note: &str,
) -> Result<(String, Option<String>), WireError> {
    let mut command = super::sanctions::command(
        Operation::SanctionNotationAdd,
        json!({"world_id":WORLD,"character_id":CHARACTER}),
        json!({"note":note}),
    )?;
    command.reason.as_mut().ok_or("missing reason")?.ticket_ref = Some(CASE.into());
    sign_current(&mut command)?;
    let response = agent.process(&command).await.map_err(code)?;
    assert_eq!(response.status, Status::Succeeded, "{:?}", response.error);
    Ok((command.admin_operation_id, response.game_ledger_id))
}

async fn assert_missing_scope(
    agent: &mut crate::channel::Agent<
        crate::tests::channel::FakeTransport,
        PostgresStore,
        SystemClock,
    >,
    template: &Request,
) -> Result<(), WireError> {
    let mut other = template.clone();
    other.params["case_id"] = json!(Uuid::now_v7().to_string());
    refresh(&mut other, true)?;
    let refused = agent.process(&other).await.map_err(code)?;
    assert_eq!(
        refused.error.map(|e| e.code),
        Some(ErrorCode::CaseScopeRequired)
    );
    Ok(())
}
