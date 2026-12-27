//! GPO-11 operator surface: the instance list and the approved cancellation of a reservation.
use super::gpo11_reserved_raid_cancel::{DEFINITION, FIRING, run};
use crate::bestiary_postgres_harness as fixture;
use oteryn_admin_contracts::{
    EffectPreview, EventControlResult, EventInstancePage, EventPlan, EventState, PreviewImpact,
    Request,
};
use oteryn_gameplay_durability::admin_effects::{
    authorize_effect, record_effect_attempt, register_effect_attempt, store_effect_preview,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, types::Json};

const PLAN: &str = "SELECT public.game_event_control_plan_v1($1)";
const CANCEL: &str = "SELECT public.game_event_control_cancel_v1($1)";
const GOOD: Option<&str> = None;

#[test]
fn gpo11_event_list_shows_the_reservation_and_whether_it_can_be_cancelled() -> fixture::TestResult {
    run(listed)
}

#[test]
fn gpo11_event_cancel_needs_the_approved_preview_and_both_grants() -> fixture::TestResult {
    run(controlled)
}

fn uuid_text(seed: u8) -> String {
    let hex: String = fixture::id(seed)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

async fn list(
    h: &fixture::Harness,
    world: &str,
    after: Option<&str>,
    limit: i32,
) -> fixture::TestResult<EventInstancePage> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *tx)
        .await?;
    let Json(page) =
        sqlx::query_scalar("SELECT admin_read.event_instances($1::text::uuid,$2::text::uuid,$3)")
            .bind(world)
            .bind(after)
            .bind(limit)
            .fetch_one(&mut *tx)
            .await?;
    tx.rollback().await?;
    Ok(page)
}

async fn listed(h: &fixture::Harness, now: i64) -> fixture::TestResult {
    let world = uuid_text(fixture::WORLD);
    let page = list(h, &world, None, 50).await?;
    assert_eq!(page.world_id.as_str(), world);
    assert!(page.next_cursor.is_none());
    let [instance] = page.instances.as_slice() else {
        return Err(format!("expected one instance: {page:?}").into());
    };
    assert_eq!(instance.event_instance_id.as_str(), uuid_text(FIRING));
    assert_eq!(instance.event_definition_id, DEFINITION);
    assert_eq!(instance.definition_revision, "07".repeat(32));
    assert_eq!(instance.state, EventState::Scheduled);
    assert_eq!(
        instance.schedule_window.starts_at_ms,
        (now + 240_000).to_string()
    );
    assert_eq!(instance.state_revision, "1");
    assert_eq!(
        instance.channel_ids[0].as_str(),
        uuid_text(fixture::CHANNEL)
    );
    assert!(instance.cancellable);
    assert!(
        list(h, &uuid_text(99), None, 50)
            .await?
            .instances
            .is_empty(),
        "another World"
    );

    // Each condition the owner refuses shows as not cancellable. The instance stays visible.
    for change in [
        "UPDATE game_world_raid_channel_runs SET committed_steps=1",
        "UPDATE game_world_raid_schedules SET retired=true",
        "DELETE FROM game_world_raid_schedule_sources",
        "UPDATE game_world_raid_firings SET bundle_digest=decode(repeat('08',32),'hex')",
    ] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(change).execute(&mut *tx).await?;
        let Json(page): Json<EventInstancePage> =
            sqlx::query_scalar("SELECT admin_read.event_instances($1::text::uuid,NULL,1)")
                .bind(&world)
                .fetch_one(&mut *tx)
                .await?;
        assert_eq!(page.instances.len(), 1, "{change}");
        assert!(!page.instances[0].cancellable, "{change}");
        tx.rollback().await?;
    }

    // Paging, a running instance, and an instance past its end.
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired)
         SELECT world_id,key,1,1,1,2,next_check_at_ms,false FROM game_world_raid_schedules, unnest(ARRAY['raid:b','raid:c']) key",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_firings(world_id,raid_key,ordinal,firing_id,reset_epoch,fired_at_ms,deadline_ms,bundle_digest,state)
         SELECT world_id,key,1,id::uuid,1,$3-600000,$3+ends,bundle_digest,1 FROM game_world_raid_firings,
                (VALUES ('raid:b',$1,600000),('raid:c',$2,-1)) added(key,id,ends)",
    )
    .bind(uuid_text(FIRING + 1))
    .bind(uuid_text(FIRING + 2))
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let first = list(h, &world, None, 1).await?;
    assert_eq!(first.instances.len(), 1);
    let cursor = first.next_cursor.ok_or("second page missing")?;
    let second = list(h, &world, Some(cursor.as_str()), 1).await?;
    assert!(second.next_cursor.is_none());
    assert_eq!(
        second.instances[0].event_instance_id.as_str(),
        uuid_text(FIRING + 1)
    );
    assert_eq!(second.instances[0].state, EventState::Running);
    assert!(!second.instances[0].cancellable);
    Ok(())
}

async fn call(
    conn: &mut PgConnection,
    sql: &'static str,
    request: &Value,
) -> fixture::TestResult<Value> {
    Ok(sqlx::query_scalar(sql)
        .bind(Json(request))
        .fetch_one(conn)
        .await?)
}

fn code(outcome: &Value) -> Option<&str> {
    outcome["code"].as_str()
}

fn sign(mut value: Value) -> fixture::TestResult<(Request, Value, String)> {
    value["signature"] = json!("");
    let mut request: Request = serde_json::from_value(value)?;
    request.signature =
        oteryn_admin_contracts::sign(&request, &ed25519_dalek::SigningKey::from_bytes(&[11; 32]))
            .map_err(fixture::debug)?;
    let intent = oteryn_admin_contracts::effect_command_digest(&request).map_err(fixture::debug)?;
    let value = serde_json::to_value(&request)?;
    Ok((request, value, intent))
}

async fn controlled(h: &fixture::Harness, _: i64) -> fixture::TestResult {
    let world = uuid_text(fixture::WORLD);
    let chosen = list(h, &world, None, 50).await?.instances.remove(0);
    let target =
        json!({"world_id": world, "node_id": null, "character_id": null, "account_ref": null});
    let mut channel = target.clone();
    channel["channel_id"] = json!(uuid_text(fixture::CHANNEL));
    let targets = [target.clone(), channel];
    let (issued, expires): (String, String) = sqlx::query_as(
        "SELECT clock_timestamp()::text,(clock_timestamp()+interval '3 minutes')::text",
    )
    .fetch_one(&h.pool)
    .await?;
    let (typed, preview, intent) = sign(json!({
        "contract": oteryn_admin_contracts::CONTRACT, "operation": "world.event.control",
        "kind": "command", "operation_version": 1, "risk_class": "R4", "dry_run": true,
        "request_id": "0197b300-8000-7000-8000-000000001151",
        "admin_operation_id": "0197b300-8000-7000-8000-000000001152", "target": target,
        "actor": {"admin_id": "requester", "permission": "game.world.event.control",
                  "step_up_at": issued, "roles": ["senior_gm"], "mfa_at": issued,
                  "ip_hash": "fixture-operator", "session_ref": "fixture-session"},
        "reason": {"code": "TEST", "text": "cancel the raid", "ticket_ref": "case-11"},
        "approvals": [], "issued_at": issued, "expires_at": expires,
        "params": {
            "action": "CANCEL", "event_instance_id": chosen.event_instance_id,
            "event_definition_id": chosen.event_definition_id,
            "definition_revision": chosen.definition_revision,
            "expected_state_revision": chosen.state_revision,
            "schedule_window": chosen.schedule_window
        },
        "nonce": "KSkpKSkpKSkpKSkpKSkpKQ", "signer_key_id": "fixture-key"
    }))?;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let resolved = call(&mut tx, PLAN, &preview).await?;
    assert_eq!(resolved["outcome"], "plan", "{resolved}");
    assert_eq!(resolved["targets"], json!(targets));
    let plan: EventPlan = serde_json::from_value(resolved["plan"].clone())?;
    // The approved artifact holds the plan of the database member for member.
    assert_eq!(serde_json::to_value(&plan)?, resolved["plan"]);
    for (member, value, expected) in [
        ("action", json!("STOP"), "ADM_INVALID_PARAMS"),
        (
            "channel_id",
            json!(uuid_text(fixture::CHANNEL)),
            "ADM_INVALID_PARAMS",
        ),
        (
            "event_instance_id",
            json!(uuid_text(98)),
            "EVENT_TRANSITION_INVALID",
        ),
        (
            "expected_state_revision",
            json!("2"),
            "EVENT_SCHEDULE_CONFLICT",
        ),
        (
            "definition_revision",
            json!("08".repeat(32)),
            "EVENT_SCHEDULE_CONFLICT",
        ),
    ] {
        let mut changed = preview.clone();
        changed["params"][member] = value;
        assert_eq!(
            code(&call(&mut tx, PLAN, &changed).await?),
            Some(expected),
            "{member}"
        );
    }
    tx.rollback().await?;

    // A schedule row held by the runner is busy, not a fault.
    let mut runner = h.pool.begin().await?;
    sqlx::query("SELECT 1 FROM game_world_raid_schedules FOR UPDATE")
        .execute(&mut *runner)
        .await?;
    let mut tx = h.pool.begin().await?;
    assert_eq!(
        code(&call(&mut tx, PLAN, &preview).await?),
        Some("ADM_BUSY")
    );
    tx.rollback().await?;
    runner.rollback().await?;

    // No authority snapshot is published by default, so nobody holds a grant.
    let mut tx = h.pool.begin().await?;
    assert!(authorize_effect(&mut tx, &preview, &targets).await.is_err());
    tx.rollback().await?;

    let grants: Vec<_> = ["requester", "approver"]
        .into_iter()
        .flat_map(|admin| {
            targets.iter().map(move |target| {
                json!({"admin_id": admin, "operation": "world.event.control", "version": 1,
                       "permission": "game.world.event.control", "target": target})
            })
        })
        .collect();
    let active: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
            .bind(Json(grants))
            .fetch_one(&h.pool)
            .await?;
    assert!(active);
    let owned: bool =
        sqlx::query_scalar("SELECT game_admin_set_effect_owner('world/'||$1,'agent',1)")
            .bind(&world)
            .fetch_one(&h.pool)
            .await?;
    assert!(owned);

    let artifact =
        EffectPreview::new(&typed, PreviewImpact::WorldEvent { plan }).map_err(fixture::debug)?;
    let digest = artifact.digest().map_err(fixture::debug)?;
    let mut tx = h.pool.begin().await?;
    register_effect_attempt(&mut tx, &preview, &intent, "agent", 1)
        .await
        .map_err(fixture::debug)?;
    authorize_effect(&mut tx, &preview, &targets)
        .await
        .map_err(fixture::debug)?;
    store_effect_preview(
        &mut tx,
        &preview,
        &digest,
        &serde_json::to_value(&artifact)?,
    )
    .await
    .map_err(fixture::debug)?;
    record_effect_attempt(
        &mut tx,
        &preview,
        "agent",
        &json!({"request_id": preview["request_id"], "admin_operation_id": preview["admin_operation_id"]}),
    )
    .await
    .map_err(fixture::debug)?;
    tx.commit().await?;

    let approved_at: String = sqlx::query_scalar("SELECT clock_timestamp()::text")
        .fetch_one(&h.pool)
        .await?;
    let mut execution = preview.clone();
    execution["request_id"] = json!("0197b300-8000-7000-8000-000000001153");
    execution["admin_operation_id"] = json!("0197b300-8000-7000-8000-000000001154");
    execution["dry_run"] = json!(false);
    execution["issued_at"] = json!(approved_at);
    execution["params"]["preview_digest"] = json!(digest);
    execution["approvals"] = json!([{"admin_id": "approver", "approval_id": "event-approval", "approved_at": approved_at}]);
    let (typed, execution, intent) = sign(execution)?;
    artifact.require_match(&typed).map_err(fixture::debug)?;

    let mut tx = h.pool.begin().await?;
    register_effect_attempt(&mut tx, &execution, &intent, "agent", 1)
        .await
        .map_err(fixture::debug)?;
    assert_eq!(
        code(&call(&mut tx, CANCEL, &execution).await?),
        Some("ADM_FORBIDDEN"),
        "no recorded approval"
    );
    tx.rollback().await?;
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(Json(json!({
            "contract": "oteryn.admin-effect-approval.v1", "approval_id": "event-approval",
            "operation_id": execution["admin_operation_id"], "requester": "requester",
            "approver": "approver", "approved_at": approved_at, "approver_step_up_at": issued,
            "authority_revision": 1, "approval_revision": 1, "preview_digest": digest
        })))
        .fetch_one(&h.pool)
        .await?;
    assert!(saved);

    let revoke = |admin: &str, target: &Value| {
        format!(
            "UPDATE admin_effect_authority SET grants=(SELECT jsonb_agg(g) FROM jsonb_array_elements(grants) g \
             WHERE NOT g @> '{}') WHERE singleton",
            json!({"admin_id": admin, "target": target})
        )
    };
    let mut changes = vec![
        (
            "UPDATE game_world_raid_schedules SET revision=2".to_owned(),
            Some("ADM_PREVIEW_STALE"),
        ),
        (
            "UPDATE game_world_raid_targets SET owner_generation=2".to_owned(),
            Some("ADM_PREVIEW_STALE"),
        ),
        (
            "UPDATE game_world_raid_channel_runs SET committed_steps=1".to_owned(),
            Some("EVENT_TRANSITION_INVALID"),
        ),
        (
            "UPDATE admin_effect_previews SET valid_until=clock_timestamp()".to_owned(),
            Some("ADM_PREVIEW_STALE"),
        ),
        ("SELECT 1".to_owned(), GOOD),
    ];
    for admin in ["requester", "approver"] {
        for target in &targets {
            changes.push((revoke(admin, target), Some("ADM_FORBIDDEN")));
        }
    }
    for (change, expected) in &changes {
        let mut tx = h.pool.begin().await?;
        register_effect_attempt(&mut tx, &execution, &intent, "agent", 1)
            .await
            .map_err(fixture::debug)?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(sqlx::AssertSqlSafe(change.as_str()))
            .execute(&mut *tx)
            .await?;
        sqlx::query("SET LOCAL session_replication_role = origin")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let outcome = call(&mut tx, CANCEL, &execution).await?;
        assert_eq!(code(&outcome), *expected, "{change}: {outcome}");
        tx.rollback().await?;
    }
    let mut dry = execution.clone();
    dry["dry_run"] = json!(true);
    let mut tx = h.pool.begin().await?;
    assert_eq!(
        code(&call(&mut tx, CANCEL, &dry).await?),
        Some("ADM_INVALID_PARAMS")
    );
    tx.rollback().await?;

    let mut tx = h.pool.begin().await?;
    register_effect_attempt(&mut tx, &execution, &intent, "agent", 1)
        .await
        .map_err(fixture::debug)?;
    let outcome = call(&mut tx, CANCEL, &execution).await?;
    assert_eq!(outcome["outcome"], "cancelled", "{outcome}");
    let mut result = outcome["decision"].clone();
    result["kind"] = json!("transitioned");
    let typed: EventControlResult = serde_json::from_value(result.clone())?;
    assert_eq!(serde_json::to_value(typed)?, result);
    let receipt = json!({
        "request_id": execution["request_id"], "operation_id": execution["admin_operation_id"],
        "result": {"operation": "world.event.control", "result": result}
    });
    sqlx::query(
        "INSERT INTO public.admin_node_receipts VALUES ($1::text::uuid,$2::text::uuid,$3,$4)",
    )
    .bind(execution["admin_operation_id"].as_str())
    .bind(execution["request_id"].as_str())
    .bind(&intent)
    .bind(Json(&receipt))
    .execute(&mut *tx)
    .await?;
    record_effect_attempt(&mut tx, &execution, "agent", &receipt)
        .await
        .map_err(fixture::debug)?;
    tx.commit().await?;

    let committed: (i16, String, bool) = sqlx::query_as(
        "SELECT f.state,c.issuer,encode(c.intent_digest,'base64')=translate(a.intent_digest,'-_','+/')||'='
           FROM game_event_reserved_raid_cancellations c
           JOIN game_world_raid_firings f USING (firing_id)
           JOIN admin_effect_commands a USING (operation_id)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((committed.0, committed.2), (3, true));
    assert!(!committed.1.is_empty());
    assert!(list(h, &world, None, 50).await?.instances.is_empty());
    Ok(())
}
