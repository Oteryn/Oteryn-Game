//! GPO-1 stage executor on the production schema: an admitted job, its separately authorized
//! stages, and the effect of each stage under the runtime role.
use crate::bestiary_postgres_harness::{
    Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::foundation::WorldId;
use crate::node::maintenance_stages::{StageOwner, StageStep, due_stages, run_stage};
use crate::node::uuid_text;
use oteryn_admin_contracts::{
    EffectPreview, MaintenanceAction, MaintenanceParams, MaintenancePlan, PreviewImpact, Request,
    digest, effect_command_digest,
};
use oteryn_gameplay_durability::admin_effects::{
    admit_effect_job, authorize_effect, record_effect_attempt, register_effect_attempt,
    store_effect_preview,
};
use serde_json::{Value, json};
use sqlx::types::Json;

const AGENT: &str = "maintenance-agent";
const BUILD: &str = "build-1";
const WINDOW: &str = "0d000000-0000-7000-8000-000000000001";
const GRANTS: &str = "GRANT EXECUTE ON FUNCTION \
    public.game_maintenance_stages_due_v1(uuid,uuid), \
    public.game_maintenance_stage_observe_v1(uuid,numeric), \
    public.game_maintenance_refuse_stage_v1(uuid,bigint,text,bigint,text), \
    public.game_lock_world_drain_population_v1(uuid,uuid) TO oteryn_game_runtime";

fn run(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, name, false).await?;
                    let result = async {
                        prepare(&h).await?;
                        case(&h).await
                    }
                    .await;
                    h.cleanup().await?;
                    result?;
                    println!("GPO_1_MAINTENANCE_STAGES_PG_EXECUTED {name}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

/// Every grant of both actors.
fn grants() -> Vec<Value> {
    let mut grants = Vec::new();
    for admin_id in ["requester", "approver"] {
        for permission in MaintenanceAction::PERMISSIONS {
            for target in targets() {
                grants.push(
                    json!({"admin_id":admin_id,"operation":"world.maintenance.control",
                    "version":1,"permission":permission,"target":target}),
                );
            }
        }
    }
    grants
}

/// The authority of both actors, the route owner and an open window.
async fn prepare(h: &Harness) -> TestResult {
    let ready: (bool, bool, String) = sqlx::query_as(
        "SELECT game_admin_replace_effect_authority('test',1,$1), \
         game_admin_set_effect_owner('world/'||$2,$3,1), \
         game_register_maintenance_window_v1($4::text::uuid,$2::text::uuid, \
          statement_timestamp()-interval '1 hour',statement_timestamp()+interval '1 hour')",
    )
    .bind(Json(grants()))
    .bind(world())
    .bind(AGENT)
    .bind(WINDOW)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(ready, (true, true, "created".into()));
    sqlx::query(GRANTS).execute(&h.pool).await?;
    Ok(())
}

fn world() -> String {
    uuid_text(&id(WORLD))
}

const NODE: &str = "01020304-0506-7008-800a-0b0c0d0e0f01";
const CHANNEL: &str = "2b020304-0506-7008-800a-0b0c0d0e0f2b";

fn targets() -> [Value; 2] {
    let target = |channel: Value| {
        json!({"world_id":world(),"channel_id":channel,"node_id":NODE,
            "character_id":null,"account_ref":null})
    };
    let mut signed = target(Value::Null);
    if let Some(target) = signed.as_object_mut() {
        target.remove("channel_id");
    }
    [signed, target(json!(CHANNEL))]
}

/// Previews, approves and admits one job as the node socket does, and returns its stage IDs.
async fn admit(h: &Harness, action: MaintenanceAction) -> TestResult<Vec<String>> {
    let count = i32::try_from(action.stages().len())?;
    let (ids, stage_ids): (Vec<String>, Vec<String>) = sqlx::query_as(
        "SELECT ARRAY(SELECT uuidv7()::text FROM generate_series(1,4)), \
         ARRAY(SELECT uuidv7()::text FROM generate_series(1,$1))",
    )
    .bind(count)
    .fetch_one(&h.pool)
    .await?;
    let (issued, expires, job_end, starts, ends): (String, String, String, String, String) =
        sqlx::query_as(
            "SELECT clock_timestamp()::text,(clock_timestamp()+interval '5 minutes')::text, \
             to_char((clock_timestamp()+interval '30 minutes') AT TIME ZONE 'UTC', \
              'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), \
             (extract(epoch FROM starts_at)*1000000)::numeric(30,0)::text, \
             (extract(epoch FROM ends_at)*1000000)::numeric(30,0)::text \
             FROM game_read_maintenance_window_v1($1::text::uuid,$2::text::uuid)",
        )
        .bind(WINDOW)
        .bind(world())
        .fetch_one(&h.pool)
        .await?;
    let plan: MaintenancePlan = serde_json::from_value(json!({
        "action":action,"world_id":world(),"node_id":NODE,"build_revision":BUILD,
        "window":{"window_id":WINDOW,"starts_at_unix_us":starts,"ends_at_unix_us":ends},
        "channels":[{"channel_id":CHANNEL,"node_id":NODE,"registration_revision":"1",
            "scope_ownership_generation":"1","admission_state":"open","admission_revision":null,
            "runtime_revision":"1","ready":true,"active_sessions":0,"reconnecting_sessions":1}],
        "stages":action.stages().iter().map(|(stage, permission)| json!({
            "stage":stage,"permission":permission,"deadline_unix_us":ends
        })).collect::<Vec<_>>()
    }))?;
    let [signed_target, _] = targets();
    let mut params: MaintenanceParams = serde_json::from_value(json!({
        "action":action,"maintenance_window_id":WINDOW,"expected_runtime_revision":"1",
        "expected_owner_epoch":"1","expected_build_revision":BUILD,"readiness_ref":null,
        "plan_expires_at":job_end,"stage_ids":stage_ids
    }))?;
    let signed_ids = params.stage_ids.clone().ok_or("stage IDs")?;
    let job = params
        .job_plan(
            &signed_ids,
            &job_end,
            &serde_json::from_value(signed_target.clone())?,
        )
        .map_err(debug)?;
    let job_digest = job.digest().map_err(debug)?;
    params.plan_digest = Some(job_digest.clone());

    let preview_request: Request = serde_json::from_value(json!({
        "contract":oteryn_admin_contracts::CONTRACT,"operation":"world.maintenance.control",
        "kind":"command","operation_version":1,"request_id":ids[0],"admin_operation_id":ids[1],
        "risk_class":"R4","dry_run":true,"target":signed_target,
        "actor":{"admin_id":"requester","permission":action.permission(),"step_up_at":issued,
            "roles":["game_operator"],"mfa_at":issued,"ip_hash":"fixture","session_ref":"fixture"},
        "reason":{"code":"TEST","text":"maintenance","ticket_ref":"case-1"},"approvals":[],
        "issued_at":issued,"expires_at":expires,"params":params,
        "nonce":"KSkpKSkpKSkpKSkpKSkpKQ","signer_key_id":"fixture-key","signature":"A".repeat(86)
    }))?;
    let artifact = EffectPreview::new(
        &preview_request,
        PreviewImpact::WorldMaintenance { plan: plan.clone() },
    )
    .map_err(debug)?;
    let preview_digest = artifact.digest().map_err(debug)?;
    let intent = effect_command_digest(&preview_request).map_err(debug)?;
    let mut request = serde_json::to_value(preview_request)?;
    // The maintenance job owner needs the member; the signed target omits a null one.
    let scope = [request["target"].clone(), {
        let mut channel = request["target"].clone();
        channel["node_id"] = json!(NODE);
        channel["channel_id"] = json!(CHANNEL);
        channel
    }];
    let mut tx = h.pool.begin().await?;
    register_effect_attempt(&mut tx, &request, &intent, AGENT, 1)
        .await
        .map_err(debug)?;
    authorize_effect(&mut tx, &request, &scope)
        .await
        .map_err(debug)?;
    store_effect_preview(
        &mut tx,
        &request,
        &preview_digest,
        &serde_json::to_value(artifact)?,
    )
    .await
    .map_err(debug)?;
    record_effect_attempt(
        &mut tx,
        &request,
        AGENT,
        &json!({"request_id":ids[0],"admin_operation_id":ids[1]}),
    )
    .await
    .map_err(debug)?;
    tx.commit().await?;

    let approved: String = sqlx::query_scalar("SELECT clock_timestamp()::text")
        .fetch_one(&h.pool)
        .await?;
    request["request_id"] = json!(ids[2]);
    request["admin_operation_id"] = json!(job.job_id);
    request["dry_run"] = json!(false);
    request["issued_at"] = json!(approved);
    request["params"]["preview_digest"] = json!(preview_digest);
    request["approvals"] =
        json!([{"admin_id":"approver","approval_id":ids[3],"approved_at":approved}]);
    let intent = effect_command_digest(&serde_json::from_value(request.clone())?).map_err(debug)?;
    let recorded: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(Json(json!({
            "contract":"oteryn.admin-effect-approval.v1","approval_id":ids[3],
            "operation_id":job.job_id,"requester":"requester","approver":"approver",
            "approved_at":approved,"approver_step_up_at":issued,"authority_revision":1,
            "approval_revision":1,"preview_digest":preview_digest
        })))
        .fetch_one(&h.pool)
        .await?;
    assert!(recorded);

    let plan_digest = digest(&plan).map_err(debug)?;
    let plan = serde_json::to_value(plan)?;
    let mut tx = h.pool.begin().await?;
    register_effect_attempt(&mut tx, &request, &intent, AGENT, 1)
        .await
        .map_err(debug)?;
    let (status, maintenance_job): (String, Option<String>) = sqlx::query_as(
        "SELECT status,job_id::text FROM public.game_admit_maintenance_job_v1($1,$2,$3,$4)",
    )
    .bind(Json(&request))
    .bind(Json(&scope))
    .bind(Json(&plan))
    .bind(&plan_digest)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(status, "admitted");
    assert!(
        admit_effect_job(
            &mut tx,
            &request,
            AGENT,
            &serde_json::to_value(&job)?,
            &job_digest
        )
        .await?
    );
    let receipt = json!({"request_id":ids[2],"operation_id":job.job_id,"result":{
        "operation":"world.maintenance.control","result":{
            "kind":"admitted","maintenance_job_id":maintenance_job,"plan_digest":plan_digest,
            "world_id":world(),"node_id":NODE,"window":plan["window"]}}});
    sqlx::query(
        "INSERT INTO public.admin_node_receipts VALUES ($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(&job.job_id)
    .bind(&ids[2])
    .bind(&intent)
    .bind(Json(&receipt))
    .execute(&mut *tx)
    .await?;
    record_effect_attempt(&mut tx, &request, AGENT, &receipt)
        .await
        .map_err(debug)?;
    tx.commit().await?;
    Ok(stage_ids)
}

/// Game control gives one stage its own authority, for `seconds`.
async fn authorize(h: &Harness, stage: &str, revision: i64, seconds: f64) -> TestResult {
    let provisioned: bool = sqlx::query_scalar(
        "SELECT game_admin_provision_stage_authority($1::text::uuid,$2,j.plan_digest,$3,1, \
         clock_timestamp()+make_interval(secs=>$4)) FROM admin_effect_jobs j \
         JOIN admin_effect_job_stages s USING(job_id) WHERE s.stage_id=$1::text::uuid",
    )
    .bind(stage)
    .bind(revision)
    .bind(AGENT)
    .bind(seconds)
    .fetch_one(&h.pool)
    .await?;
    assert!(provisioned);
    Ok(())
}

/// One pass of the node under the runtime role. Returns the outcome of each due stage.
async fn pass(h: &Harness, registration: &str) -> TestResult<Vec<Option<StageStep>>> {
    let owner = StageOwner {
        world: WorldId::decode(&id(WORLD)).map_err(debug)?,
        node: NODE,
        registration_revision: registration,
        build: BUILD,
    };
    let mut connection = h.pool.acquire().await?;
    sqlx::query("SET ROLE oteryn_game_runtime")
        .execute(&mut *connection)
        .await?;
    let mut steps = Vec::new();
    for due in due_stages(&mut connection, &world(), NODE).await? {
        if due.waiting {
            steps.push(None);
            continue;
        }
        let mut tx = sqlx::Acquire::begin(&mut *connection).await?;
        let step = run_stage(&mut tx, &owner, &due).await.map_err(debug)?;
        tx.commit().await?;
        steps.push(Some(step));
    }
    sqlx::query("RESET ROLE").execute(&mut *connection).await?;
    Ok(steps)
}

/// The latest decision of a stage as (state, refusal code, result).
async fn decision(h: &Harness, stage: &str) -> TestResult<(String, Option<String>, Option<Value>)> {
    Ok(sqlx::query_as(
        "SELECT state,receipt->>'code',receipt->'result' FROM admin_effect_stage_decisions \
         WHERE stage_id=$1::text::uuid ORDER BY revision DESC LIMIT 1",
    )
    .bind(stage)
    .fetch_one(&h.pool)
    .await?)
}

async fn admission(h: &Harness) -> TestResult<Option<(String, String)>> {
    Ok(
        sqlx::query_as("SELECT state,revision::text FROM admin_world_admission")
            .fetch_optional(&h.pool)
            .await?,
    )
}

/// (state, revoked) of the harness session.
async fn session(h: &Harness) -> TestResult<(i16, bool)> {
    Ok(sqlx::query_as(
        "SELECT session_state::smallint,security_revoked FROM game_durability_reconnect_sessions \
         WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(id(SESSION).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn end_session(h: &Harness) -> TestResult {
    let ended = sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=3 \
         WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(id(SESSION).as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(ended.rows_affected(), 1);
    Ok(())
}

const DECIDED: [Option<StageStep>; 1] = [Some(StageStep::Decided)];

#[test]
fn gpo_1_stages_run_only_when_authorized_and_move_admission() -> TestResult {
    run("gpo_1_stages_admission", async |h| {
        let enter = admit(h, MaintenanceAction::EnterMaintenance).await?;
        assert!(pass(h, "1").await?.is_empty(), "admission is no authority");
        assert_eq!(admission(h).await?, None);
        authorize(h, &enter[0], 1, 60.0).await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        let held = Some(("maintenance".to_owned(), enter[0].clone()));
        assert_eq!(admission(h).await?, held);
        assert_eq!(decision(h, &enter[0]).await?.0, "committed");
        assert!(pass(h, "1").await?.is_empty(), "a stage runs once");

        let exit = admit(h, MaintenanceAction::ExitMaintenance).await?;
        for stage in &exit {
            authorize(h, stage, 1, 60.0).await?;
        }
        assert_eq!(pass(h, "1").await?, DECIDED, "stages keep their order");
        assert_eq!(admission(h).await?, held);
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            admission(h).await?,
            Some(("open".to_owned(), exit[1].clone()))
        );
        Ok(())
    })
}

#[test]
fn gpo_1_drain_waits_for_the_last_session_and_ends_none() -> TestResult {
    run("gpo_1_stages_drain", async |h| {
        let before = session(h).await?;
        let drain = admit(h, MaintenanceAction::Drain).await?;
        authorize(h, &drain[0], 1, 60.0).await?;
        authorize(h, &drain[1], 1, 3.0).await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            admission(h).await?,
            Some(("closed".to_owned(), drain[0].clone()))
        );
        assert_eq!(pass(h, "1").await?, [None]);
        // At the end of its authority the stage is refused; the session stays.
        tokio::time::sleep(std::time::Duration::from_millis(3_200)).await;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            decision(h, &drain[1]).await?,
            ("refused".into(), Some("ADM_EXPIRED".into()), None)
        );
        assert_eq!(session(h).await?, before);

        authorize(h, &drain[1], 2, 60.0).await?;
        end_session(h).await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            decision(h, &drain[1]).await?,
            (
                "committed".into(),
                None,
                Some(json!({"admission_revision":drain[0],"sessions_remaining":0}))
            )
        );
        Ok(())
    })
}

#[test]
fn gpo_1_drain_refuses_after_the_world_reopened() -> TestResult {
    run("gpo_1_stages_reopened", async |h| {
        let drain = admit(h, MaintenanceAction::Drain).await?;
        for stage in &drain {
            authorize(h, stage, 1, 60.0).await?;
        }
        assert_eq!(pass(h, "1").await?, DECIDED);
        sqlx::query("UPDATE admin_world_admission SET state='open',revision=uuidv7()")
            .execute(&h.pool)
            .await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            decision(h, &drain[1]).await?.1.as_deref(),
            Some("ADM_PRECONDITION_FAILED")
        );
        Ok(())
    })
}

/// The node has neither effect, so the restart job stops after its drain with the World closed.
#[test]
fn gpo_1_restart_refuses_the_stages_without_an_effect() -> TestResult {
    run("gpo_1_stages_restart", async |h| {
        end_session(h).await?;
        let restart = admit(h, MaintenanceAction::Restart).await?;
        for stage in &restart {
            authorize(h, stage, 1, 60.0).await?;
        }
        for _ in 0..3 {
            assert_eq!(pass(h, "1").await?, DECIDED);
        }
        assert_eq!(decision(h, &restart[1]).await?.0, "committed");
        assert_eq!(
            decision(h, &restart[2]).await?,
            ("refused".into(), Some("ADM_UNKNOWN_OPERATION".into()), None)
        );
        assert!(pass(h, "1").await?.is_empty(), "nothing follows a refusal");
        assert_eq!(decision(h, &restart[3]).await?.0, "pending");
        assert_eq!(
            admission(h).await?,
            Some(("closed".to_owned(), restart[0].clone()))
        );

        // The process transition has no effect here either, whatever the save proved.
        sqlx::query(
            "UPDATE admin_effect_stage_decisions SET state='committed',receipt='{\"result\":{}}' \
             WHERE stage_id=$1::text::uuid",
        )
        .bind(&restart[2])
        .execute(&h.pool)
        .await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            decision(h, &restart[3]).await?.1.as_deref(),
            Some("ADM_UNKNOWN_OPERATION")
        );
        Ok(())
    })
}

#[test]
fn gpo_1_stage_refuses_a_replaced_owner_and_a_closed_window() -> TestResult {
    run("gpo_1_stages_custody", async |h| {
        let enter = admit(h, MaintenanceAction::EnterMaintenance).await?;
        authorize(h, &enter[0], 1, 60.0).await?;
        assert_eq!(pass(h, "2").await?, DECIDED);
        let refused = (
            "refused".into(),
            Some("ADM_PRECONDITION_FAILED".into()),
            None,
        );
        assert_eq!(decision(h, &enter[0]).await?, refused);
        authorize(h, &enter[0], 2, 60.0).await?;
        sqlx::query("SELECT game_cancel_maintenance_window_v1($1::text::uuid,$2::text::uuid)")
            .bind(WINDOW)
            .bind(world())
            .execute(&h.pool)
            .await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(decision(h, &enter[0]).await?, refused);
        assert_eq!(admission(h).await?, None);
        Ok(())
    })
}

/// The authority changes to `grants`, and the approver approves the command again under it.
async fn approve_again(h: &Harness, stage: &str, revision: i64, grants: Vec<Value>) -> TestResult {
    let replaced: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(revision)
            .bind(Json(grants))
            .fetch_one(&h.pool)
            .await?;
    assert!(replaced);
    let approval: String = sqlx::query_scalar("SELECT uuidv7()::text")
        .fetch_one(&h.pool)
        .await?;
    let recorded: bool = sqlx::query_scalar(
        "SELECT game_admin_record_effect_approval(first.evidence || jsonb_build_object( \
          'approval_id',$2::text,'authority_revision',$3::bigint,'approval_revision',1, \
          'approved_at',clock_timestamp()::text)) \
         FROM admin_effect_approvals first JOIN admin_effect_job_stages s \
           ON s.job_id::text=first.evidence->>'operation_id' \
         WHERE s.stage_id=$1::text::uuid AND first.evidence->>'authority_revision'='1'",
    )
    .bind(stage)
    .bind(&approval)
    .bind(revision)
    .fetch_one(&h.pool)
    .await?;
    assert!(recorded);
    let provisioned: bool = sqlx::query_scalar(
        "SELECT game_admin_provision_stage_authority($1::text::uuid,$2,j.plan_digest,$3,1, \
         clock_timestamp()+interval '1 minute',$4) FROM admin_effect_jobs j \
         JOIN admin_effect_job_stages s USING(job_id) WHERE s.stage_id=$1::text::uuid",
    )
    .bind(stage)
    .bind(revision)
    .bind(AGENT)
    .bind(&approval)
    .fetch_one(&h.pool)
    .await?;
    assert!(provisioned);
    Ok(())
}

#[test]
fn gpo_1_stage_needs_the_grants_of_every_planned_channel() -> TestResult {
    run("gpo_1_stages_channels", async |h| {
        let enter = admit(h, MaintenanceAction::EnterMaintenance).await?;
        // The World grants stay, one Channel grant of the approver ends after the admission.
        let mut fewer = grants();
        fewer.retain(|grant| {
            grant["admin_id"] != "approver" || grant["target"]["channel_id"] != CHANNEL
        });
        approve_again(h, &enter[0], 2, fewer).await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(
            decision(h, &enter[0]).await?,
            ("refused".into(), Some("ADM_FORBIDDEN".into()), None)
        );
        assert_eq!(admission(h).await?, None);

        approve_again(h, &enter[0], 3, grants()).await?;
        assert_eq!(pass(h, "1").await?, DECIDED);
        assert_eq!(decision(h, &enter[0]).await?.0, "committed");
        Ok(())
    })
}

#[test]
fn gpo_1_stage_functions_are_off_by_default() -> TestResult {
    run("gpo_1_stages_off", async |h| {
        sqlx::query(sqlx::AssertSqlSafe(
            GRANTS.replace("GRANT", "REVOKE").replace(" TO ", " FROM "),
        ))
        .execute(&h.pool)
        .await?;
        let open: Vec<String> = sqlx::query_scalar(
            "SELECT p.proname::text FROM pg_proc p, unnest(ARRAY['oteryn_game_runtime', \
             'oteryn_game_control','oteryn_game_admin_agent','oteryn_game_admin_read']) r \
             WHERE p.proname LIKE 'game\\_maintenance\\_%stage%' \
             AND has_function_privilege(r,p.oid,'EXECUTE')",
        )
        .fetch_all(&h.pool)
        .await?;
        assert!(open.is_empty(), "{open:?}");
        Ok(())
    })
}
