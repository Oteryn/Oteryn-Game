use super::read_executors::{ACCOUNT, CHARACTER, WORLD, fixture};
use super::sanctions::{fenced, session};
use super::*;
use crate::{
    channel::{Agent, SystemClock, Transport},
    config::EnvironmentTrust,
    policy::{Environment, OperationPolicy},
};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

const APPROVER: &str = "independent-staff-reviewer";

#[derive(Clone, Default)]
struct StaffPlatform {
    results: Arc<Mutex<Vec<Value>>>,
}
impl Transport for StaffPlatform {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, ErrorCode> {
        match endpoint {
            "hello" => Ok(json!({
                "operations": body["operations"],
                "result_schema_revisions": [1, 2],
            })),
            "results" => {
                let mut results = self.results.lock().map_err(|_| ErrorCode::AdmInternal)?;
                results.push(body);
                let status = if results.len() == 1 { "retry" } else { "recorded" };
                Ok(json!({ "status": status }))
            }
            _ => Err(ErrorCode::AdmUnknownOperation),
        }
    }
}

type StaffAgent = Agent<StaffPlatform, PostgresStore, SystemClock>;

#[test]
fn postgres_staff_executors_warn_note_namelock_ban_unban_and_replay() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(character_staff)
}

#[test]
fn postgres_staff_account_handoff_and_legacy_aliases_publish_pending_only() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(account_staff)
}

async fn agent(pool: &sqlx::PgPool) -> Result<StaffAgent, WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    let base = crate::tests::channel::agent()?;
    let mut config = base.config;
    let mut policy = base.policy;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[23; 32]);
    let now = OffsetDateTime::now_utc();
    config.worlds = vec![WORLD.into()];
    config.negotiate_wire_versions = true;
    config.environment_trust = Some(EnvironmentTrust {
        environment: Environment::Test,
        public_key: result_key.verifying_key(),
        not_before: (now - Duration::hours(1)).unix_timestamp(),
        not_after: (now + Duration::hours(1)).unix_timestamp(),
    });
    policy.environment = Some(Environment::Test);
    for signer in &mut policy.signers {
        signer.not_before = (now - Duration::hours(1)).format(&Rfc3339)?;
        signer.not_after = (now + Duration::hours(1)).format(&Rfc3339)?;
    }
    let mut grants = Vec::new();
    for op in Operation::ALL.into_iter().filter(|op| op.is_sanction_write()) {
        policy.operations.insert(op.name().into(), OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        });
        for character in [Some(CHARACTER), None] {
            for actor in ["a-17", APPROVER] {
                grants.push(json!({
                    "admin_id": actor, "operation": op.name(), "version": 1,
                    "permission": op.permission(),
                    "target": {
                        "world_id": WORLD, "node_id": null,
                        "character_id": character, "account_ref": ACCOUNT
                    }
                }));
            }
        }
    }
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_admin_replace_effect_authority('test',1,$1)"
    ).bind(json!(grants)).fetch_one(pool).await?);
    for route in [format!("world/{WORLD}"), "global".into()] {
        assert!(sqlx::query_scalar::<_, bool>(
            "SELECT game_admin_set_effect_owner($1,'test-agent',1)"
        ).bind(route).fetch_one(pool).await?);
    }
    let writer = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|conn, _| Box::pin(async move {
            sqlx::query("SET ROLE oteryn_game_admin_agent").execute(conn).await?;
            Ok(())
        }))
        .connect_with(pool.connect_options().as_ref().clone()).await?;
    let mut agent = Agent::new(
        config, policy, StaffPlatform::default(), None,
        PostgresStore { pool: writer }, SystemClock, result_key,
    );
    agent.hello().await.map_err(code)?;
    Ok(agent)
}

fn delivery(request: &mut Request) -> Result<(), WireError> {
    let id = uuid::Uuid::now_v7();
    request.request_id = id.to_string();
    request.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
    resign(request)
}

fn staff_request(
    operation: Operation,
    revision: i64,
    sanction: &str,
    character: Option<&str>,
    expiry: Option<Value>,
) -> Result<Request, WireError> {
    let mut r = request()?;
    let now = OffsetDateTime::now_utc();
    r.admin_operation_id = uuid::Uuid::now_v7().to_string();
    r.kind = Kind::Command;
    r.operation = operation.name().into();
    r.risk_class = if operation == Operation::StaffBan && expiry == Some(Value::Null) {
        RiskClass::R4
    } else {
        RiskClass::R3
    };
    r.target = Target {
        account_ref: Some(ACCOUNT.into()),
        character_id: character.map(str::to_owned),
        world_id: Some(WORLD.into()),
        node_id: None,
    };
    r.issued_at = now.format(&Rfc3339)?;
    r.expires_at = (now + Duration::minutes(4)).format(&Rfc3339)?;
    r.actor.permission = operation.permission().into();
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.reason = Some(Reason {
        code: "RULE01".into(),
        text: "Please follow the game rules.".into(),
        ticket_ref: Some("staff-case-64".into()),
    });
    r.params = json!({
        "sanction_id": sanction, "sanction_revision": revision,
        "evidence_refs": ["case-evidence"]
    });
    if let Some(expiry) = expiry {
        r.params["expires_at"] = expiry;
    }
    delivery(&mut r)?;
    Ok(r)
}

async fn assert_result(
    agent: &mut StaffAgent,
    request: &Request,
    kind: StaffResultKind,
) -> Result<Response, WireError> {
    let receipt = agent.process(request).await.map_err(code)?;
    assert_eq!(receipt.status, Status::Succeeded, "{:?}", receipt.error);
    assert!(matches!(&receipt.result, Some(OperationResult::Staff(result)) if result.staff_result == kind));
    Ok(receipt)
}

async fn assert_blocked(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let denial = session(pool, CHARACTER, WORLD).await.err().ok_or("blocked character admitted")?;
    assert_eq!(denial.as_database_error().map(|e| e.message()), Some("admission fenced by enforcement decision"));
    Ok(())
}

async fn terminal(pool: &sqlx::PgPool, id: &str) -> Result<(), WireError> {
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE game_session_id=$1::uuid")
        .bind(id).execute(pool).await?;
    Ok(())
}

async fn character_staff(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::*;
    use StaffResultKind::*;
    let mut agent = agent(pool).await?;
    let char = Some(CHARACTER);
    let warning = staff_request(StaffWarning, 1, "warn", char, None)?;
    let wrong_risk = Request { risk_class: RiskClass::R2, ..warning.clone() };
    let mut wrong_risk = wrong_risk;
    delivery(&mut wrong_risk)?;
    let denied = agent.process(&wrong_risk).await;
    if let Ok(denied) = denied {
        assert_eq!(denied.error.map(|e| e.code), Some(ErrorCode::AdmRiskClassMismatch));
    } else {
        assert_eq!(denied.err(), Some(ErrorCode::AdmTargetUnavailable));
    }
    let first = assert_result(&mut agent, &warning, WarningRecorded).await?;
    let replay = agent.process(&warning).await.map_err(code)?;
    assert_eq!(canonical(&first)?, canonical(&replay)?);
    let mut conflict = warning.clone();
    conflict.params["sanction_revision"] = json!(2);
    delivery(&mut conflict)?;
    let rejected = agent.process(&conflict).await.map_err(code)?;
    assert_eq!(rejected.error.map(|e| e.code), Some(ErrorCode::AdmIdempotencyConflict));
    let note = staff_request(StaffNotation, 2, "note", None, None)?;
    assert_result(&mut agent, &note, NotationRecorded).await?;
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT profile,decision_revision FROM game_platform_enforcement_streams
         WHERE admin_staff_action IS NOT NULL ORDER BY decision_revision"
    ).fetch_all(pool).await?;
    assert_eq!(rows, [("STAFF_WARNING".into(),1),("NOTATION".into(),2)]);
    let live = session(pool, CHARACTER, WORLD).await?;
    let lock = staff_request(StaffNamelock, 3, "name", char, Some(Value::Null))?;
    assert_result(&mut agent, &lock, Namelocked).await?;
    assert!(fenced(pool, &live).await?);
    terminal(pool, &live).await?;
    assert_blocked(pool).await?;
    let unlock = staff_request(StaffUnban, 4, "name", char, None)?;
    assert_result(&mut agent, &unlock, Unbanned).await?;
    let admitted = session(pool, CHARACTER, WORLD).await?;
    terminal(pool, &admitted).await?;

    let expiry = (OffsetDateTime::now_utc() + Duration::minutes(20)).format(&Rfc3339)?;
    let ban = staff_request(StaffBan, 5, "temp", char, Some(json!(expiry)))?;
    assert_result(&mut agent, &ban, TemporaryBan).await?;
    assert_blocked(pool).await?;
    let lift = staff_request(StaffUnban, 6, "temp", char, None)?;
    assert_result(&mut agent, &lift, Unbanned).await?;
    let admitted = session(pool, CHARACTER, WORLD).await?;
    terminal(pool, &admitted).await?;

    let permanent = staff_request(StaffBan, 7, "permanent", char, Some(Value::Null))?;
    let permanent = approve(pool, &mut agent, permanent).await?;
    assert_result(&mut agent, &permanent, PermanentBan).await?;
    assert_blocked(pool).await?;
    let lift = staff_request(StaffUnban, 8, "permanent", char, None)?;
    assert_result(&mut agent, &lift, Unbanned).await?;
    session(pool, CHARACTER, WORLD).await?;
    Ok(())
}

async fn approve(
    pool: &sqlx::PgPool,
    agent: &mut StaffAgent,
    mut execution: Request,
) -> Result<Request, WireError> {
    let mut preview = execution.clone();
    preview.admin_operation_id = uuid::Uuid::now_v7().to_string();
    preview.dry_run = true;
    delivery(&mut preview)?;
    let projected = agent.process(&preview).await.map_err(code)?;
    assert_eq!(projected.status, Status::Succeeded, "{:?}", projected.error);
    assert!(projected.result.is_none());
    let digest = projected.dry_run_preview.ok_or("missing preview")?.digest;

    let evidence_time = OffsetDateTime::now_utc().format(&Rfc3339)?;
    let approval = Approval {
        admin_id: APPROVER.into(),
        approval_id: uuid::Uuid::now_v7().to_string(),
        approved_at: evidence_time.clone(),
    };
    let evidence = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: approval.approval_id.clone(),
        operation_id: execution.admin_operation_id.clone(),
        requester: execution.actor.admin_id.clone(),
        approver: approval.admin_id.clone(),
        approved_at: evidence_time.clone(),
        approver_step_up_at: evidence_time,
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: digest.clone(),
    };
    assert!(sqlx::query_scalar::<_, bool>("SELECT game_admin_record_effect_approval($1)")
        .bind(serde_json::to_value(evidence)?).fetch_one(pool).await?);
    execution.issued_at = OffsetDateTime::now_utc().format(&Rfc3339)?;
    execution.actor.step_up_at = Some(execution.issued_at.clone());
    execution.params["preview_digest"] = json!(digest);
    execution.approvals = vec![approval];
    delivery(&mut execution)?;
    Ok(execution)
}

async fn account_staff(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::*;
    let mut agent = agent(pool).await?;
    let live = session(pool, CHARACTER, WORLD).await?;
    let expiry = (OffsetDateTime::now_utc() + Duration::minutes(20)).format(&Rfc3339)?;
    let staff = staff_request(StaffBan, 1, "account-ban", None, Some(json!(expiry)))?;
    agent.deliver(json!([&staff])).await.map_err(code)?;
    let original = agent.transport.results.lock().map_err(|_| "results poisoned")?[0].clone();
    assert!(is_platform_account_pending(&original));
    let receipt = ResultSchemaRevision::V2.decode(original.clone(), &agent.signing_key.verifying_key())?;
    assert_eq!(receipt.status, Status::InProgress);
    assert!(receipt.result.is_none() && receipt.completed_at.is_none());
    sqlx::query("UPDATE admin_result_delivery SET retry_at=clock_timestamp() WHERE request_id=$1::uuid")
        .bind(&staff.request_id).execute(pool).await?;
    agent.reconcile().await.map_err(code)?;
    let replay = agent.transport.results.lock().map_err(|_| "results poisoned")?[1].clone();
    assert_eq!(canonical(&original)?, canonical(&replay)?);

    let lift = staff_request(StaffUnban, 2, "account-ban", None, None)?;
    let pending = agent.process(&lift).await.map_err(code)?;
    assert_eq!(pending.status, Status::InProgress, "{:?}", pending.error);
    let permanent = staff_request(StaffBan, 3, "account-permanent", None, Some(Value::Null))?;
    let permanent = approve(pool, &mut agent, permanent).await?;
    assert_eq!(agent.process(&permanent).await.map_err(code)?.status, Status::InProgress);
    let now_ms = i64::try_from(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)?;
    let mut legacy = staff_request(SanctionBanAccount, 4, "ignored", None, None)?;
    let stream = uuid::Uuid::now_v7().to_string();
    legacy.params = json!({
        "operation_id": legacy.admin_operation_id, "sanction_stream_id": stream,
        "decision_revision": 1, "effective_at_ms": now_ms, "expires_at_ms": now_ms + 60_000
    });
    resign(&mut legacy)?;
    assert_eq!(agent.process(&legacy).await.map_err(code)?.status, Status::InProgress);
    let mut revoke = staff_request(SanctionRevoke, 5, "ignored", None, None)?;
    revoke.params = json!({
        "operation_id": revoke.admin_operation_id, "sanction_stream_id": stream,
        "decision_revision": 2, "prior_decision_revision": 1, "profile": "ban_account"
    });
    resign(&mut revoke)?;
    assert_eq!(agent.process(&revoke).await.map_err(code)?.status, Status::InProgress);
    assert!(!fenced(pool, &live).await?);
    terminal(pool, &live).await?;
    session(pool, CHARACTER, WORLD).await?;
    let rows: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE profile='ACCOUNT_BAN_REQUEST' AND state='PENDING'),
                count(*) FILTER (WHERE profile='BAN_ACCOUNT')
         FROM game_platform_enforcement_streams"
    ).fetch_one(pool).await?;
    assert_eq!(rows, (3,0));
    Ok(())
}
