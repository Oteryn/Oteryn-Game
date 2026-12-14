#![cfg(feature = "test-support")]

use crate::item_transfer_postgres_cases as fixture;
use fixture::{
    CHANNEL, CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use oteryn_admin_contracts::adm_g10::result_metadata;
use oteryn_admin_contracts::{
    EffectLedgerEvidence, EffectLedgerReceipt, EffectLedgerStatus, ErrorCode, NodeAdminReply,
    NodeAdminRequest, NodeReceipt, Operation, Request, effect_command_digest, parse_json, sign,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, EffectLedgerRead, read_effect_ledger, register_effect_attempt,
};
use production_server::node::AdmG10Route;
use serde_json::{Value, json};
use sqlx::types::Uuid;

#[test]
fn adm_g10_production_node_grant_preview_commit_replay_and_refusals() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_g10_node").await?;
                    let result = exercise_grant(&h).await;
                    h.cleanup().await?;
                    result
                })
            })()
            .map_err(debug)
        })?
        .join()
        .map_err(|_| "ADM-G10 node worker failed")??;
    Ok(())
}

async fn exercise_grant(h: &Harness) -> TestResult {
    const VECTORS: &[u8] = include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.gm.grant.vectors.json"
    );
    let examples = parse_json(VECTORS).map_err(debug)?;
    let mut draft: Request =
        serde_json::from_value(examples["cases"]["preview"]["request"].clone())?;
    let target = super::adm_g10_value_changes::fixture_target(h).await?;
    let roster = super::adm_g10_value_changes::prepare_enrollment(h, target).await?;
    draft.target.character_id = Some(Uuid::from_bytes(id(CHARACTER)).to_string());
    draft.target.world_id = Some(Uuid::from_bytes(id(WORLD)).to_string());
    draft.target.account_ref = Some(target.account.to_string());
    let times: (String, String, String) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '2 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '1 hour','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    )
    .fetch_one(&h.pool)
    .await?;
    (draft.issued_at, draft.expires_at) = (times.0, times.1);
    draft.actor.step_up_at = Some(draft.issued_at.clone());
    draft.params["grant_expires_at"] = json!(times.2);
    draft.params["expected_roster_revision"] = json!(roster);
    let mut resolved = serde_json::to_value(&draft.target)?;
    let channel = Uuid::from_bytes(id(CHANNEL)).to_string();
    resolved["channel_id"] = Value::String(channel.clone());
    let grant = json!({
        "admin_id": &draft.actor.admin_id, "target": resolved, "operation": Operation::PlayerGmGrant.name(),
        "version": 1, "permission": Operation::PlayerGmGrant.permission(),
    });
    let installed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
            .bind(json!([grant]))
            .fetch_one(&h.pool)
            .await?;
    assert!(installed);
    let world = draft.target.world_id.clone().ok_or("no WorldId")?;
    let owned: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,'test-agent',1)")
        .bind(format!("world/{world}"))
        .fetch_one(&h.pool)
        .await?;
    assert!(owned);

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let route = AdmG10Route {
        root: &h.root,
        authority: &authority,
        registration: h.node.fact(),
        world,
        channel,
        generation: 1,
        native: None,
    };

    let preview_request = registered(h, &draft, 101).await?;
    let preview = completed(route.process(preview_request).await)?;
    assert!(result_metadata(&preview.result).is_none());
    let digest = preview.preview.ok_or("no preview")?.digest;
    let before_effect: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_adm_g10_pending_gm_grants")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(before_effect, 0);

    let mut execute = draft.clone();
    execute.dry_run = false;
    execute.params["preview_digest"] = json!(digest);
    let mut broken = execute.clone();
    broken.params["account_ref"] = json!(target.account.to_string());
    let bad = rejected(route.process(signed(broken, 102)?).await)?;
    assert_eq!(bad, ErrorCode::AdmInvalidParams);

    let mut expired = execute.clone();
    expired.expires_at.clone_from(&expired.issued_at);
    let expired = registered(h, &expired, 103).await?;
    assert_eq!(
        rejected(route.process(expired).await)?,
        ErrorCode::AdmExpired
    );

    // A changed enrollment revision preserves scope and invalidates only the
    // reviewed preview. A new dry run observes the current revision.
    sqlx::query("UPDATE game_adm_g10_staff_enrollment SET revision=revision+1")
        .execute(&h.pool)
        .await?;
    let stale = registered(h, &execute, 104).await?;
    assert_eq!(
        rejected(route.process(stale).await)?,
        ErrorCode::AdmPreviewStale
    );
    let new_preview = completed(route.process(registered(h, &draft, 105).await?).await)?;
    execute.params["preview_digest"] = json!(new_preview.preview.ok_or("no new preview")?.digest);

    let request = registered(h, &execute, 106).await?;
    let first = completed(route.process(request.clone()).await)?;
    let replay = completed(route.process(request.clone()).await)?;
    assert_eq!(serde_json::to_value(&first)?, serde_json::to_value(replay)?);
    let mut conflicting = request;
    let original_digest = effect_command_digest(&conflicting.request).map_err(debug)?;
    conflicting.request.params["principal"] = json!("other-principal");
    conflicting.request.signature = sign(
        &conflicting.request,
        &ed25519_dalek::SigningKey::from_bytes(&[7; 32]),
    )
    .map_err(debug)?;
    assert_new_delivery_conflict(h, &conflicting, &original_digest, 108).await?;
    assert_eq!(
        rejected(route.process(conflicting).await)?,
        ErrorCode::AdmIdempotencyConflict
    );

    let effect: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_adm_g10_pending_gm_grants),
                (SELECT count(*) FROM admin_node_receipts WHERE request_id=$1::uuid)",
    )
    .bind(&first.request_id)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(effect, (1, 1));
    assert_revoked(h, &route, &execute, 107, None).await?;
    assert_only_committed_audit(h, &first, Operation::PlayerGmGrant).await?;
    Ok(())
}

fn signed(mut request: Request, number: u8) -> TestResult<NodeAdminRequest> {
    request.request_id = Uuid::from_bytes(id(number)).to_string();
    request.admin_operation_id.clone_from(&request.request_id);
    request.signature =
        sign(&request, &ed25519_dalek::SigningKey::from_bytes(&[7; 32])).map_err(debug)?;
    Ok(NodeAdminRequest {
        agent_id: "test-agent".to_owned(),
        request,
    })
}

async fn registered(h: &Harness, request: &Request, number: u8) -> TestResult<NodeAdminRequest> {
    let input = signed(request.clone(), number)?;
    let mut tx = h.pool.begin().await?;
    assert_eq!(
        register_effect_attempt(
            &mut tx,
            &serde_json::to_value(&input.request)?,
            &effect_command_digest(&input.request).map_err(debug)?,
            &input.agent_id,
            1,
        )
        .await
        .map_err(debug)?,
        Attempt::Registered,
    );
    tx.commit().await?;
    Ok(input)
}

fn completed(reply: NodeAdminReply) -> TestResult<NodeReceipt> {
    match reply {
        NodeAdminReply::Completed { receipt } => Ok(*receipt),
        other => Err(format!("expected a committed node receipt, received {other:?}").into()),
    }
}

fn rejected(reply: NodeAdminReply) -> TestResult<ErrorCode> {
    match reply {
        NodeAdminReply::NotIssued { code } => Ok(code),
        other => Err(format!("expected a pre-effect refusal, received {other:?}").into()),
    }
}

#[test]
fn adm_g10_production_node_stats_preview_commit_replay_and_refusals() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_g10_node_stats").await?;
                    let result = exercise_stats(&h).await;
                    h.cleanup().await?;
                    result
                })
            })()
            .map_err(debug)
        })?
        .join()
        .map_err(|_| "ADM-G10 stats node worker failed")??;
    Ok(())
}

async fn exercise_stats(h: &Harness) -> TestResult {
    use oteryn_gameplay_content::content::{
        qualified_native_gameplay_test_state, qualify_native_entry_room_from_gameplay_manifest,
    };
    const VECTORS: &[u8] = include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.stats.set.vectors.json"
    );
    let fixture = parse_json(VECTORS).map_err(debug)?;
    let mut draft: Request =
        serde_json::from_value(fixture["cases"]["preview"]["request"].clone())?;
    let target = super::adm_g10_value_changes::fixture_target(h).await?;
    let manifest =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/spells.manifest.json");
    let room =
        qualify_native_entry_room_from_gameplay_manifest(fixture::scope()?.world_id(), &manifest)?;
    let native = qualified_native_gameplay_test_state(room.compiled())?;
    let training = native
        .training_formula()
        .ok_or("missing native build policy")?;
    let progression = native.progression().ok_or("missing native XP policy")?;
    let policy = progression.policy_for("profile-1", "ruleset-1", training.content_revision())?;

    // Give the pre-seeded harness character the fixture content's verified
    // interpretation. The tested effect must run with all guards enabled.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("UPDATE game_character_roots SET content_revision=$2 WHERE character_id=$1")
        .bind(target.character)
        .bind(&policy.context.content)
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "UPDATE game_character_progression_state
         SET content_revision=$2,simulation_revision=$3,evidence_revision=$4,
             declaration_revision=$5,policy_revision=$6,reward_revision=$7,total_experience=$8
         WHERE character_id=$1",
    )
    .bind(target.character)
    .bind(&policy.context.content)
    .bind(&policy.context.simulation)
    .bind(&policy.context.evidence)
    .bind(&policy.context.declaration)
    .bind(&policy.policy_revision)
    .bind(&policy.reward_revision)
    .bind(policy.thresholds[49].minimum_experience.get())
    .execute(&mut *seed)
    .await?;
    let creation_binding = fixture::bootstrap_binding(&policy.context.content);
    for statement in [
        "UPDATE game_character_operation_receipts SET command_binding=$2 WHERE character_id=$1",
        "UPDATE game_character_bootstrap_intent_floors SET intent_binding=$2
         WHERE issuer_decision_id=(SELECT issuer_decision_id FROM game_character_operation_receipts WHERE character_id=$1)",
    ] {
        sqlx::query(statement).bind(target.character).bind(&creation_binding).execute(&mut *seed).await?;
    }
    seed.commit().await?;
    super::adm_g10_value_changes::take_offline(h, target).await?;

    let (issued_at, expires_at): (String, String) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '2 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    draft.target.character_id = Some(target.character.to_string());
    draft.target.account_ref = Some(target.account.to_string());
    draft.target.world_id = Some(target.world.to_string());
    (draft.issued_at, draft.expires_at) = (issued_at, expires_at);
    draft.actor.step_up_at = Some(draft.issued_at.clone());
    draft.params = json!({"expected_character_revision":"1","changes":{"stamina_minutes":2400}});
    let grant = json!({
        "admin_id": &draft.actor.admin_id, "target": &draft.target, "operation": Operation::PlayerStatsSet.name(),
        "version": 1, "permission": Operation::PlayerStatsSet.permission(),
    });
    let installed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
            .bind(json!([grant]))
            .fetch_one(&h.pool)
            .await?;
    assert!(installed);
    let owned: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,'test-agent',1)")
        .bind(format!("world/{}", target.world))
        .fetch_one(&h.pool)
        .await?;
    assert!(owned);

    let seal = h.recovery.seal_current().map_err(debug)?;
    let control = oteryn_gameplay_durability::durability::DurabilityRoot::connect_test_runtime(
        &format!("{}?options[role]=oteryn_game_control", h.database.url),
    )?;
    control.await_ready().await?;
    let authority = h.root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let route = AdmG10Route {
        root: &control,
        authority: &authority,
        registration: h.node.fact(),
        world: target.world.to_string(),
        channel: Uuid::from_bytes(id(CHANNEL)).to_string(),
        generation: 1,
        native: Some(&native),
    };
    let process = async |request| route.process_with_recovery(request, Some(&seal)).await;
    let preview = completed(process(registered(h, &draft, 111).await?).await)?;
    assert!(result_metadata(&preview.result).is_none());
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM game_adm_g10_admin_outbox")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(events, 0);
    let mut execute = draft;
    execute.dry_run = false;
    execute.params["preview_digest"] = json!(preview.preview.ok_or("no stats preview")?.digest);

    let mut bad = execute.clone();
    bad.params["changes"]["stamina_minutes"] = json!(2521);
    assert_eq!(
        rejected(process(signed(bad, 112)?).await)?,
        ErrorCode::AdmInvalidParams
    );
    let mut expired = execute.clone();
    expired.expires_at.clone_from(&expired.issued_at);
    let expired = registered(h, &expired, 113).await?;
    assert_eq!(
        rejected(process(expired).await)?,
        ErrorCode::AdmExpired
    );

    let committed_request = registered(h, &execute, 114).await?;
    let committed = completed(process(committed_request.clone()).await)?;
    let replay = completed(process(committed_request.clone()).await)?;
    assert_eq!(
        serde_json::to_value(&committed)?,
        serde_json::to_value(replay)?
    );
    let stale = registered(h, &execute, 115).await?;
    assert_eq!(
        rejected(process(stale).await)?,
        ErrorCode::AdmPreviewStale
    );
    let mut conflict = committed_request;
    let original_digest = effect_command_digest(&conflict.request).map_err(debug)?;
    conflict.request.params["changes"]["stamina_minutes"] = json!(2399);
    conflict.request.signature = sign(
        &conflict.request,
        &ed25519_dalek::SigningKey::from_bytes(&[7; 32]),
    )
    .map_err(debug)?;
    assert_new_delivery_conflict(h, &conflict, &original_digest, 117).await?;
    assert_eq!(
        rejected(process(conflict).await)?,
        ErrorCode::AdmIdempotencyConflict
    );
    let durable: (i32, i64, i64) = sqlx::query_as(
        "SELECT stamina_minutes,(SELECT count(*) FROM game_adm_g10_stats_receipts),
                (SELECT count(*) FROM admin_node_receipts WHERE request_id=$2::uuid)
         FROM game_character_build_state WHERE character_id=$1",
    )
    .bind(target.character)
    .bind(&committed.request_id)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(durable, (2400, 1, 1));
    assert_revoked(h, &route, &execute, 116, Some(&seal)).await?;
    assert_only_committed_audit(h, &committed, Operation::PlayerStatsSet).await?;
    Ok(())
}

async fn assert_only_committed_audit(
    h: &Harness,
    receipt: &NodeReceipt,
    operation: Operation,
) -> TestResult {
    let (event_id, _) = result_metadata(&receipt.result).ok_or("missing receipt audit event ID")?;
    let events: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT event_id::text,operation_id::text,operation,event_family,source
         FROM game_adm_g10_admin_outbox",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        events,
        [(
            event_id.to_owned(),
            receipt.operation_id.clone(),
            operation.name().to_owned(),
            "ADMIN_ACTION".to_owned(),
            "ADMIN".to_owned(),
        )]
    );
    let anl_outbox_exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('game_adm_g10_anl_outbox') IS NOT NULL",
    ).fetch_one(&h.pool).await?;
    assert!(anl_outbox_exists, "committed {operation:?} has no ANL ADMIN_ACTION outbox");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_adm_g10_anl_outbox")
            .fetch_one(&h.pool)
            .await?,
        1,
    );
    let (wire, requester, authority_revision, bound_receipt): (Vec<u8>, String, i64, Uuid) =
        sqlx::query_as(
            "SELECT o.envelope,a.requester,a.authority_revision,o.receipt_id
             FROM game_adm_g10_anl_outbox o JOIN admin_effect_authorization_audit a USING(request_id)
             WHERE o.event_id=$1::uuid",
        ).bind(event_id).fetch_one(&h.pool).await?;
    let (event, action) = oteryn_gameplay_durability::durability::admin_action_audit::decode_admin_action_envelope(&wire)
        .map_err(debug)?;
    assert_eq!(event.event_id, Uuid::parse_str(event_id)?.as_bytes());
    assert_eq!(action.admin_operation_id, Uuid::parse_str(&receipt.operation_id)?.as_bytes());
    assert_eq!(action.receipt_id, bound_receipt.as_bytes());
    assert_eq!(bound_receipt, Uuid::parse_str(&receipt.ledger_id)?);
    assert_eq!(action.operation, operation.name());
    assert_eq!(action.operator_principal, requester);
    assert_eq!(authority_revision, 1);
    Ok(())
}

async fn assert_revoked(
    h: &Harness,
    route: &AdmG10Route<'_, '_, '_>,
    command: &Request,
    number: u8,
    recovery: Option<&production_server::character_recovery_fence::SealedCharacterRecoveryFence<'_>>,
) -> TestResult {
    let input = registered(h, command, number).await?;
    let revoked: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',2,'[]'::jsonb)")
            .fetch_one(&h.pool)
            .await?;
    assert!(revoked);
    assert_eq!(
        rejected(route.process_with_recovery(input.clone(), recovery).await)?,
        ErrorCode::AdmForbidden
    );
    // Both phases must hide missing target state when authority has been revoked.
    for (offset, dry_run) in [(18, true), (19, false)] {
        let mut missing = command.clone();
        missing.target.character_id = Some(Uuid::from_bytes(id(200)).to_string());
        missing.dry_run = dry_run;
        if dry_run {
            missing.params.as_object_mut().ok_or("params")?.remove("preview_digest");
        }
        let missing = registered(h, &missing, number + offset).await?;
        assert_eq!(rejected(route.process_with_recovery(missing, recovery).await)?, ErrorCode::AdmForbidden);
    }
    let digest = effect_command_digest(&input.request).map_err(debug)?;
    let cut = EffectLedgerRead {
        issuer: "platform/test",
        operation_id: &input.request.admin_operation_id,
        intent_digest: &digest,
        previous_request_id: &input.request.request_id,
        agent_id: &input.agent_id,
        owner_epoch: 1,
    };
    let mut tx = h.pool.begin().await?;
    let cut: EffectLedgerEvidence = serde_json::from_value(
        read_effect_ledger(&mut tx, &cut, Some("ADM_FORBIDDEN"))
            .await?
            .ok_or("missing sealed refusal")?,
    )?;
    tx.commit().await?;
    assert_eq!(cut.status, EffectLedgerStatus::NoEffect);
    assert!(matches!(
        cut.receipt,
        Some(EffectLedgerReceipt::NoEffect(ref receipt)) if receipt.reason == ErrorCode::AdmForbidden
    ));
    assert_eq!(
        rejected(route.process_with_recovery(input, recovery).await)?,
        ErrorCode::AdmIdempotencyConflict
    );
    Ok(())
}

async fn assert_new_delivery_conflict(
    h: &Harness,
    request: &NodeAdminRequest,
    original_digest: &str,
    number: u8,
) -> TestResult {
    let mut conflict = signed(request.request.clone(), number)?;
    conflict
        .request
        .admin_operation_id
        .clone_from(&request.request.admin_operation_id);
    conflict.request.signature = sign(
        &conflict.request,
        &ed25519_dalek::SigningKey::from_bytes(&[7; 32]),
    )
    .map_err(debug)?;
    let digest = effect_command_digest(&conflict.request).map_err(debug)?;
    assert_ne!(digest, original_digest);
    let mut tx = h.pool.begin().await?;
    assert_eq!(
        register_effect_attempt(
            &mut tx,
            &serde_json::to_value(&conflict.request)?,
            &digest,
            &conflict.agent_id,
            1,
        )
        .await
        .map_err(debug)?,
        Attempt::ConflictRecorded,
    );
    tx.commit().await?;
    let query = EffectLedgerRead {
        issuer: "platform/test",
        operation_id: &conflict.request.admin_operation_id,
        intent_digest: original_digest,
        previous_request_id: &conflict.request.request_id,
        agent_id: &conflict.agent_id,
        owner_epoch: 1,
    };
    let mut tx = h.pool.begin().await?;
    let evidence: EffectLedgerEvidence = serde_json::from_value(
        read_effect_ledger(&mut tx, &query, None)
            .await?
            .ok_or("missing durable conflict refusal")?,
    )?;
    tx.commit().await?;
    assert_eq!(evidence.status, EffectLedgerStatus::NoEffect);
    assert!(matches!(
        evidence.receipt,
        Some(EffectLedgerReceipt::NoEffect(receipt)) if receipt.reason == ErrorCode::AdmIdempotencyConflict
    ));
    Ok(())
}
