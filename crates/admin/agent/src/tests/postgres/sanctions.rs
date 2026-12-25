use super::read_executors::{ACCOUNT, CHANNEL, CHARACTER, ITEM, OTHER_WORLD, WORLD, fixture};
use super::*;
use crate::{channel::Agent, policy::OperationPolicy};
use serde_json::Value;

const SIBLING: &str = "019a5620-0000-7000-8000-000000000032";

#[test]
fn postgres_admin_bans_preserve_scope_and_revision_order() -> Result<(), WireError> {
    run_optional(bans)
}

#[test]
fn postgres_admin_mute_unmute_and_notation_share_atomic_evidence() -> Result<(), WireError> {
    run_optional(mute_and_notation)
}

pub(super) async fn setup(pool: &sqlx::PgPool) -> Result<Agent<crate::tests::channel::FakeTransport, PostgresStore, crate::tests::channel::FixedClock>, WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    sqlx::query("INSERT INTO game_character_recovery_admissions(authority_scope_id,recovery_generation,recovery_event_id,predecessor_generation,issued_at,issuer_identity,reconciled_at) VALUES('test',1,$1::uuid,0,1,'test',1)")
        .bind(ITEM).execute(pool).await?;
    sqlx::query("UPDATE game_platform_enforcement_configuration SET supported_policy_revision=1")
        .execute(pool).await?;
    let writer = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|conn, _| Box::pin(async move {
            sqlx::query("SET ROLE oteryn_game_admin_agent").execute(conn).await?;
            Ok(())
        }))
        .connect_with(pool.connect_options().as_ref().clone()).await?;
    let base = crate::tests::channel::agent()?;
    let mut config = base.config;
    config.worlds = vec![WORLD.into(), OTHER_WORLD.into()];
    let mut policy = base.policy;
    for op in Operation::ALL.into_iter().filter(|op| op.is_sanction_write()) {
        policy.operations.insert(op.name().into(), OperationPolicy {
            min_risk_class: op.minimum(), allowed_permissions: [op.permission().into()].into(), worlds: [WORLD.into()].into(),
        });
    }
    Ok(Agent::new(
        config, policy, base.transport, None,
        PostgresStore { pool: writer }, base.clock, base.signing_key,
    ))
}

pub(super) fn command(op: Operation, target: Value, mut params: Value) -> Result<Request, WireError> {
    let mut r = request()?;
    refresh_delivery(&mut r);
    r.admin_operation_id = uuid::Uuid::now_v7().to_string();
    if op.is_sanction_write() && op != Operation::SanctionNotationAdd {
        params["operation_id"] = json!(r.admin_operation_id);
    }
    r.kind = Kind::Command;
    r.operation = op.name().into();
    r.risk_class = op.minimum();
    r.actor.permission = op.permission().into();
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.target = serde_json::from_value(target)?;
    r.reason = Some(serde_json::from_value(json!({"code":"TEST","text":"Sanction conformance"}))?);
    r.params = params;
    resign(&mut r)?;
    Ok(r)
}

pub(super) fn refresh_delivery(r: &mut Request) {
    let id = uuid::Uuid::now_v7();
    r.request_id = id.to_string();
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
}

pub(super) async fn session(pool: &sqlx::PgPool, character: &str, world: &str) -> Result<String, sqlx::Error> {
    let id = uuid::Uuid::now_v7().to_string();
    sqlx::query("INSERT INTO game_durability_reconnect_sessions (
        game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
        character_lease_generation,scope_ownership_generation,current_generation,session_state)
        VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,1,$4::uuid,$5::uuid,1,1794000000,1,2,1,1,1)")
        .bind(&id).bind(ACCOUNT).bind(character).bind(world).bind(CHANNEL).execute(pool).await?;
    Ok(id)
}

pub(super) async fn fenced(pool: &sqlx::PgPool, session: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT game_security_session_revoked($1::uuid)")
        .bind(session).fetch_one(pool).await
}

async fn evidence(pool: &sqlx::PgPool, r: &Request) -> Result<(i64, i64, i64, i64), sqlx::Error> {
    sqlx::query_as("SELECT
        (SELECT count(*) FROM game_platform_enforcement_receipts WHERE operation_id=$1::uuid),
        (SELECT count(*) FROM game_platform_enforcement_result_outbox WHERE operation_id=$1::uuid),
        (SELECT count(*) FROM admin_idempotency WHERE admin_operation_id=$1::uuid),
        (SELECT count(*) FROM admin_command_ledger WHERE admin_operation_id=$1::uuid AND status='succeeded')")
        .bind(&r.admin_operation_id).fetch_one(pool).await
}

async fn bans(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::*;
    let mut agent = setup(pool).await?;
    // Give the character an account sibling in a different World.
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
                 VALUES ($1::uuid,$2::uuid,$3::uuid,1,1,'p','r','c','s','Sibling')")
        .bind(SIBLING).bind(ACCOUNT).bind(OTHER_WORLD).execute(pool).await?;
    let character = json!({"world_id":WORLD,"character_id":CHARACTER});
    let account = json!({"account_ref":ACCOUNT});
    let character_stream = uuid::Uuid::now_v7().to_string();
    let account_stream = uuid::Uuid::now_v7().to_string();
    let start: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()").fetch_one(pool).await?;
    let char_params = json!({"sanction_stream_id":character_stream,"decision_revision":1,"effective_at_ms":start});
    let ban = command(SanctionBanCharacter, character.clone(), char_params)?;
    let first = agent.process(&ban).await.map_err(code)?;
    assert_eq!(first.status, Status::Succeeded, "{:?}", first.error);
    assert_eq!(serde_json::to_value(&first.result)?["runtime_effect"], "on_next_admission");
    assert_eq!(evidence(pool, &ban).await?, (1, 1, 1, 1));
    let mut retry = ban.clone();
    refresh_delivery(&mut retry);
    resign(&mut retry)?;
    let replay = agent.process(&retry).await.map_err(code)?;
    assert_eq!(replay.signature, first.signature);
    retry.params["effective_at_ms"] = json!(start - 1);
    refresh_delivery(&mut retry);
    resign(&mut retry)?;
    assert_eq!(agent.process(&retry).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmIdempotencyConflict));

    let denied = session(pool, CHARACTER, WORLD).await.err().ok_or("banned character admitted")?;
    assert_eq!(denied.as_database_error().map(|e| e.message()), Some("admission fenced by enforcement decision"));
    let sibling_session = session(pool, SIBLING, OTHER_WORLD).await?;
    assert!(!fenced(pool, &sibling_session).await?);
    let account_params = json!({"sanction_stream_id":account_stream,"decision_revision":1,"effective_at_ms":start - 60000,"expires_at_ms":start + 60000});
    let too_narrow = command(SanctionBanAccount, account.clone(), account_params.clone())?;
    assert_eq!(agent.process(&too_narrow).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmTargetNotFound));
    assert!(!fenced(pool, &sibling_session).await?);

    for op in [SanctionBanAccount, SanctionRevoke, SanctionNotationAdd] {
        agent.policy.operations.get_mut(op.name()).ok_or("missing policy")?.worlds.insert(OTHER_WORLD.into());
    }
    let mut preview = command(SanctionBanAccount, account.clone(), account_params.clone())?;
    let execute_id = preview.admin_operation_id.clone();
    preview.admin_operation_id.clone_from(&preview.request_id);
    assert_eq!(preview.params["operation_id"], execute_id);
    preview.dry_run = true;
    resign(&mut preview)?;
    let projected = agent.process(&preview).await.map_err(code)?;
    assert_eq!(projected.status, Status::Succeeded, "{:?}", projected.error);
    assert_eq!(projected.admin_operation_id, preview.request_id);
    crate::tests::assert_platform_preview(&serde_json::to_value(&projected)?, "0");
    assert!(projected.result.is_none());
    let hidden_execute_receipt: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_platform_enforcement_receipts WHERE operation_id=$1::uuid)",
    ).bind(&execute_id).fetch_one(pool).await?;
    assert!(!hidden_execute_receipt);
    let approved = projected.dry_run_preview.ok_or("missing sanction preview")?;
    let effects = approved.effects;
    assert!(effects.iter().any(|effect| effect.aggregate == "session_fence" && effect.id == sibling_session));
    assert!(!fenced(pool, &sibling_session).await?);
    assert_eq!(evidence(pool, &preview).await?, (0, 0, 0, 0));
    assert!(sqlx::query_scalar::<_, bool>("SELECT NOT EXISTS(SELECT FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid)")
        .bind(&account_stream).fetch_one(pool).await?);

    let mut account_ban = command(SanctionBanAccount, account.clone(), account_params)?;
    account_ban.admin_operation_id = execute_id;
    account_ban.params["operation_id"] = json!(account_ban.admin_operation_id);
    account_ban.params["preview_digest"] = json!(approved.digest);
    // One request id cannot issue another operation with a fresh nonce.
    account_ban.request_id.clone_from(&ban.request_id);
    resign(&mut account_ban)?;
    assert_eq!(agent.process(&account_ban).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmIdempotencyConflict));
    refresh_delivery(&mut account_ban);
    resign(&mut account_ban)?;
    let mut stale = account_ban.clone();
    stale.admin_operation_id = uuid::Uuid::now_v7().to_string();
    stale.params["operation_id"] = json!(stale.admin_operation_id);
    stale.params["preview_digest"] = json!("different-preview");
    resign(&mut stale)?;
    assert_eq!(agent.process(&stale).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmPreviewStale));
    assert!(!fenced(pool, &sibling_session).await?);
    refresh_delivery(&mut account_ban);
    resign(&mut account_ban)?;
    let applied = agent.process(&account_ban).await.map_err(code)?;
    assert_eq!(serde_json::to_value(applied.result)?["runtime_effect"], "online_applied");
    assert!(fenced(pool, &sibling_session).await?);

    sqlx::query("UPDATE game_platform_enforcement_streams SET expires_at_ms=$2 WHERE sanction_stream_id=$1::uuid")
        .bind(&account_stream).bind(start - 1).execute(pool).await?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE game_session_id=$1::uuid")
        .bind(&sibling_session).execute(pool).await?;
    let successor = session(pool, SIBLING, OTHER_WORLD).await?;
    let mut preview = command(SanctionRevoke, account.clone(), json!({"sanction_stream_id":account_stream,
        "decision_revision":2,"prior_decision_revision":1,"profile":"ban_account"}))?;
    preview.dry_run = true;
    resign(&mut preview)?;
    let projected = agent.process(&preview).await.map_err(code)?;
    assert_eq!(projected.status, Status::Succeeded);
    let preview_effects = projected.dry_run_preview.ok_or("missing revoke preview")?.effects;
    assert_eq!(preview_effects.len(), 1);
    assert_eq!(preview_effects[0].aggregate, "sanction_stream");
    assert_eq!(evidence(pool, &preview).await?, (0, 0, 0, 0));

    for (prior, revision, expected) in [(2, 3, Status::Rejected), (1, 2, Status::Succeeded)] {
        let r = command(SanctionRevoke, account.clone(), json!({"sanction_stream_id":account_stream,
            "decision_revision":revision,"prior_decision_revision":prior,"profile":"ban_account"}))?;
        assert_eq!(agent.process(&r).await.map_err(code)?.status, expected);
    }
    assert!(fenced(pool, &sibling_session).await?);
    assert!(!fenced(pool, &successor).await?);
    let states: (bool,bool) = sqlx::query_as("SELECT game_admin_enforcement_banned($1::uuid,$2::uuid),game_admin_enforcement_banned($1::uuid,$3::uuid)")
        .bind(ACCOUNT).bind(CHARACTER).bind(SIBLING).fetch_one(pool).await?;
    assert_eq!(states, (true, false));
    let revoke = command(SanctionRevoke, character, json!({"sanction_stream_id":character_stream,
        "decision_revision":2,"prior_decision_revision":1,"profile":"ban_character"}))?;
    assert_eq!(agent.process(&revoke).await.map_err(code)?.status, Status::Succeeded);
    let account_note = command(SanctionNotationAdd, account, json!({"note": "Account history"}))?;
    assert_eq!(agent.process(&account_note).await.map_err(code)?.status, Status::Succeeded);
    let fences: Vec<String> = sqlx::query_scalar("SELECT game_admin_enforcement_fence($1::uuid,1,$2::uuid,NULL)")
        .bind(&account_note.admin_operation_id).bind(ACCOUNT).fetch_one(pool).await?;
    assert!(fences.is_empty());
    assert!(!fenced(pool, &successor).await?);
    eprintln!("ADM_G5_PG_EXECUTED character and account bans, scope, replay, revoke");
    Ok(())
}

#[test]
fn postgres_node_and_sanctions_share_transactional_claims() -> Result<(), WireError> {
    run_optional(shared_claims)
}

async fn shared_claims(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = setup(pool).await?;
    let target = json!({"world_id": WORLD, "character_id": CHARACTER});
    for node_first in [true, false] {
        let note = command(Operation::SanctionNotationAdd, target.clone(), json!({"note": "claim"}))?;
        let node_request = uuid::Uuid::now_v7().to_string();
        let insert_node = || {
            sqlx::query("INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
                         VALUES($1::uuid,$2::uuid,'node','{}'::jsonb)")
                .bind(&note.admin_operation_id).bind(&node_request).execute(pool)
        };
        if node_first {
            insert_node().await?;
            let refusal = agent.process(&note).await.map_err(code)?;
            assert_eq!(refusal.error.map(|e| e.code), Some(ErrorCode::AdmIdempotencyConflict));
            assert_eq!(evidence(pool, &note).await?, (0, 0, 0, 0));
        } else {
            assert_eq!(agent.process(&note).await.map_err(code)?.status, Status::Succeeded);
            let refusal = insert_node().await.err().ok_or("node claim committed after sanction")?;
            assert_eq!(refusal.as_database_error().and_then(|e| e.constraint()),
                       Some("admin_command_claims_pkey"));
        }
    }
    Ok(())
}

#[test]
fn postgres_node_claim_refuses_sanction_previews_and_other_bindings() -> Result<(), WireError> {
    run_optional(node_claim_refuses_other_bindings)
}

async fn node_claim_refuses_other_bindings(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = setup(pool).await?;
    let start: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()").fetch_one(pool).await?;
    let stream = uuid::Uuid::now_v7().to_string();
    let mut preview = command(Operation::SanctionBanCharacter, json!({"world_id":WORLD,"character_id":CHARACTER}),
        json!({"sanction_stream_id":stream,"decision_revision":1,"effective_at_ms":start}))?;
    preview.dry_run = true;
    resign(&mut preview)?;

    // The preview rolls back its effects, but its journal keeps the operation ID.
    let planned = agent.process(&preview).await.map_err(code)?;
    assert_eq!(planned.status, Status::Succeeded);
    assert!(planned.dry_run_preview.is_some());
    assert_eq!(evidence(pool, &preview).await?, (0, 0, 0, 0));
    let mut node = command(Operation::WorldStateSet, json!({"world_id":WORLD}), json!({"state":"closed"}))?;
    node.params.as_object_mut().ok_or("expected world state parameters")?.remove("operation_id");
    resign(&mut node)?;
    let receipt = json!({
        "ledger_id": uuid::Uuid::now_v7().to_string(), "request_id": node.request_id,
        "operation_id": node.admin_operation_id, "completed_at": node.issued_at, "preview": null,
        "result": {"operation":"world.state.set","result":{"previous_state":"open","state":"closed","sessions_kicked":0}}
    });
    let binding = oteryn_admin_contracts::node_command_binding(&node)?;
    let insert_node = |operation: &str| {
        sqlx::query("INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
                     VALUES($1::uuid,$2::uuid,$3,$4)")
            .bind(operation.to_owned()).bind(node.request_id.clone())
            .bind(binding.clone()).bind(receipt.clone()).execute(pool)
    };
    let reused = insert_node(&preview.admin_operation_id).await.err().ok_or("node claimed a previewed operation")?;
    assert_eq!(reused.as_database_error().and_then(|e| e.code()).as_deref(), Some("23505"));
    insert_node(&node.admin_operation_id).await?;
    preview.admin_operation_id.clone_from(&node.admin_operation_id);
    preview.params["operation_id"] = json!(node.admin_operation_id);

    let mut execute = preview.clone();
    execute.dry_run = false;
    let mut read = request()?;
    read.admin_operation_id.clone_from(&node.admin_operation_id);
    for mut attempt in [preview, execute, read] {
        refresh_delivery(&mut attempt);
        if attempt.kind == Kind::Query {
            attempt.request_id.clone_from(&attempt.admin_operation_id);
        }
        resign(&mut attempt)?;
        let refusal = agent.process(&attempt).await.map_err(code)?;
        assert_eq!(refusal.error.as_ref().map(|e| e.code), Some(ErrorCode::AdmIdempotencyConflict));
        assert!(refusal.dry_run_preview.is_none());
        assert!(refusal.result.is_none());
        verify_signature(&refusal, &refusal.signature, &agent.signing_key.verifying_key())?;
        assert_eq!(evidence(pool, &attempt).await?, (0, 0, 0, 0));
    }
    Ok(())
}

async fn mute_and_notation(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::*;
    let mut agent = setup(pool).await?;
    let active = session(pool, CHARACTER, WORLD).await?;
    let target = json!({"world_id":WORLD,"character_id":CHARACTER});
    let stream = uuid::Uuid::now_v7().to_string();
    let start: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()").fetch_one(pool).await?;
    let audit = uuid::Uuid::now_v7().to_string();
    let mute = command(SanctionMute, target.clone(), json!({
        "sanction_stream_id":stream,"decision_revision":1,"effective_at_ms":start,"expires_at_ms":start+60000,
        "account_id":ACCOUNT,"character_id":CHARACTER,"intent":"APPLY","profile":"MUTE","command_version":1,
        "prior_decision_revision":null,"policy_revision":1,"reason_code":42,"decided_at_ms":start,
        "audit_ref":audit,"correlation_id":audit
    }))?;
    let mut competing = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:platform-enforcement:stream:'||$1,0))")
        .bind(&stream).execute(&mut *competing).await?;
    assert_eq!(agent.process(&mute).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmBusy));
    assert!(!fenced(pool, &active).await?);
    competing.rollback().await?;
    let mut mute = mute;
    refresh_delivery(&mut mute);
    resign(&mut mute)?;
    let muted = agent.process(&mute).await.map_err(code)?;
    assert_eq!(muted.status, Status::Succeeded);
    assert_eq!(serde_json::to_value(muted.result)?["runtime_effect"], "online_applied");
    assert_eq!(evidence(pool, &mute).await?, (1, 1, 1, 1));
    assert!(!fenced(pool, &active).await?);

    let unmute = command(SanctionUnmute, target.clone(), json!({
        "sanction_stream_id":stream,"decision_revision":2,"effective_at_ms":null,"expires_at_ms":null,
        "account_id":ACCOUNT,"character_id":CHARACTER,"intent":"REVOKE","profile":"MUTE","command_version":1,
        "prior_decision_revision":1,"policy_revision":1,"reason_code":42,"decided_at_ms":start,
        "audit_ref":audit,"correlation_id":audit
    }))?;
    let release = agent.process(&unmute).await.map_err(code)?;
    let release = serde_json::to_value(release.result)?;
    assert_eq!(release["sanction_state"], "revoked");
    assert_eq!(release["runtime_effect"], "online_applied");
    assert_eq!(evidence(pool, &unmute).await?, (1, 1, 1, 1));
    assert!(!fenced(pool, &active).await?);

    let note = command(SanctionNotationAdd, target, json!({"note":"Private staff note"}))?;
    pool.execute(sqlx::raw_sql("CREATE FUNCTION test_reject_notation_ledger() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN IF NEW.operation='sanction.notation.add' AND NEW.status='succeeded' THEN
            RAISE EXCEPTION 'test ledger unavailable';
        END IF; RETURN NEW; END $$;
        CREATE TRIGGER test_reject_notation_ledger BEFORE INSERT ON admin_command_ledger
        FOR EACH ROW EXECUTE FUNCTION test_reject_notation_ledger()")).await?;
    assert_eq!(agent.process(&note).await.map_err(code)?.error.map(|e| e.code), Some(ErrorCode::AdmInternal));
    assert_eq!(evidence(pool, &note).await?, (0, 0, 0, 0));
    let absent: bool = sqlx::query_scalar("SELECT NOT EXISTS(SELECT FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid)")
        .bind(&note.admin_operation_id).fetch_one(pool).await?;
    assert!(absent);
    pool.execute("DROP TRIGGER test_reject_notation_ledger ON admin_command_ledger").await?;
    let mut retry = note;
    refresh_delivery(&mut retry);
    resign(&mut retry)?;
    let recorded = agent.process(&retry).await.map_err(code)?;
    assert_eq!(serde_json::to_value(recorded.result)?, json!({"notation_id":retry.admin_operation_id}));
    assert_eq!(evidence(pool, &retry).await?, (1, 1, 1, 1));
    assert!(!fenced(pool, &active).await?);
    eprintln!("ADM_G5_PG_EXECUTED mute, unmute, notation and ledger rollback");
    Ok(())
}

#[test]
fn postgres_node_delivery_journal_survives_agent_replacement() -> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let mut node = command(Operation::WorldStateSet, json!({"world_id":WORLD}), json!({"state":"closed"}))?;
        node.params = json!({"state":"closed"});
        resign(&mut node)?;
        let binding = oteryn_admin_contracts::node_command_binding(&node)?;
        let agent_id = agent.config.agent_id.clone();
        agent.store.journal(&agent_id, 1, &node, &binding).await.map_err(code)?;

        // The socket result was lost. A fresh store sees only the durable journal and receipt.
        let receipt = json!({
            "ledger_id": uuid::Uuid::now_v7().to_string(), "request_id": node.request_id,
            "operation_id": node.admin_operation_id, "completed_at": node.issued_at, "preview": null,
            "result": {"operation":"world.state.set","result":{"previous_state":"open","state":"closed","sessions_kicked":0}}
        });
        sqlx::query("INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
                     VALUES($1::uuid,$2::uuid,$3,$4)")
            .bind(&node.admin_operation_id).bind(&node.request_id)
            .bind(binding).bind(receipt).execute(pool).await?;
        let mut restarted = Agent::new(
            agent.config, agent.policy, agent.transport, agent.read_pool,
            agent.store, agent.clock, agent.signing_key,
        );
        restarted.reconcile().await.map_err(code)?;
        let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_result_delivery WHERE request_id=$1::uuid AND retry_at <> 'infinity'")
            .bind(&node.request_id).fetch_one(pool).await?;
        assert_eq!(pending, 0);
        Ok(())
    })
}

#[test]
fn postgres_replacement_retires_old_epoch_and_expired_bodyless_deliveries() -> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let old = request()?;
        let agent_id = agent.config.agent_id.clone();
        agent.store.journal(&agent_id, 1, &old, "old epoch").await.map_err(code)?;
        agent.store.save_delivery(&agent_id, 1, &old, &json!({"request_id":old.request_id}))
            .await.map_err(code)?;

        agent.config.owner_epoch = 2;
        agent.transport.superseded_result = Some(old.request_id);
        let mut expired = request()?;
        refresh_delivery(&mut expired);
        expired.expires_at = "2026-11-03T12:00:00Z".into();
        agent.store.journal(&agent_id, 2, &expired, "no outcome").await.map_err(code)?;

        let retired = async {
            loop {
                let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_result_delivery")
                    .fetch_one(pool).await?;
                if remaining == 0 {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        };
        tokio::select! {
            result = agent.run() => return Err(format!("replacement stopped: {result:?}").into()),
            result = tokio::time::timeout(std::time::Duration::from_secs(10), retired) => result??,
        }
        let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        assert!(calls.iter().any(|(endpoint, _)| endpoint == "channel"));
        assert!(!calls.iter().any(|(endpoint, _)| endpoint == "results"));
        Ok(())
    })
}

#[test]
fn postgres_legacy_prejournal_refusal_reaches_platform_without_an_attempt() -> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let mut r = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        r.signature.clear();
        agent.deliver(json!([&r])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["error"]["code"], "ADM_BAD_SIGNATURE");
        verify_signature(
            &posts[0],
            posts[0]["signature"].as_str().ok_or("missing refusal signature")?,
            &agent.signing_key.verifying_key(),
        )?;
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM admin_effect_commands),
                    (SELECT count(*) FROM admin_effect_attempts),
                    (SELECT count(*) FROM admin_result_delivery)",
        )
        .fetch_one(pool)
        .await?;
        assert_eq!(counts, (0, 0, 0));
        Ok(())
    })
}

#[test]
fn postgres_legacy_malformed_delivery_id_posts_the_verifier_refusal() -> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let mut request = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        request.request_id = "invalid-delivery-id".into();
        resign(&mut request)?;

        agent.deliver(json!([&request])).await.map_err(code)?;

        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["request_id"], request.request_id);
        assert_eq!(posts[0]["error"]["code"], "ADM_INVALID_PARAMS");
        assert!(posts[0]["game_ledger_id"].is_null());
        verify_signature(
            &posts[0],
            posts[0]["signature"].as_str().ok_or("missing refusal signature")?,
            &agent.signing_key.verifying_key(),
        )?;
        let counts: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM admin_effect_commands),
                    (SELECT count(*) FROM admin_effect_attempts),
                    (SELECT count(*) FROM admin_result_delivery),
                    (SELECT count(*) FROM admin_command_ledger WHERE admin_operation_id=$1::uuid)",
        )
        .bind(&request.admin_operation_id)
        .fetch_one(pool)
        .await?;
        assert_eq!(counts, (0, 0, 0, 0));
        Ok(())
    })
}

#[test]
fn postgres_live_redelivery_posts_the_bodyless_legacy_receipt() -> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let request = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        let response = agent.process(&request).await.map_err(code)?;
        assert_eq!(response.status, Status::Succeeded, "{:?}", response.error);
        let body_missing: bool = sqlx::query_scalar(
            "SELECT body IS NULL FROM admin_result_delivery WHERE agent_id=$1 AND request_id=$2::uuid",
        )
        .bind(&agent.config.agent_id)
        .bind(&request.request_id)
        .fetch_one(pool)
        .await?;
        assert!(body_missing);

        agent.deliver(json!([&request])).await.map_err(code)?;

        assert_eq!(agent.transport.take_results().map_err(code)?, [serde_json::to_value(response)?]);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM admin_result_delivery WHERE retry_at <> 'infinity'").fetch_one(pool).await?, 0);
        Ok(())
    })
}

#[test]
fn postgres_worker_suppresses_occupied_delivery_results() -> Result<(), WireError> {
    run_optional(delivery_collisions)
}

async fn delivery_collisions(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use crate::{config::EnvironmentTrust, policy::Environment};
    use ed25519_dalek::SigningKey;
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};

    let mut agent = setup(pool).await?;
    let ban = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
    let now = agent.clock.0;
    let mut query = request()?;
    query.issued_at.clone_from(&ban.issued_at);

    agent.signing_key = SigningKey::from_bytes(&[8; 32]);
    agent.policy.environment = Some(Environment::Staging);
    agent.config.environment_trust = Some(EnvironmentTrust {
        environment: Environment::Staging,
        public_key: agent.signing_key.verifying_key(),
        not_before: now - 60,
        not_after: now + 60,
    });

    let mut competing_posts = Vec::new();
    for mut original in [ban, query] {
        refresh_delivery(&mut original);
        original.admin_operation_id.clone_from(&original.request_id);
        original.expires_at = OffsetDateTime::from_unix_timestamp(now + 59)?.format(&Rfc3339)?;
        if original.kind == Kind::Command {
            original.params["operation_id"] = json!(original.admin_operation_id);
        }
        resign(&mut original)?;
        agent.transport.reject_first_result = true;
        agent.deliver(json!([&original])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        let [first] = posts.as_slice() else {
            return Err("expected one original POST".into());
        };
        assert_eq!(first["status"], "succeeded", "{first}");
        verify_signature(
            first,
            first["signature"].as_str().ok_or("missing signature")?,
            &agent.signing_key.verifying_key(),
        )?;
        let journal = || async {
            sqlx::query_scalar::<_, Value>(
                "SELECT to_jsonb(d) FROM admin_result_delivery d WHERE request_id=$1::uuid",
            )
            .bind(&original.request_id)
            .fetch_optional(pool)
            .await
        };
        let saved = journal().await?.ok_or("missing pending delivery")?;
        assert_eq!(saved["body"], *first);
        let original_evidence = evidence(pool, &original).await?;
        assert_eq!(original_evidence.2, 1);
        assert_eq!(original_evidence.3, 1);

        let changed_envelope = |incoming| -> Result<Request, WireError> {
            let mut changed = original.clone();
            refresh_delivery(&mut changed);
            changed.request_id.clone_from(&original.request_id);
            changed.kind = incoming;
            if original.kind == Kind::Query && incoming == Kind::Query {
                changed.actor.permission = "game.ops.other".into();
            }
            resign(&mut changed)?;
            Ok(changed)
        };
        agent.transport.reject_first_result = false;
        let mut refusals = Vec::new();
        for incoming in [Kind::Command, Kind::Query] {
            let changed = changed_envelope(incoming)?;
            agent.deliver(json!([&changed])).await.map_err(code)?;
            for post in agent.transport.take_results().map_err(code)? {
                competing_posts.push((original.kind, incoming, post["error"]["code"].clone()));
            }
            assert_eq!(journal().await?.as_ref(), Some(&saved));
            assert_eq!(evidence(pool, &original).await?, original_evidence);

            // Prepare a refusal while the original still owns the slot.
            let changed = changed_envelope(incoming)?;
            let response = agent.process(&changed).await.map_err(code)?;
            assert_eq!(response.status, Status::Rejected);
            refusals.push((changed, serde_json::to_value(response)?));
        }

        sqlx::query(
            "UPDATE admin_result_delivery SET retry_at=clock_timestamp() WHERE request_id=$1::uuid",
        )
        .bind(&original.request_id)
        .execute(pool)
        .await?;
        agent.reconcile().await.map_err(code)?;
        assert_eq!(
            agent.transport.take_results().map_err(code)?.as_slice(),
            std::slice::from_ref(first)
        );

        // The acknowledgment lands between processing a refusal and publishing it.
        let closed = journal().await?;
        for (changed, body) in refusals {
            assert!(agent.publish(&changed, body, false).await.is_none());
            for post in agent.transport.take_results().map_err(code)? {
                competing_posts.push((original.kind, changed.kind, post["error"]["code"].clone()));
            }
        }
        assert_eq!(journal().await?, closed);
        assert_eq!(evidence(pool, &original).await?, original_evidence);
    }
    if !competing_posts.is_empty() {
        return Err(format!("competing POSTs: {competing_posts:?}").into());
    }
    let closed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_result_delivery WHERE retry_at = 'infinity'",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(closed, 2);
    agent.reconcile().await.map_err(code)?;
    assert!(agent.transport.take_results().map_err(code)?.is_empty());
    eprintln!("ADMIN_PG_EXECUTED: all four delivery kind pairs before and after acknowledgment");
    Ok(())
}

#[test]
fn postgres_preview_survives_a_failed_journal_body_write() -> Result<(), WireError> {
    run_optional(preview_body_write_failure)
}

async fn preview_body_write_failure(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = setup(pool).await?;
    let mut preview = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
    preview.dry_run = true;
    preview.admin_operation_id.clone_from(&preview.request_id);
    resign(&mut preview)?;
    pool.execute(
        "CREATE SEQUENCE test_preview_save;
         GRANT USAGE ON test_preview_save TO oteryn_game_admin_agent;
         CREATE FUNCTION test_preview_save() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF nextval('test_preview_save') = 1 THEN
                 RAISE EXCEPTION 'test journal body write failed';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER test_preview_save BEFORE UPDATE OF body ON admin_result_delivery
         FOR EACH ROW EXECUTE FUNCTION test_preview_save()",
    )
    .await?;

    agent.transport.reject_first_result = true;
    agent.deliver(json!([&preview])).await.map_err(code)?;
    let posts = agent.transport.take_results().map_err(code)?;
    let [first] = posts.as_slice() else {
        return Err("the completed preview did not reach the transport".into());
    };
    assert_eq!(first["status"], "succeeded");
    assert!(first["dry_run_preview"].is_object());
    assert_eq!(evidence(pool, &preview).await?, (0, 0, 0, 0));

    agent.transport.reject_first_result = false;
    sqlx::query("UPDATE admin_result_delivery SET retry_at=clock_timestamp()")
        .execute(pool)
        .await?;
    agent.reconcile().await.map_err(code)?;
    assert_eq!(
        agent.transport.take_results().map_err(code)?.as_slice(),
        std::slice::from_ref(first)
    );
    eprintln!("ADMIN_PG_EXECUTED: failed preview save, unacknowledged POST and exact recovery");
    Ok(())
}

#[test]
fn postgres_rollback_kick_preview_recovers_after_lost_reply() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_optional(rollback_kick_preview_lost_reply)
}

async fn rollback_kick_preview_lost_reply(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use crate::config::NodeAdminConfig;
    use std::time::Duration;
    use tokio::{
        io::AsyncReadExt,
        net::{UnixListener, UnixStream},
    };

    let mut agent = setup(pool).await?;
    let template = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
    let dir = tempfile::tempdir()?;
    let socket_path = dir.path().join("admin.sock");
    let listener = UnixListener::bind(&socket_path)?;
    let (peer, _) = UnixStream::pair()?;
    let node = uuid::Uuid::now_v7().to_string();
    agent.config.nodes = vec![node.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path,
        world_id: WORLD.into(),
        node_id: node.clone(),
        node_uid: peer.peer_cred()?.uid(),
    });
    let op = Operation::PlayerKick;
    agent.policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );

    let session_id = session(pool, CHARACTER, WORLD).await?;
    let mut request = command(
        op,
        json!({"world_id":WORLD,"node_id":node,"character_id":CHARACTER}),
        json!({"expected_game_session_id":session_id,"expected_session_generation":"1"}),
    )?;
    request.operation_version = 2;
    request.dry_run = true;
    request.admin_operation_id.clone_from(&request.request_id);
    request.issued_at = template.issued_at;
    request.expires_at = template.expires_at;
    request.actor.step_up_at = Some(request.issued_at.clone());
    resign(&mut request)?;
    let effects = vec![Effect {
        aggregate: "session_fence".into(),
        id: session_id.clone(),
        before_revision: Some("1".into()),
        after_revision: None,
    }];
    let preview = Preview {
        digest: digest(&effects)?,
        effects,
    };
    let agent_id = agent.config.agent_id.clone();
    let serve = async {
        let (mut socket, _) = listener.accept().await?;
        let length = socket.read_u32().await? as usize;
        assert!(length <= NODE_ADMIN_MAX_FRAME);
        let mut bytes = vec![0; length];
        socket.read_exact(&mut bytes).await?;
        let sent: NodeAdminRequest = serde_json::from_slice(&bytes)?;
        assert_eq!(sent.agent_id, agent_id);
        assert_eq!(
            serde_json::to_value(&sent.request)?,
            serde_json::to_value(&request)?
        );
        let mut tx = pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_runtime").await?;
        let retained: Value =
            sqlx::query_scalar("SELECT public.game_admin_retain_kick_preview($1,$2,$3,$4,$5)")
                .bind(&sent.agent_id)
                .bind(serde_json::to_value(&sent.request)?)
                .bind(node_command_binding(&sent.request)?)
                .bind("1")
                .bind(serde_json::to_value(&preview)?)
                .fetch_one(&mut *tx)
                .await?;
        assert_eq!(retained, serde_json::to_value(&preview)?);
        tx.commit().await?;
        // Closing the socket here loses the node reply after the projection commits.
        Ok::<_, WireError>(())
    };
    let (reply, delivered) = tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(serve, agent.deliver(json!([&request])))
    })
    .await?;
    reply?;
    delivered.map_err(code)?;
    assert!(agent.transport.take_results().map_err(code)?.is_empty());

    let (body, projection): (Option<Value>, Value) = sqlx::query_as(
        "SELECT body,rollback_preview FROM admin_result_delivery WHERE request_id=$1::uuid",
    )
    .bind(&request.request_id)
    .fetch_one(pool)
    .await?;
    assert!(body.is_none());
    agent.reconcile().await.map_err(code)?;
    let posts = agent.transport.take_results().map_err(code)?;
    let [post] = posts.as_slice() else {
        return Err(format!("expected one recovered kick POST, got {}", posts.len()).into());
    };
    crate::tests::assert_platform_preview(post, "1");
    assert_eq!(post["request_id"], request.request_id);
    assert_eq!(post["admin_operation_id"], request.admin_operation_id);
    assert_eq!(post["completed_at"], projection["completed_at"]);
    assert_eq!(post["dry_run_preview"], serde_json::to_value(preview)?);
    verify_signature(
        post,
        post["signature"].as_str().ok_or("missing signature")?,
        &agent.signing_key.verifying_key(),
    )?;
    assert!(!fenced(pool, &session_id).await?);
    let acknowledged: bool = sqlx::query_scalar(
        "SELECT retry_at='infinity' FROM admin_result_delivery WHERE request_id=$1::uuid",
    )
    .bind(&request.request_id)
    .fetch_one(pool)
    .await?;
    assert!(acknowledged);
    agent.reconcile().await.map_err(code)?;
    assert!(agent.transport.take_results().map_err(code)?.is_empty());
    eprintln!("ADMIN_PG_EXECUTED: lost kick v2 socket reply, one recovered POST");
    Ok(())
}

#[test]
fn postgres_rollback_sanction_previews_recover_after_agent_restart() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_optional(rollback_sanction_preview_restart)
}

async fn rollback_sanction_preview_restart(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::{SanctionBanAccount, SanctionBanCharacter, SanctionRevoke};

    let mut agent = setup(pool).await?;
    let template = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
    let live_session = session(pool, CHARACTER, WORLD).await?;
    pool.execute(
        "CREATE FUNCTION test_block_preview_body() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF (NEW.request->>'dry_run')::boolean THEN
                 RAISE EXCEPTION 'preview body writer unavailable';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER test_block_preview_body BEFORE UPDATE OF body ON admin_result_delivery
         FOR EACH ROW EXECUTE FUNCTION test_block_preview_body()",
    )
    .await?;

    for (apply, profile, target) in [
        (
            SanctionBanCharacter,
            "ban_character",
            json!({"world_id":WORLD,"character_id":CHARACTER}),
        ),
        (
            SanctionBanAccount,
            "ban_account",
            json!({"account_ref":ACCOUNT}),
        ),
    ] {
        let stream = uuid::Uuid::now_v7().to_string();
        for (operation, params, revision) in [
            (
                apply,
                json!({"sanction_stream_id":stream,"decision_revision":1,
                            "effective_at_ms":template.params["effective_at_ms"]}),
                "0",
            ),
            (
                SanctionRevoke,
                json!({"sanction_stream_id":stream,"decision_revision":2,
                                     "prior_decision_revision":1,"profile":profile}),
                "1",
            ),
        ] {
            let mut execute = command(operation, target.clone(), params)?;
            execute.issued_at.clone_from(&template.issued_at);
            execute.expires_at.clone_from(&template.expires_at);
            execute.actor.step_up_at = Some(execute.issued_at.clone());
            resign(&mut execute)?;
            let mut preview = execute.clone();
            refresh_delivery(&mut preview);
            preview.admin_operation_id.clone_from(&preview.request_id);
            preview.dry_run = true;
            resign(&mut preview)?;

            let before: Option<Value> = sqlx::query_scalar("SELECT to_jsonb(s) FROM game_platform_enforcement_streams s WHERE sanction_stream_id=$1::uuid")
                .bind(&stream).fetch_optional(pool).await?;
            let was_fenced = fenced(pool, &live_session).await?;
            agent.transport.reject_first_result = true;
            agent.deliver(json!([&preview])).await.map_err(code)?;
            let posts = agent.transport.take_results().map_err(code)?;
            let [first] = posts.as_slice() else {
                return Err("the unacknowledged preview never reached Platform".into());
            };
            crate::tests::assert_platform_preview(first, revision);
            let (body, projection): (Option<Value>, Value) = sqlx::query_as(
                "SELECT body,rollback_preview FROM admin_result_delivery WHERE request_id=$1::uuid",
            )
            .bind(&preview.request_id)
            .fetch_one(pool)
            .await?;
            assert!(body.is_none());
            assert_eq!(projection, *first);

            let mut restarted = agent.clone();
            restarted.transport = crate::tests::channel::agent()?.transport;
            drop(agent);
            agent = restarted;
            agent.clock.0 += 1;
            pool.execute(
                "ALTER TABLE admin_result_delivery DISABLE TRIGGER test_block_preview_body",
            )
            .await?;
            sqlx::query("UPDATE admin_result_delivery SET retry_at=clock_timestamp() WHERE request_id=$1::uuid")
                .bind(&preview.request_id).execute(pool).await?;
            agent.reconcile().await.map_err(code)?;
            assert_eq!(
                agent.transport.take_results().map_err(code)?.as_slice(),
                std::slice::from_ref(first),
                "restart recovery for {profile} {operation:?}"
            );
            eprintln!("ADMIN_PG_EXECUTED: recovered {profile} {operation:?} after restart");
            pool.execute(
                "ALTER TABLE admin_result_delivery ENABLE TRIGGER test_block_preview_body",
            )
            .await?;

            for request in [&preview, &execute] {
                assert_eq!(evidence(pool, request).await?, (0, 0, 0, 0));
                assert!(!sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT FROM admin_command_claims WHERE operation_id=$1::uuid OR request_id=$2::uuid)"
                ).bind(&request.admin_operation_id).bind(&request.request_id).fetch_one(pool).await?);
            }
            let after: Option<Value> = sqlx::query_scalar("SELECT to_jsonb(s) FROM game_platform_enforcement_streams s WHERE sanction_stream_id=$1::uuid")
                .bind(&stream).fetch_optional(pool).await?;
            assert_eq!(after, before);
            assert_eq!(fenced(pool, &live_session).await?, was_fenced);
            execute.params["preview_digest"] = first["dry_run_preview"]["digest"].clone();
            resign(&mut execute)?;
            // Acknowledge the fixture execution before the next preview recovery.
            agent.deliver(json!([&execute])).await.map_err(code)?;
            let posts = agent.transport.take_results().map_err(code)?;
            let [executed] = posts.as_slice() else {
                return Err("expected one acknowledged execution result".into());
            };
            assert_eq!(executed["status"], "succeeded");
            assert_eq!(executed["request_id"], execute.request_id);
        }
    }
    Ok(())
}

#[test]
fn postgres_activated_prejournal_refusal_reaches_platform_without_an_attempt()
-> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup(pool).await?;
        let mut r = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        activate(pool, &agent.config.agent_id, json!([])).await?;
        r.signature.clear();
        agent.deliver(json!([&r])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["error"]["code"], "ADM_BAD_SIGNATURE");
        verify_signature(
            &posts[0],
            posts[0]["signature"]
                .as_str()
                .ok_or("missing refusal signature")?,
            &agent.signing_key.verifying_key(),
        )?;
        r.request_id = "invalid-request-id".into();
        resign(&mut r)?;
        agent.deliver(json!([&r])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["request_id"], r.request_id);
        assert_eq!(posts[0]["error"]["code"], "ADM_INVALID_PARAMS");
        assert!(posts[0]["game_ledger_id"].is_null());
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM admin_effect_commands),
                    (SELECT count(*) FROM admin_effect_attempts),
                    (SELECT count(*) FROM admin_result_delivery)",
        )
        .fetch_one(pool)
        .await?;
        assert_eq!(counts, (0, 0, 0));
        Ok(())
    })
}

#[test]
fn postgres_activated_refusals_and_expiry_post_terminal_ledger_receipts() -> Result<(), WireError> {
    run_optional(async |pool| {
        use crate::config::NodeAdminConfig;

        let mut agent = setup(pool).await?;
        activate(pool, &agent.config.agent_id, json!([])).await?;

        let busy = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        let mut blocker = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('admin-sanction:'||$1,0))")
            .bind(&busy.admin_operation_id)
            .execute(&mut *blocker)
            .await?;
        agent.deliver(json!([&busy])).await.map_err(code)?;
        blocker.rollback().await?;
        assert_terminal(
            pool,
            &agent.transport.take_results().map_err(code)?,
            &busy,
            "ADM_BUSY",
        )
        .await?;

        let mut conflicting_delivery = busy.clone();
        refresh_delivery(&mut conflicting_delivery);
        conflicting_delivery.params["decision_revision"] = json!(2);
        resign(&mut conflicting_delivery)?;
        agent
            .deliver(json!([&conflicting_delivery]))
            .await
            .map_err(code)?;
        assert_terminal(
            pool,
            &agent.transport.take_results().map_err(code)?,
            &conflicting_delivery,
            "ADM_IDEMPOTENCY_CONFLICT",
        )
        .await?;

        let conflict = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        let mut prior = conflict.clone();
        refresh_delivery(&mut prior);
        sqlx::query("INSERT INTO admin_idempotency(admin_operation_id,params_digest,result) VALUES ($1::uuid,'legacy-binding',$2)")
            .bind(&conflict.admin_operation_id)
            .bind(sqlx::types::Json(response(&prior)))
            .execute(pool)
            .await?;
        agent.deliver(json!([&conflict])).await.map_err(code)?;
        // The retained result already occupies this operation, so the refusal
        // is audited without opening an effect attempt.
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["request_id"], conflict.request_id);
        assert_eq!(posts[0]["error"]["code"], "ADM_IDEMPOTENCY_CONFLICT");
        let refused: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM admin_effect_attempts WHERE operation_id=$1::uuid),
                    (SELECT count(*) FROM admin_command_ledger
                     WHERE ledger_id=$2::uuid AND error_code='ADM_IDEMPOTENCY_CONFLICT')",
        )
        .bind(&conflict.admin_operation_id)
        .bind(posts[0]["game_ledger_id"].as_str().ok_or("missing refusal ledger")?)
        .fetch_one(pool)
        .await?;
        assert_eq!(refused, (0, 1));

        let op = Operation::PlayerKick;
        let mut kick = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        kick.operation = op.name().into();
        kick.operation_version = 2;
        kick.risk_class = op.minimum();
        kick.actor.permission = op.permission().into();
        kick.params = json!({"expected_game_session_id":uuid::Uuid::now_v7().to_string(),"expected_session_generation":"2"});
        resign(&mut kick)?;
        agent.policy.operations.insert(
            op.name().into(),
            OperationPolicy {
                min_risk_class: op.minimum(),
                allowed_permissions: [op.permission().into()].into(),
                worlds: [WORLD.into()].into(),
            },
        );
        agent.config.node_admin = Some(NodeAdminConfig {
            socket_path: std::env::temp_dir()
                .join(format!("missing-adm-{}.sock", uuid::Uuid::now_v7())),
            world_id: WORLD.into(),
            node_id: uuid::Uuid::now_v7().to_string(),
            node_uid: 1,
        });
        agent.deliver(json!([&kick])).await.map_err(code)?;
        assert_terminal(
            pool,
            &agent.transport.take_results().map_err(code)?,
            &kick,
            "ADM_TARGET_UNAVAILABLE",
        )
        .await?;

        // The node's bounded-session refusal is terminal evidence, just
        // like a connection failure before a command frame is issued.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::{UnixListener, UnixStream};
        let route = agent
            .config
            .node_admin
            .as_mut()
            .ok_or("missing node route")?;
        let path = route.socket_path.clone();
        let listener = UnixListener::bind(&path)?;
        let (peer, _other) = UnixStream::pair()?;
        route.node_uid = peer.peer_cred()?.uid();
        let mut limited = kick.clone();
        refresh_delivery(&mut limited);
        limited.admin_operation_id = uuid::Uuid::now_v7().to_string();
        resign(&mut limited)?;
        let server = async {
            let (mut socket, _) = listener.accept().await?;
            let length = socket.read_u32().await? as usize;
            if length > NODE_ADMIN_MAX_FRAME {
                return Err("oversized test frame".into());
            }
            let mut frame = vec![0; length];
            socket.read_exact(&mut frame).await?;
            let received: NodeAdminRequest = serde_json::from_slice(&frame)?;
            assert_eq!(received.request.request_id, limited.request_id);
            let reply = serde_json::to_vec(&NodeAdminReply::NotIssued {
                code: ErrorCode::AdmLimitExceeded,
            })?;
            socket.write_u32(u32::try_from(reply.len())?).await?;
            socket.write_all(&reply).await?;
            Ok::<(), WireError>(())
        };
        let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::try_join!(server, async {
                agent
                    .deliver(json!([&limited]))
                    .await
                    .map_err(|error| -> WireError { code(error).into() })
            })
        })
        .await;
        std::fs::remove_file(path)?;
        result??;
        assert_terminal(
            pool,
            &agent.transport.take_results().map_err(code)?,
            &limited,
            "ADM_LIMIT_EXCEEDED",
        )
        .await?;

        let mut expired = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        expired.expires_at = expired.issued_at.clone();
        expired.issued_at = time::OffsetDateTime::from_unix_timestamp(agent.clock.0 - 60)?
            .format(&time::format_description::well_known::Rfc3339)?;
        expired.actor.step_up_at = Some(expired.issued_at.clone());
        resign(&mut expired)?;
        agent
            .store
            .journal(
                &agent.config.agent_id,
                agent.config.owner_epoch,
                &expired,
                "expired-delivery-binding",
            )
            .await
            .map_err(code)?;
        agent
            .store
            .save_delivery(
                &agent.config.agent_id,
                agent.config.owner_epoch,
                &expired,
                &json!({"stale":true}),
            )
            .await
            .map_err(code)?;
        let saved_body: Option<Value> =
            sqlx::query_scalar("SELECT body FROM admin_result_delivery WHERE request_id=$1::uuid")
                .bind(&expired.request_id)
                .fetch_one(pool)
                .await?;
        assert!(saved_body.is_none());
        agent.reconcile().await.map_err(code)?;
        assert_terminal(
            pool,
            &agent.transport.take_results().map_err(code)?,
            &expired,
            "ADM_EXPIRED",
        )
        .await?;
        Ok(())
    })
}

#[test]
fn postgres_activated_sanction_preview_posts_without_persisting_the_decision()
-> Result<(), WireError> {
    run_optional(async |pool| {
        let mut agent = setup_delivery_repair(pool).await?;
        let mut r = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
        r.dry_run = true;
        resign(&mut r)?;
        activate(pool, &agent.config.agent_id, json!([{
            "operation":r.operation,"version":r.operation_version,"permission":r.actor.permission,
            "admin_id":r.actor.admin_id,
            "target":{"world_id":WORLD,"node_id":null,"character_id":CHARACTER,"account_ref":ACCOUNT}
        }])).await?;
        agent.deliver(json!([&r])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["status"], "succeeded");
        assert!(posts[0]["dry_run_preview"]["effects"].is_array());
        assert!(posts[0]["game_ledger_id"].is_null());
        let (state, effects): (String, i64) = sqlx::query_as(
            "SELECT state, (SELECT count(*) FROM game_platform_enforcement_receipts
                             WHERE operation_id = a.operation_id)
             FROM admin_effect_attempts a WHERE request_id=$1::uuid",
        )
        .bind(&r.request_id)
        .fetch_one(pool)
        .await?;
        assert_eq!((state.as_str(), effects), ("committed", 0));
        Ok(())
    })
}

#[test]
fn postgres_first_activation_preserves_legacy_receipt_without_saved_body() -> Result<(), WireError>
{
    run_optional(async |pool| legacy_delivery_across_activation(pool, false, false).await)
}

#[test]
fn postgres_first_activation_preserves_legacy_receipt_with_saved_body() -> Result<(), WireError> {
    run_optional(async |pool| legacy_delivery_across_activation(pool, true, false).await)
}

#[test]
fn postgres_live_legacy_redelivery_across_activation_posts_original_receipt()
-> Result<(), WireError> {
    run_optional(async |pool| legacy_delivery_across_activation(pool, false, true).await)
}

async fn legacy_delivery_across_activation(
    pool: &sqlx::PgPool,
    save_body: bool,
    live_redelivery: bool,
) -> Result<(), WireError> {
    let mut agent = setup_delivery_repair(pool).await?;
    let r = timed_ban(pool, &mut agent.clock, &mut agent.policy).await?;
    let response = agent.process(&r).await.map_err(code)?;
    assert_eq!(response.status, Status::Succeeded, "{:?}", response.error);
    let body = serde_json::to_value(response)?;
    if save_body {
        agent
            .store
            .save_delivery(&agent.config.agent_id, agent.config.owner_epoch, &r, &body)
            .await
            .map_err(code)?;
        // Saving imposes backoff. Make the exact fixture row due for recovery.
        sqlx::query("UPDATE admin_result_delivery SET retry_at=clock_timestamp() WHERE request_id=$1::uuid")
            .bind(&r.request_id)
            .execute(pool)
            .await?;
    }
    activate(pool, &agent.config.agent_id, json!([])).await?;
    if live_redelivery {
        agent.deliver(json!([&r])).await.map_err(code)?;
    } else {
        agent.reconcile().await.map_err(code)?;
    }
    assert_eq!(
        agent.transport.take_results().map_err(code)?,
        std::slice::from_ref(&body)
    );
    let deliveries: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE retry_at='infinity' AND request=$1 AND body=$2)
         FROM admin_result_delivery",
    )
    .bind(sqlx::types::Json(&r))
    .bind(&body)
    .fetch_one(pool)
    .await?;
    assert_eq!(deliveries, (1, 1));
    Ok(())
}

async fn setup_delivery_repair(
    pool: &sqlx::PgPool,
) -> Result<
    Agent<crate::tests::channel::FakeTransport, PostgresStore, crate::tests::channel::FixedClock>,
    WireError,
> {
    let agent = setup(pool).await?;
    // Isolate delivery behavior from the enforcement CHECK grant tracked by #3847.
    sqlx::query(
        "GRANT EXECUTE ON FUNCTION game_character_is_uuid_v7(uuid) TO oteryn_game_admin_agent",
    )
    .execute(pool)
    .await?;
    Ok(agent)
}

async fn activate(pool: &sqlx::PgPool, agent: &str, grants: Value) -> Result<(), WireError> {
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_replace_effect_authority('test',1,$1)")
            .bind(grants)
            .fetch_one(pool)
            .await?
    );
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner($1,$2,1)")
            .bind(format!("world/{WORLD}"))
            .bind(agent)
            .fetch_one(pool)
            .await?
    );
    Ok(())
}

async fn timed_ban(
    pool: &sqlx::PgPool,
    clock: &mut crate::tests::channel::FixedClock,
    policy: &mut crate::policy::Policy,
) -> Result<Request, WireError> {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(pool)
            .await?;
    clock.0 = now;
    for signer in &mut policy.signers {
        signer.not_before = OffsetDateTime::from_unix_timestamp(now - 3600)?.format(&Rfc3339)?;
        signer.not_after = OffsetDateTime::from_unix_timestamp(now + 3600)?.format(&Rfc3339)?;
    }
    let mut r = command(
        Operation::SanctionBanCharacter,
        json!({"world_id":WORLD,"character_id":CHARACTER}),
        json!({
            "sanction_stream_id":uuid::Uuid::now_v7().to_string(),
            "decision_revision":1,
            "effective_at_ms":now * 1000,
        }),
    )?;
    r.issued_at = OffsetDateTime::from_unix_timestamp(now - 1)?.format(&Rfc3339)?;
    r.expires_at = OffsetDateTime::from_unix_timestamp(now + 120)?.format(&Rfc3339)?;
    r.actor.step_up_at = Some(r.issued_at.clone());
    resign(&mut r)?;
    Ok(r)
}

async fn assert_terminal(
    pool: &sqlx::PgPool,
    posts: &[Value],
    r: &Request,
    error: &str,
) -> Result<(), WireError> {
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["request_id"], r.request_id);
    assert_eq!(posts[0]["error"]["code"], error);
    let linked: (String, String, bool, bool, bool) = sqlx::query_as(
        "SELECT a.state, l.error_code, d.retry_at='infinity', d.request=$3, d.body=$4
         FROM admin_effect_attempts a
         JOIN admin_command_ledger l ON l.ledger_id = (a.receipt->>'ledger_id')::uuid
         JOIN admin_result_delivery d ON d.request_id=a.request_id
           AND d.agent_id=a.agent_id AND d.owner_epoch=a.owner_epoch
         WHERE a.request_id = $1::uuid AND l.ledger_id = $2::uuid",
    )
    .bind(&r.request_id)
    .bind(posts[0]["game_ledger_id"].as_str().ok_or("missing terminal ledger")?)
    .bind(sqlx::types::Json(r))
    .bind(&posts[0])
    .fetch_one(pool)
    .await
    .map_err(|e| format!("{} {error}: {e}", r.operation))?;
    assert_eq!(linked, ("no_effect".into(), error.into(), true, true, true));
    Ok(())
}
