use super::*;
use crate::{
    channel::{Agent, SystemClock, Transport},
    config::EnvironmentTrust,
    policy::{Environment, OperationPolicy},
    store::MigrationRoute,
    tests::channel,
};
use serde_json::Value;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const DATABASE: &str = "game-eu1";
const WINDOW: &str = "adm-g18-test-window";
const APPROVER: &str = "a-2";
const WORLD: &str = "019a5620-0000-7000-8000-000000000012";
const EMPTY_WORLD: &str = "019a5620-0000-7000-8000-000000000013";

#[derive(Clone, Default)]
struct Results(Arc<Mutex<Vec<Value>>>);

impl Transport for Results {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, ErrorCode> {
        if endpoint == "hello" {
            return Ok(json!({"operations":[{"operation":"db.migrations.apply","version":1}],"result_schema_revisions":[1]}));
        }
        assert_eq!(endpoint, "results");
        self.0
            .lock()
            .map_err(|_| ErrorCode::AdmInternal)?
            .push(body);
        Ok(json!({"status":"recorded"}))
    }
}

#[test]
fn postgres_adm_g18_migrations_through_signed_agent_caller() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_optional(cases)
}

fn command(dry_run: bool) -> Result<Request, WireError> {
    let mut r = request()?;
    let issued = OffsetDateTime::now_utc();
    delivery(&mut r);
    r.admin_operation_id = uuid::Uuid::now_v7().to_string();
    r.issued_at = issued.format(&Rfc3339)?;
    r.expires_at = (issued + time::Duration::minutes(5)).format(&Rfc3339)?;
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.actor.permission = Operation::DbMigrationsApply.permission().into();
    r.operation = Operation::DbMigrationsApply.name().into();
    r.kind = Kind::Command;
    r.dry_run = dry_run;
    r.risk_class = RiskClass::R4;
    r.reason = Some(Reason {
        code: "RECOVERY_DRILL".into(),
        text: "Apply pinned recovery drill migrations".into(),
        ticket_ref: Some("RECOVERY-1".into()),
    });
    r.params = json!({"database_id":DATABASE,"maintenance_window_id":WINDOW});
    resign(&mut r)?;
    Ok(r)
}

fn delivery(r: &mut Request) {
    let id = uuid::Uuid::now_v7();
    r.request_id = id.to_string();
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
}

async fn approve(
    pool: &sqlx::PgPool,
    mut r: Request,
    preview_digest: &str,
) -> Result<Request, WireError> {
    r.params["preview_digest"] = json!(preview_digest);
    r.approvals = vec![Approval {
        admin_id: APPROVER.into(),
        approved_at: r.issued_at.clone(),
        approval_id: uuid::Uuid::now_v7().to_string(),
    }];
    let approval = &r.approvals[0];
    let proof = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: approval.approval_id.clone(),
        operation_id: r.admin_operation_id.clone(),
        requester: r.actor.admin_id.clone(),
        approver: approval.admin_id.clone(),
        approved_at: approval.approved_at.clone(),
        approver_step_up_at: approval.approved_at.clone(),
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: preview_digest.into(),
    };
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(sqlx::types::Json(proof))
        .fetch_one(pool)
        .await?;
    assert!(saved);
    resign(&mut r)?;
    Ok(r)
}

#[track_caller]
fn refusal(response: Response, code: ErrorCode) {
    assert_eq!(response.error.map(|detail| detail.code), Some(code));
    assert!(response.result.is_none());
}

async fn cases(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    // Restore one late reversible DDL addition to its genuine pre-migration
    // state. The production caller must restore both the schema and its ledger.
    sqlx::raw_sql(
        "DROP FUNCTION game_consumable_route_receipt(uuid,numeric,uuid,bytea,bigint,bytea);
         ALTER TABLE game_item_fluid_transitions DROP COLUMN wire_intent, DROP COLUMN original_fence;
         ALTER TABLE game_character_concoction_effects DROP COLUMN wire_intent, DROP COLUMN original_fence;
         DELETE FROM _sqlx_migrations WHERE version = 3622;",
    )
    .execute(pool)
    .await?;
    let suffix = uuid::Uuid::now_v7().simple();
    let role = format!("g18_migrator_{suffix}");
    let password = uuid::Uuid::now_v7().simple();
    let expiration = (OffsetDateTime::now_utc() + time::Duration::minutes(20)).format(&Rfc3339)?;
    let directory = PathBuf::from(format!("/tmp/adm-g18-qualification-{suffix}"));
    std::fs::DirBuilder::new().mode(0o700).create(&directory)?;
    let file = directory.join("credential.json");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)?
        .write_all(&serde_json::to_vec(
            &json!({"username": role, "password": password.to_string()}),
        )?)?;
    let connection = pool.connect_options();
    let database = connection.get_database().ok_or("missing fixture database")?;
    assert!(database.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'));
    let result = async {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE ROLE {role} LOGIN PASSWORD '{password}' VALID UNTIL '{expiration}';
             GRANT CONNECT ON DATABASE {database} TO {role};
             GRANT oteryn_game_admin_agent TO {role};
             GRANT USAGE, CREATE ON SCHEMA public TO {role};
             GRANT SELECT, INSERT, UPDATE ON _sqlx_migrations TO {role};
             GRANT SELECT, UPDATE ON admin_g18_maintenance_windows, game_durability_reconnect_sessions,
                 admin_world_admission, game_runtime_scope_assignments, game_character_roots TO {role};
             GRANT INSERT ON admin_g18_migration_window_receipts TO {role};
             ALTER TABLE game_item_fluid_transitions OWNER TO {role};
             ALTER TABLE game_character_concoction_effects OWNER TO {role};"
        )))
        .execute(pool)
        .await?;
        commands(pool, file.clone()).await
    }
    .await;
    std::fs::remove_file(file)?;
    std::fs::remove_dir(directory)?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP OWNED BY {role} CASCADE; DROP ROLE {role};"
    )))
    .execute(pool)
    .await?;
    result
}

async fn commands(pool: &sqlx::PgPool, credential_file: PathBuf) -> Result<(), WireError> {
    sqlx::query("INSERT INTO admin_world_admission VALUES ($1::uuid,'maintenance',$1::uuid)")
        .bind(WORLD)
        .execute(pool)
        .await?;
    let closes: String = sqlx::query_scalar(
        "INSERT INTO admin_g18_maintenance_windows
         VALUES ($1, $2, clock_timestamp()-interval '1 minute',clock_timestamp()+interval '10 minutes')
         RETURNING closes_at::text",
    )
    .bind(WINDOW).bind(DATABASE).fetch_one(pool).await?;

    let preview = command(true)?;
    let grants: Vec<Value> = [preview.actor.admin_id.as_str(), APPROVER]
        .into_iter()
        .map(|admin| {
            json!({
                "admin_id":admin,"operation":preview.operation,"version":1,
                "permission":preview.actor.permission,
                "target":{"database_id":DATABASE,"maintenance_window_id":WINDOW}
            })
        })
        .collect();
    let baseline = channel::agent()?;
    let mut config = baseline.config;
    config.worlds = vec![WORLD.into(), EMPTY_WORLD.into()];
    config.negotiate_wire_versions = true;
    config.adm_g18_migrations = Some(MigrationRoute {
        database_id: DATABASE.into(),
        credential_file,
    });
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[12; 32]);
    let now = OffsetDateTime::now_utc().unix_timestamp();
    config.environment_trust = Some(EnvironmentTrust {
        environment: Environment::Test,
        public_key: signing_key.verifying_key(),
        not_before: now - 60,
        not_after: now + 3600,
    });
    let mut policy = baseline.policy;
    policy.environment = Some(Environment::Test);
    let clock = OffsetDateTime::now_utc();
    let signer = policy.signers.first_mut().ok_or("missing test signer")?;
    signer.not_before = (clock - time::Duration::minutes(1)).format(&Rfc3339)?;
    signer.not_after = (clock + time::Duration::minutes(30)).format(&Rfc3339)?;
    policy.operations.insert(
        preview.operation.clone(),
        OperationPolicy {
            min_risk_class: RiskClass::R4,
            allowed_permissions: [preview.actor.permission.clone()].into(),
            worlds: [WORLD.to_owned(), EMPTY_WORLD.to_owned()].into(),
        },
    );
    sqlx::query("SELECT game_admin_replace_effect_authority('test',1,$1)")
        .bind(sqlx::types::Json(grants))
        .execute(pool)
        .await?;
    sqlx::query("SELECT game_admin_set_effect_owner('global',$1,1)")
        .bind(&config.agent_id)
        .execute(pool)
        .await?;
    let transport = Results::default();
    let mut agent = Agent::new(
        config,
        policy,
        transport.clone(),
        None,
        PostgresStore { pool: pool.clone() },
        SystemClock,
        signing_key,
    );

    agent.hello().await.map_err(code)?;
    refusal(
        agent.process(&command(true)?).await.map_err(code)?,
        ErrorCode::AdmPreconditionFailed,
    );
    sqlx::query("INSERT INTO admin_world_admission VALUES ($1::uuid,'maintenance',$1::uuid)")
        .bind(EMPTY_WORLD)
        .execute(pool)
        .await?;
    let unscoped_world: uuid::Uuid = uuid::Uuid::now_v7();
    for state in ["open", "closed", "maintenance"] {
        sqlx::query("INSERT INTO admin_world_admission VALUES($1,$2,$1) ON CONFLICT (world_id) DO UPDATE SET state=EXCLUDED.state")
            .bind(unscoped_world).bind(state).execute(pool).await?;
        let response = agent.process(&command(true)?).await.map_err(code)?;
        refusal(response, if state == "maintenance" { ErrorCode::AdmForbidden } else { ErrorCode::AdmPreconditionFailed });
    }
    sqlx::query("DELETE FROM admin_world_admission WHERE world_id=$1").bind(unscoped_world).execute(pool).await?;

    let mut bad = command(true)?;
    bad.params["extra"] = json!(true);
    resign(&mut bad)?;
    refusal(
        agent.process(&bad).await.map_err(code)?,
        ErrorCode::AdmInvalidParams,
    );

    let dry_run = agent.process(&preview).await.map_err(code)?;
    assert_eq!(dry_run.status, Status::Succeeded, "{:?}", dry_run.error);
    assert!(dry_run.result.is_none());
    let approved_digest = dry_run.dry_run_preview.ok_or("missing preview")?.digest;

    let mut unauthorized = command(false)?;
    unauthorized.params["preview_digest"] = json!(approved_digest);
    unauthorized.approvals = vec![Approval {
        admin_id: APPROVER.into(),
        approved_at: unauthorized.issued_at.clone(),
        approval_id: "absent".into(),
    }];
    resign(&mut unauthorized)?;
    refusal(
        agent.process(&unauthorized).await.map_err(code)?,
        ErrorCode::AdmForbidden,
    );

    let stale = approve(pool, command(false)?, &approved_digest).await?;
    sqlx::query("UPDATE admin_world_admission SET revision = uuidv7()")
        .execute(pool)
        .await?;
    refusal(
        agent.process(&stale).await.map_err(code)?,
        ErrorCode::AdmPreviewStale,
    );
    sqlx::query("UPDATE admin_world_admission SET revision = world_id")
        .execute(pool)
        .await?;

    let expired = approve(pool, command(false)?, &approved_digest).await?;
    sqlx::query("UPDATE admin_g18_maintenance_windows SET closes_at=clock_timestamp()")
        .execute(pool)
        .await?;
    refusal(
        agent.process(&expired).await.map_err(code)?,
        ErrorCode::AdmExpired,
    );
    sqlx::query("UPDATE admin_g18_maintenance_windows SET closes_at=$1::text::timestamptz")
        .bind(closes)
        .execute(pool)
        .await?;

    let execution = approve(pool, command(false)?, &approved_digest).await?;
    let result = agent.process(&execution).await.map_err(code)?;
    assert_eq!(result.status, Status::Succeeded, "{:?}", result.error);
    assert!(matches!(
        result.result,
        Some(OperationResult::DbMigrationsApply(ApplyMigrationsResult {
            applied_count: 1,
            ..
        }))
    ));
    let proof: (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT FROM _sqlx_migrations WHERE version=3622 AND success),
                EXISTS (SELECT FROM admin_g18_migration_window_receipts WHERE operation_id=$1::uuid)",
    )
    .bind(&execution.admin_operation_id).fetch_one(pool).await?;
    assert_eq!(proof, (true, true));
    assert_eq!(
        agent.process(&execution).await.map_err(code)?.signature,
        result.signature
    );

    let mut conflicting = execution.clone();
    delivery(&mut conflicting);
    conflicting.params["maintenance_window_id"] = json!("another-window");
    resign(&mut conflicting)?;
    agent.deliver(json!([&conflicting])).await.map_err(code)?;
    let mut delivered = transport.0.lock().map_err(|_| "result mutex")?;
    assert_eq!(delivered.len(), 1);
    let delivered = delivered.pop().ok_or("missing conflict response")?;
    assert_eq!(delivered["request_id"], conflicting.request_id);
    refusal(
        serde_json::from_value(delivered)?,
        ErrorCode::AdmIdempotencyConflict,
    );
    Ok(())
}
