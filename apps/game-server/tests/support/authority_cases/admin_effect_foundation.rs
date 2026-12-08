use crate::bestiary_postgres_harness as fixture;
use oteryn_gameplay_durability::admin_effects::{
    Attempt, AttemptError, AuthorityError, EffectLedgerRead, EffectStageDecision,
    EffectStageExecution, admit_effect_job, authorize_effect, begin_effect_stage,
    commit_effect_stage, lock_effect_attempt, read_effect_ledger, record_effect_attempt,
    register_effect_attempt, store_effect_preview,
};
use serde_json::{Value, json};
use sqlx::types::Json;

#[test]
fn adm4_authority_snapshot_install_is_absent() -> fixture::TestResult {
    run_case_with_migration_cutoff("adm4_authority_disabled", Some(3687), async |pool| {
        let (revision, inert, install_absent): (i64, bool, bool) = sqlx::query_as(
            "SELECT revision,
                    environment IS NULL AND grants = '[]'::jsonb,
                    to_regprocedure('game_admin_replace_effect_authority(text,bigint,jsonb)') IS NULL
             FROM admin_effect_authority WHERE singleton",
        )
        .fetch_one(pool)
        .await?;
        assert_eq!((revision, inert, install_absent), (0, true, true));
        let Err(error) = sqlx::query(
            "UPDATE admin_effect_authority SET revision=1, environment='staging' WHERE singleton",
        )
        .execute(pool)
        .await
        else {
            return Err("revision zero must be enforced by the schema".into());
        };
        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("23514")
        );
        let owner_installed: bool =
            sqlx::query_scalar("SELECT game_admin_set_effect_owner('global','test-agent',1)")
                .fetch_one(pool)
                .await?;
        assert!(!owner_installed);
        Ok(())
    })
}

#[test]
fn admin_effect_current_grants_are_fenced_until_commit() -> fixture::TestResult {
    run_case("admin_effect_authority", exercise)
}

#[test]
fn admin_effect_attempt_is_immutable_and_fenced_by_the_route_epoch() -> fixture::TestResult {
    run_case("admin_effect_attempt", exercise_attempts)
}

fn run_case(
    tag: &'static str,
    case: impl AsyncFnOnce(&sqlx::PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    run_case_with_migration_cutoff(tag, None, case)
}

fn run_case_with_migration_cutoff(
    tag: &'static str,
    cutoff: Option<i64>,
    case: impl AsyncFnOnce(&sqlx::PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    if let Some(cutoff) = cutoff {
                        let migrations = oteryn_gameplay_durability::GAME_MIGRATOR
                            .iter()
                            .take_while(|migration| migration.version <= cutoff)
                            .cloned()
                            .collect();
                        let migrator = sqlx::migrate::Migrator::with_migrations(migrations);
                        let database = fixture::Database::create(admin, tag, &migrator).await?;
                        let result = async {
                            let pool = sqlx::PgPool::connect(&database.url).await?;
                            let result = async {
                                case(&pool).await?;
                                oteryn_gameplay_durability::GAME_MIGRATOR.run(&pool).await?;
                                install(&pool, 1, json!([])).await?;
                                eprintln!("ADMIN_PG_EXECUTED: verified revision-zero foundation and forward activation");
                                Ok(())
                            }
                            .await;
                            pool.close().await;
                            result
                        }
                        .await;
                        database.cleanup().await?;
                        return result;
                    }
                    let harness = fixture::Harness::create(admin, tag, true).await?;
                    let result = case(&harness.pool).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "admin authority test thread panicked")?
        .map_err(Into::into)
}

async fn install(pool: &sqlx::PgPool, revision: i64, grants: Value) -> fixture::TestResult {
    let changed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(revision)
            .bind(Json(grants))
            .fetch_one(pool)
            .await?;
    assert!(changed);
    Ok(())
}

async fn exercise(pool: &sqlx::PgPool) -> fixture::TestResult {
    let target = json!({
        "world_id":"00000000-0000-0000-0000-000000000111",
        "node_id":null, "account_ref":null, "character_id":null
    });
    let request_id = "0197b300-8000-7000-8000-000000000011";
    let request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":request_id,"admin_operation_id":"0197b300-8000-7000-8000-000000000012",
        "actor":{"admin_id":"requester","permission":"game.world.config"},
        "approvals":[],"risk_class":"R3","dry_run":false,
        "issued_at":"2000-01-01T00:00:00Z","expires_at":"2099-01-01T00:00:00Z",
        "target":target
    });
    let grant = |actor| {
        json!({
            "admin_id":actor,"operation":"world.state.set","version":1,
            "permission":"game.world.config","target":target
        })
    };
    let targets = [target.clone()];
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;

    install(pool, 2, json!([grant("requester"), grant("approver")])).await?;
    for (skew, allowed) in [(25_i32, true), (35, false)] {
        let mut skewed = request.clone();
        skewed["issued_at"] = sqlx::query_scalar(
            "SELECT to_jsonb(clock_timestamp() + make_interval(secs => $1::int))",
        )
        .bind(skew)
        .fetch_one(pool)
        .await?;
        let mut tx = pool.begin().await?;
        let result = authorize_effect(&mut tx, &skewed, &targets).await;
        if allowed {
            result.map_err(fixture::debug)?;
        } else {
            assert!(matches!(result, Err(AuthorityError::Expired)));
        }
        tx.rollback().await?;
    }
    let mut tx = pool.begin().await?;
    let mut foreign = target.clone();
    foreign["world_id"] = json!("00000000-0000-0000-0000-000000000112");
    assert!(matches!(
        authorize_effect(&mut tx, &request, &[foreign]).await,
        Err(AuthorityError::Forbidden)
    ));
    authorize_effect(&mut tx, &request, &targets)
        .await
        .map_err(fixture::debug)?;

    let mut control = pool.begin().await?;
    let blocked = sqlx::query("SELECT singleton FROM admin_effect_authority FOR UPDATE NOWAIT")
        .fetch_one(&mut *control)
        .await;
    assert!(
        matches!(blocked, Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("55P03"))
    );
    control.rollback().await?;
    tx.commit().await?;
    let checked: i64 = sqlx::query_scalar(
        "SELECT authority_revision FROM admin_effect_authorization_audit WHERE request_id=$1::uuid",
    )
    .bind(request_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(checked, 2);

    install(pool, 3, json!([grant("approver")])).await?;
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;
    Ok(())
}

async fn exercise_attempts(pool: &sqlx::PgPool) -> fixture::TestResult {
    let mut request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":"0197b300-8000-7000-8000-000000000021",
        "admin_operation_id":"0197b300-8000-7000-8000-000000000022","target":{}
    });
    install(pool, 1, json!([])).await?;
    let owner = |agent, epoch| {
        sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner('global',$1,$2)")
            .bind(agent)
            .bind(epoch)
            .fetch_one(pool)
    };
    assert!(owner("agent-1", 1_i64).await?);
    let mut tx = pool.begin().await?;
    let digest = "A".repeat(43);
    let register = register_effect_attempt;
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-1", 1).await,
        Ok(Attempt::Registered)
    ));
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-1", 1).await,
        Ok(Attempt::Registered)
    ));
    assert!(matches!(
        register(&mut tx, &request, &"B".repeat(43), "agent-1", 1).await,
        Err(AttemptError::Conflict)
    ));
    record_effect_attempt(&mut tx, &request, "agent-1", &json!({"request_id":request["request_id"],"admin_operation_id":request["admin_operation_id"]})).await.map_err(fixture::debug)?;
    tx.commit().await?;

    let mut tx = pool.begin().await?;
    assert!(matches!(
        lock_effect_attempt(&mut tx, &request, "agent-1").await,
        Ok(Attempt::Recorded)
    ));
    tx.rollback().await?;
    assert!(owner("agent-2", 2_i64).await?);

    let mut tx = pool.begin().await?;
    assert!(matches!(
        lock_effect_attempt(&mut tx, &request, "agent-1").await,
        Err(AttemptError::Superseded)
    ));
    request["request_id"] = json!("0197b300-8000-7000-8000-000000000023");
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-2", 2).await,
        Ok(Attempt::ConflictRecorded)
    ));
    tx.rollback().await?;
    Ok(())
}

#[test]
fn r4_effect_requires_active_independent_approval_of_exact_preview() -> fixture::TestResult {
    run_case("admin_effect_approval", exercise_approval)
}

async fn exercise_approval(pool: &sqlx::PgPool) -> fixture::TestResult {
    let target = json!({"world_id":null,"node_id":null,"account_ref":null,"character_id":null});
    let grant = |actor| {
        json!({
            "admin_id":actor,"operation":"world.state.set","version":1,
            "permission":"game.world.config","target":target
        })
    };
    let targets = [target.clone()];
    install(pool, 1, json!([grant("requester"), grant("approver")])).await?;
    sqlx::query("SELECT game_admin_set_effect_owner('global','agent',1)")
        .execute(pool)
        .await?;
    let issued: String = sqlx::query_scalar("SELECT clock_timestamp()::text")
        .fetch_one(pool)
        .await?;
    let expires: String =
        sqlx::query_scalar("SELECT (clock_timestamp()+interval '5 minutes')::text")
            .fetch_one(pool)
            .await?;
    let preview_request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":"0197b300-8000-7000-8000-000000000031",
        "admin_operation_id":"0197b300-8000-7000-8000-000000000032",
        "actor":{"admin_id":"requester","permission":"game.world.config","step_up_at":issued},
        "approvals":[],"risk_class":"R4","dry_run":true,
        "reason":{"code":"TEST","text":"maintenance","ticket_ref":"case-1"},
        "issued_at":issued,"expires_at":expires,"target":target,"params":{"state":"maintenance"}
    });
    let intent = "A".repeat(43);
    let artifact = json!({
        "contract":"oteryn.admin-effect-preview.v1","operation":"world.state.set","operation_version":1,
        "intent_digest":intent,"target":target,"impact":{"kind":"world_state","world_id":"test",
        "previous_revision":null,"previous_state":"open","state":"maintenance","sessions":[]}
    });
    let digest = oteryn_admin_contracts::digest(&artifact).map_err(fixture::debug)?;
    let mut tx = pool.begin().await?;
    register_effect_attempt(&mut tx, &preview_request, &intent, "agent", 1)
        .await
        .map_err(fixture::debug)?;
    authorize_effect(&mut tx, &preview_request, &targets)
        .await
        .map_err(fixture::debug)?;
    store_effect_preview(&mut tx, &preview_request, &digest, &artifact)
        .await
        .map_err(fixture::debug)?;
    record_effect_attempt(&mut tx, &preview_request, "agent", &json!({
        "request_id":preview_request["request_id"],"admin_operation_id":preview_request["admin_operation_id"]
    })).await.map_err(fixture::debug)?;
    tx.commit().await?;

    let approved_at: String = sqlx::query_scalar("SELECT clock_timestamp()::text")
        .fetch_one(pool)
        .await?;
    let mut request = preview_request;
    request["request_id"] = json!("0197b300-8000-7000-8000-000000000033");
    request["admin_operation_id"] = json!("0197b300-8000-7000-8000-000000000034");
    request["dry_run"] = json!(false);
    request["issued_at"] = json!(approved_at);
    request["params"]["preview_digest"] = json!(digest);
    request["approvals"] =
        json!([{"admin_id":"approver","approval_id":"r4-approval","approved_at":approved_at}]);
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;

    let evidence = oteryn_admin_contracts::EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: "r4-approval".into(),
        operation_id: "0197b300-8000-7000-8000-000000000034".into(),
        requester: "requester".into(),
        approver: "approver".into(),
        approved_at,
        approver_step_up_at: issued,
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: digest,
    };
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(Json(evidence))
        .fetch_one(pool)
        .await?;
    assert!(saved);
    let mut tx = pool.begin().await?;
    let mut changed = request.clone();
    changed["params"]["state"] = json!("closed");
    assert!(matches!(
        authorize_effect(&mut tx, &changed, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    authorize_effect(&mut tx, &request, &targets)
        .await
        .map_err(fixture::debug)?;
    tx.rollback().await?;
    let revoked: bool =
        sqlx::query_scalar("SELECT game_admin_revoke_effect_approval('r4-approval',2)")
            .fetch_one(pool)
            .await?;
    assert!(revoked);
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;
    Ok(())
}

#[test]
fn fenced_owner_reconciliation_preserves_original_attempt_and_seals_no_effect()
-> fixture::TestResult {
    run_case("admin_effect_reconciliation", exercise_reconciliation)
}

async fn exercise_reconciliation(pool: &sqlx::PgPool) -> fixture::TestResult {
    let original = "0197b300-8000-7000-8000-000000000041";
    let operation = "0197b300-8000-7000-8000-000000000042";
    let request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":original,"admin_operation_id":operation,"target":{}
    });
    let digest = "A".repeat(43);
    install(pool, 1, json!([])).await?;
    sqlx::query("SELECT game_admin_set_effect_owner('global','old',1)")
        .execute(pool)
        .await?;
    let mut tx = pool.begin().await?;
    register_effect_attempt(&mut tx, &request, &digest, "old", 1)
        .await
        .map_err(fixture::debug)?;
    tx.commit().await?;
    sqlx::query("SELECT game_admin_set_effect_owner('global','current',2)")
        .execute(pool)
        .await?;

    let old = EffectLedgerRead {
        issuer: "platform/test",
        operation_id: operation,
        intent_digest: &digest,
        previous_request_id: original,
        agent_id: "old",
        owner_epoch: 1,
    };
    let current = EffectLedgerRead {
        agent_id: "current",
        owner_epoch: 2,
        ..old
    };
    let mut tx = pool.begin().await?;
    assert!(read_effect_ledger(&mut tx, &old, None).await?.is_none());
    let unknown = read_effect_ledger(&mut tx, &current, None)
        .await?
        .ok_or("missing issued state")?;
    assert_eq!(unknown["status"], "issued_unknown");
    let proof = read_effect_ledger(&mut tx, &current, Some("ADM_AGENT_SUPERSEDED"))
        .await?
        .ok_or("missing fenced no-effect evidence")?;
    tx.commit().await?;
    let mut tx = pool.begin().await?;
    assert_eq!(
        Some(&proof),
        read_effect_ledger(&mut tx, &current, None).await?.as_ref()
    );
    assert!(matches!(
        lock_effect_attempt(&mut tx, &request, "old").await,
        Err(AttemptError::Superseded)
    ));
    tx.rollback().await?;
    let evidence: oteryn_admin_contracts::EffectLedgerEvidence = serde_json::from_value(proof)?;
    assert_eq!(
        evidence.status,
        oteryn_admin_contracts::EffectLedgerStatus::NoEffect
    );
    assert_eq!(
        (evidence.original_owner_epoch, evidence.current_owner_epoch),
        (1, 2)
    );
    Ok(())
}

#[test]
fn deferred_stage_cannot_commit_without_receipt_and_rechecks_authority() -> fixture::TestResult {
    run_case("admin_effect_deferred_stage", exercise_stages)
}

async fn exercise_stages(pool: &sqlx::PgPool) -> fixture::TestResult {
    use oteryn_admin_contracts::{EffectJobPlan, EffectJobStage};
    let target = json!({"world_id":"0197b300-8000-7000-8000-000000000099"});
    let job = "0197b300-8000-7000-8000-000000000052";
    let first = "0197b300-8000-7000-8000-000000000053";
    let later = "0197b300-8000-7000-8000-000000000054";
    let route = format!(
        "world/{}",
        target["world_id"].as_str().ok_or("missing stage World")?
    );
    let deadline: String =
        sqlx::query_scalar("SELECT (clock_timestamp()+interval '5 minutes')::text")
            .fetch_one(pool)
            .await?;
    let observed = "C".repeat(43);
    let stage = |id: &str, operation: &str| EffectJobStage {
        stage_id: id.into(),
        operation: operation.into(),
        deadline: deadline.clone(),
        targets: vec![target.clone()],
        expected_revision_digest: observed.clone(),
        params: json!({}),
    };
    let plan = EffectJobPlan {
        contract: "oteryn.admin-effect-job.v1".into(),
        job_id: job.into(),
        expires_at: deadline.clone(),
        stages: vec![stage(first, "drain"), stage(later, "restart")],
    };
    let plan_digest = plan.digest().map_err(fixture::debug)?;
    let grant = json!({
        "admin_id":"actor","operation":"world.restart","version":1,
        "permission":"game.world.ops","target":target
    });
    install(pool, 1, json!([grant])).await?;
    sqlx::query("SELECT game_admin_set_effect_owner($1,'agent',1)")
        .bind(route)
        .execute(pool)
        .await?;
    let request = json!({
        "kind":"command","operation":"world.restart","operation_version":1,
        "request_id":"0197b300-8000-7000-8000-000000000051","admin_operation_id":job,
        "target":target,"dry_run":false,"risk_class":"R3",
        "actor":{"admin_id":"actor","permission":"game.world.ops"},
        "issued_at":"2000-01-01T00:00:00Z","expires_at":deadline,
        "params":{"plan_digest":plan_digest,"plan_expires_at":deadline}
    });
    let mut tx = pool.begin().await?;
    register_effect_attempt(&mut tx, &request, &"A".repeat(43), "agent", 1)
        .await
        .map_err(fixture::debug)?;
    authorize_effect(&mut tx, &request, &[target])
        .await
        .map_err(fixture::debug)?;
    assert!(
        admit_effect_job(
            &mut tx,
            &request,
            "agent",
            &serde_json::to_value(plan)?,
            &plan_digest
        )
        .await?
    );
    record_effect_attempt(
        &mut tx,
        &request,
        "agent",
        &json!({
            "request_id":request["request_id"],"admin_operation_id":job,"status":"accepted"
        }),
    )
    .await
    .map_err(fixture::debug)?;
    tx.commit().await?;

    for stage in [first, later] {
        let ok: bool = sqlx::query_scalar(
            "SELECT game_admin_provision_stage_authority($1::uuid,1,$2,'agent',1,$3::timestamptz)",
        )
        .bind(stage)
        .bind(&plan_digest)
        .bind(&deadline)
        .fetch_one(pool)
        .await?;
        assert!(ok);
    }
    let first_execution = EffectStageExecution {
        stage_id: first,
        authorization_revision: 1,
        agent_id: "agent",
        owner_epoch: 1,
        operation: "drain",
        observed_revision_digest: &observed,
    };
    let next_execution = EffectStageExecution {
        stage_id: later,
        operation: "restart",
        ..first_execution
    };
    let mut tx = pool.begin().await?;
    assert!(
        begin_effect_stage(&mut tx, &next_execution)
            .await?
            .is_none()
    );
    assert!(matches!(
        begin_effect_stage(&mut tx, &first_execution).await?,
        Some(EffectStageDecision::Authorized { .. })
    ));
    assert!(
        matches!(tx.commit().await, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("AD002"))
    );

    let mut tx = pool.begin().await?;
    assert!(matches!(
        begin_effect_stage(&mut tx, &first_execution).await?,
        Some(EffectStageDecision::Authorized { .. })
    ));
    let receipt = commit_effect_stage(&mut tx, &first_execution, &json!({"state":"drained"}))
        .await?
        .ok_or("missing stage receipt")?;
    tx.commit().await?;
    install(pool, 2, json!([])).await?;

    let mut tx = pool.begin().await?;
    assert!(
        matches!(begin_effect_stage(&mut tx, &first_execution).await?,
        Some(EffectStageDecision::Committed { receipt: original }) if original == receipt)
    );
    assert!(
        matches!(begin_effect_stage(&mut tx, &next_execution).await?,
        Some(EffectStageDecision::Refused { receipt }) if receipt["code"] == "ADM_FORBIDDEN")
    );
    tx.commit().await?;
    Ok(())
}
