use crate::item_transfer_postgres_cases as native;
use native::{Harness, TestResult};
use oteryn_admin_contracts::{
    Approval, ConfiscationRefusal, EffectApprovalEvidence, EffectPreview, ErrorCode,
    ItemCorrectionPreviewImpact, NodeReceipt, NodeResult, Request, digest, effect_command_digest,
    node_command_binding, signed_bytes,
};
use production_server::admin_item_confiscation::{
    ConfiscationPreviewPolicy, PreviewFailure, dispatch_confiscation, preview_confiscation,
    read_confiscation_candidate,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

pub(super) const REQUEST: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemCommitRole {
    Control,
    Runtime,
}

impl ItemCommitRole {
    pub(super) fn set_role(self) -> &'static str {
        match self {
            Self::Control => "SET ROLE oteryn_game_control",
            Self::Runtime => "SET ROLE oteryn_game_runtime",
        }
    }

    pub(super) fn set_local_role(self) -> &'static str {
        match self {
            Self::Control => "SET LOCAL ROLE oteryn_game_control",
            Self::Runtime => "SET LOCAL ROLE oteryn_game_runtime",
        }
    }
}

#[test]
fn postgres_confiscation_previews_and_commits_as_control() -> TestResult {
    confiscation_case(ItemCommitRole::Control)
}

#[test]
fn postgres_confiscation_previews_and_commits_as_runtime() -> TestResult {
    confiscation_case(ItemCommitRole::Runtime)
}

fn confiscation_case(role: ItemCommitRole) -> TestResult {
    let Some(admin) = native::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                native::runtime()?.block_on(async {
                    let harness = Harness::create(admin, "gpo_9_confiscation").await?;
                    let result = exercise_owner(&harness, role).await;
                    harness.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "confiscation worker failed")?
        .map_err(Into::into)
}

fn enabled(request: &Request) -> TestResult<ConfiscationPreviewPolicy> {
    Ok(ConfiscationPreviewPolicy {
        enabled_worlds: vec![Uuid::parse_str(
            request
                .target
                .world_id
                .as_deref()
                .ok_or("missing WorldId")?,
        )?],
    })
}

async fn exercise_owner(h: &Harness, role: ItemCommitRole) -> TestResult {
    let seal = h.recovery.seal_current().map_err(native::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(native::debug)?;
    let bag = h.mint(&authority, native::BACKPACK, 1).await?;
    h.committed(
        &authority,
        native::to_slot(native::command(1)?, bag, native::backpack_facts()),
    )
    .await?;
    let item = h.mint(&authority, native::STONE, 1).await?;
    h.committed(
        &authority,
        native::to_backpack(
            native::command(2)?,
            item,
            native::facts(
                native::STONE,
                crate::durability::item_transfer::ItemStackClass::NonStackable,
            ),
        ),
    )
    .await?;
    let mut request = request_for_item(&h.pool, item).await?;
    let policy = enabled(&request)?;
    assert_eq!(
        preview_confiscation(&h.pool, &policy, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmPreconditionFailed))
    );

    // The fixture's seeded session has no runtime actor. Close the session and
    // release its holder while keeping admission and item constraints active.
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE game_session_id=$1",
    )
    .bind(Uuid::from_bytes(native::id(native::SESSION)))
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL
          WHERE character_id=$1",
    )
    .bind(Uuid::from_bytes(native::id(native::CHARACTER)))
    .execute(&h.pool)
    .await?;

    let candidate =
        read_confiscation_candidate(&h.pool, &policy, &request.target, &native::uuid_text(item))
            .await
            .map_err(native::debug)?;
    assert_eq!(
        candidate.expected_inventory_revision,
        request.params["expected_inventory_revision"]
    );
    assert_eq!(
        candidate.expected_custody_revision,
        request.params["expected_custody_revision"]
    );
    assert_eq!(candidate.provenance_ref, request.params["provenance_ref"]);
    let mut reader = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *reader)
        .await?;
    let read_api: Value =
        sqlx::query_scalar("SELECT game_admin_read_item_candidate($1,'confiscation',$2)")
            .bind(sqlx::types::Json(&request.target))
            .bind(Uuid::from_bytes(item))
            .fetch_one(&mut *reader)
            .await?;
    assert_eq!(
        digest(&read_api["inventory_revision_input"]).map_err(native::debug)?,
        candidate.expected_inventory_revision
    );
    reader.rollback().await?;
    assert_eq!(candidate.quantity, 1);
    let before = h.footprint().await?;
    request.params["preview_digest"] = Value::Null;
    let mut reader = h.pool.acquire().await?;
    sqlx::query(role.set_role()).execute(&mut *reader).await?;
    let first = preview_confiscation(&mut *reader, &policy, &request).await;
    sqlx::query("RESET ROLE").execute(&mut *reader).await?;
    drop(reader);
    let first = first.map_err(native::debug)?;
    let repeated = preview_confiscation(&h.pool, &policy, &request)
        .await
        .map_err(native::debug)?;
    assert_eq!(first.preview.digest, repeated.preview.digest);
    assert_eq!(first.item_instance_id, native::uuid_text(item));
    assert_eq!(first.parent_item_instance_id, native::uuid_text(bag));
    assert_eq!(first.quantity, 1);
    assert_eq!(h.footprint().await?, before);

    let good = request.clone();
    request.expires_at.clone_from(&request.issued_at);
    assert_eq!(
        preview_confiscation(&h.pool, &policy, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmExpired))
    );
    request = good.clone();
    request.params["expected_custody_revision"] = json!("1");
    assert_eq!(
        preview_confiscation(&h.pool, &policy, &request).await.err(),
        Some(PreviewFailure::NotIssued(ErrorCode::AdmPreviewStale))
    );
    request = good.clone();
    request.params["provenance_ref"] = json!(native::uuid_text(native::id(17)));
    assert_eq!(
        preview_confiscation(&h.pool, &policy, &request).await.err(),
        Some(PreviewFailure::CustodyRefusal(
            ConfiscationRefusal::ProvenanceUnverified
        ))
    );
    request = good.clone();
    request.params["quantity"] = json!(2);
    assert_eq!(
        preview_confiscation(&h.pool, &policy, &request).await.err(),
        Some(PreviewFailure::CustodyRefusal(
            ConfiscationRefusal::ItemCustodyMismatch
        ))
    );
    assert_eq!(h.footprint().await?, before);
    confiscation_effect_conserves_instance_and_rolls_back_with_outer_transaction(
        &h.pool, good, first, item, role,
    )
    .await?;
    eprintln!("GPO9_CONFISCATION_OWNER_POSTGRES_EXECUTED");
    Ok(())
}

pub(super) async fn replace_item_grants(pool: &PgPool, revision: i64, grants: Value) -> TestResult {
    let installed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(revision)
            .bind(grants)
            .fetch_one(pool)
            .await?;
    assert!(installed);
    Ok(())
}

pub(super) fn item_grant(request: &Request, actor: &str) -> Value {
    json!({
        "admin_id": actor,
        "operation": request.operation,
        "version": request.operation_version,
        "permission": request.actor.permission,
        "target": request.target
    })
}

pub(super) const AGENT: &str = "item-qualification-agent";

pub(super) async fn record_item_preview(
    pool: &PgPool,
    request: &Request,
    impact: ItemCorrectionPreviewImpact,
    result: NodeResult,
) -> TestResult<String> {
    use oteryn_gameplay_durability::admin_effects::{
        authorize_effect, register_effect_attempt, store_effect_preview,
    };
    let route = format!(
        "world/{}",
        request.target.world_id.as_deref().ok_or("world")?
    );
    sqlx::query("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(route)
        .bind(AGENT)
        .execute(pool)
        .await?;
    let preview = EffectPreview::new(request, impact).map_err(native::debug)?;
    let digest = preview.digest().map_err(native::debug)?;
    let json_request = serde_json::to_value(request)?;
    let mut tx = pool.begin().await?;
    register_effect_attempt(
        &mut tx,
        &json_request,
        &effect_command_digest(request).map_err(native::debug)?,
        AGENT,
        1,
    )
    .await
    .map_err(native::debug)?;
    authorize_effect(
        &mut tx,
        &json_request,
        &[serde_json::to_value(&request.target)?],
    )
    .await
    .map_err(native::debug)?;
    store_effect_preview(
        &mut tx,
        &json_request,
        &digest,
        &serde_json::to_value(preview)?,
    )
    .await
    .map_err(native::debug)?;
    let mut envelope = match &result {
        NodeResult::CharacterItemCompensate(
            oteryn_admin_contracts::CompensationResult::Preview(preview),
        ) => preview.preview.clone(),
        NodeResult::CharacterItemConfiscate(
            oteryn_admin_contracts::ConfiscationResult::Preview(preview),
        ) => preview.preview.clone(),
        _ => return Err("expected a preview projection".into()),
    };
    envelope.digest.clone_from(&digest);
    record_item_receipt(&mut tx, request, result, Some(envelope)).await?;
    tx.commit().await?;
    Ok(digest)
}

pub(super) async fn record_item_receipt(
    tx: &mut sqlx::PgTransaction<'_>,
    request: &Request,
    result: NodeResult,
    preview: Option<oteryn_admin_contracts::Preview>,
) -> TestResult<NodeReceipt> {
    let ledger_id = sqlx::query_scalar("SELECT uuidv7()::text")
        .fetch_one(&mut **tx)
        .await?;
    let receipt = NodeReceipt {
        ledger_id,
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at: request.issued_at.clone(),
        preview,
        preview_revision: None,
        result,
    };
    oteryn_gameplay_durability::admin_effects::record_effect_attempt(
        tx,
        &serde_json::to_value(request)?,
        AGENT,
        &serde_json::to_value(&receipt)?,
    )
    .await
    .map_err(native::debug)?;
    Ok(receipt)
}

pub(super) async fn commit_item_receipt(
    tx: &mut sqlx::PgTransaction<'_>,
    request: &Request,
    result: NodeResult,
    role: ItemCommitRole,
) -> TestResult<NodeReceipt> {
    if role == ItemCommitRole::Runtime {
        return record_item_receipt(tx, request, result, None).await;
    }
    let receipt: Option<sqlx::types::Json<NodeReceipt>> = sqlx::query_scalar(
        "SELECT game_admin_finalize_offline_receipt($1,$2,$3,$4,$5,$6,'null'::jsonb,NULL)",
    )
    .bind(sqlx::types::Json(request))
    .bind(AGENT)
    .bind(node_command_binding(request).map_err(native::debug)?)
    .bind(signed_bytes(request).map_err(native::debug)?)
    .bind(digest(&request.params).map_err(native::debug)?)
    .bind(sqlx::types::Json(result))
    .fetch_one(&mut **tx)
    .await?;
    receipt.map(|receipt| receipt.0).ok_or_else(|| "missing item commit receipt".into())
}

pub(super) async fn register_item_execution(pool: &PgPool, request: &Request) -> TestResult {
    let mut tx = pool.begin().await?;
    let status = oteryn_gameplay_durability::admin_effects::register_effect_attempt(
        &mut tx,
        &serde_json::to_value(request)?,
        &effect_command_digest(request).map_err(native::debug)?,
        AGENT,
        1,
    )
    .await
    .map_err(native::debug)?;
    assert_eq!(
        status,
        oteryn_gameplay_durability::admin_effects::Attempt::Registered
    );
    tx.commit().await?;
    Ok(())
}

pub(super) async fn assert_exact_replay(
    pool: &PgPool,
    request: &Request,
    receipt: &NodeReceipt,
) -> TestResult {
    use oteryn_gameplay_durability::admin_effects::{
        Attempt, AttemptError, EffectLedgerRead, lock_effect_attempt, read_effect_ledger,
        register_effect_attempt,
    };

    let mut tx = pool.begin().await?;
    let wire = serde_json::to_value(request)?;
    let digest = effect_command_digest(request).map_err(native::debug)?;
    assert_eq!(
        lock_effect_attempt(&mut tx, &wire, AGENT)
            .await
            .map_err(native::debug)?,
        Attempt::Recorded
    );
    let retained = read_effect_ledger(
        &mut tx,
        &EffectLedgerRead {
            issuer: "platform/test",
            operation_id: &request.admin_operation_id,
            intent_digest: &digest,
            previous_request_id: &request.request_id,
            agent_id: AGENT,
            owner_epoch: 1,
        },
        None,
    )
    .await?
    .ok_or("missing effect ledger")?;
    assert_eq!(retained["receipt"], serde_json::to_value(receipt)?);
    let mut conflicting = request.clone();
    conflicting
        .reason
        .as_mut()
        .ok_or("missing case")?
        .ticket_ref = Some("different-case".into());
    let binding = effect_command_digest(&conflicting).map_err(native::debug)?;
    assert!(matches!(
        register_effect_attempt(
            &mut tx,
            &serde_json::to_value(conflicting)?,
            &binding,
            AGENT,
            1
        )
        .await,
        Err(AttemptError::Conflict)
    ));
    let mut conflicting = request.clone();
    conflicting.request_id = sqlx::query_scalar("SELECT uuidv7()::text")
        .fetch_one(&mut *tx)
        .await?;
    conflicting
        .reason
        .as_mut()
        .ok_or("missing case")?
        .ticket_ref = Some("another-case".into());
    let binding = effect_command_digest(&conflicting).map_err(native::debug)?;
    assert_eq!(
        register_effect_attempt(
            &mut tx,
            &serde_json::to_value(&conflicting)?,
            &binding,
            AGENT,
            1
        )
        .await
        .map_err(native::debug)?,
        Attempt::ConflictRecorded
    );
    let sealed = read_effect_ledger(
        &mut tx,
        &EffectLedgerRead {
            issuer: "platform/test",
            operation_id: &request.admin_operation_id,
            intent_digest: &digest,
            previous_request_id: &conflicting.request_id,
            agent_id: AGENT,
            owner_epoch: 1,
        },
        None,
    )
    .await?
    .ok_or("missing conflicting delivery receipt")?;
    assert_eq!(sealed["receipt"]["reason"], "ADM_IDEMPOTENCY_CONFLICT");
    tx.commit().await?;
    Ok(())
}

async fn confiscation_effect_conserves_instance_and_rolls_back_with_outer_transaction(
    pool: &PgPool,
    mut request: Request,
    preview: oteryn_admin_contracts::ConfiscationPreview,
    item: [u8; 16],
    role: ItemCommitRole,
) -> TestResult {
    let item = Uuid::from_bytes(item);
    let actor = "independent-qualification-approver";
    replace_item_grants(
        pool,
        1,
        json!([
            item_grant(&request, &request.actor.admin_id),
            item_grant(&request, actor),
        ]),
    )
    .await?;
    let preview_digest = record_item_preview(
        pool,
        &request,
        ItemCorrectionPreviewImpact::CharacterItemConfiscate {
            projection: Box::new(preview.clone()),
        },
        NodeResult::CharacterItemConfiscate(oteryn_admin_contracts::ConfiscationResult::Preview(
            preview,
        )),
    )
    .await?;
    let issued: String = sqlx::query_scalar(
        r#"SELECT to_char(timezone('UTC',clock_timestamp()), 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .fetch_one(pool)
    .await?;
    request.dry_run = false;
    request.request_id = native::uuid_text(native::id(88));
    request.admin_operation_id = native::uuid_text(native::id(89));
    request.issued_at.clone_from(&issued);
    request.approvals.push(Approval {
        admin_id: actor.into(),
        approved_at: issued.clone(),
        approval_id: native::uuid_text(native::id(87)),
    });
    request.params["preview_digest"] = json!(preview_digest);
    let mut missing = request.clone();
    missing.request_id = Uuid::now_v7().to_string();
    missing.admin_operation_id = Uuid::now_v7().to_string();
    missing.target.character_id = Some(Uuid::now_v7().to_string());
    register_item_execution(pool, &missing).await?;
    let mut tx = pool.begin().await?;
    assert_eq!(dispatch_confiscation(&mut tx, &missing, AGENT).await,
        Err(PreviewFailure::NotIssued(ErrorCode::AdmForbidden)));
    tx.rollback().await?;

    register_item_execution(pool, &request).await?;
    let mut tx = pool.begin().await?;
    assert_eq!(
        dispatch_confiscation(&mut tx, &request, AGENT).await,
        Err(PreviewFailure::NotIssued(ErrorCode::AdmForbidden))
    );
    tx.rollback().await?;

    let evidence = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: request.approvals[0].approval_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        requester: request.actor.admin_id.clone(),
        approver: actor.into(),
        approved_at: issued.clone(),
        approver_step_up_at: issued,
        authority_revision: 1,
        approval_revision: 1,
        preview_digest,
    };
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(sqlx::types::Json(evidence))
        .fetch_one(pool)
        .await?;
    assert!(saved);
    let mut changed = request.clone();
    changed.params["preview_digest"] =
        json!(digest(&"substituted approval binding").map_err(native::debug)?);
    let mut tx = pool.begin().await?;
    assert_eq!(
        dispatch_confiscation(&mut tx, &changed, AGENT).await,
        Err(PreviewFailure::NotIssued(ErrorCode::AdmIdempotencyConflict))
    );
    tx.rollback().await?;
    let mut expired = request.clone();
    expired.request_id = Uuid::now_v7().to_string();
    expired.admin_operation_id = Uuid::now_v7().to_string();
    expired.expires_at.clone_from(&expired.issued_at);
    register_item_execution(pool, &expired).await?;
    let mut tx = pool.begin().await?;
    assert_eq!(
        dispatch_confiscation(&mut tx, &expired, AGENT).await,
        Err(PreviewFailure::NotIssued(ErrorCode::AdmExpired))
    );
    tx.rollback().await?;
    let original: Value = sqlx::query_scalar(
        "SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=$1",
    )
    .bind(item)
    .fetch_one(pool)
    .await?;

    let mut tx = pool.begin().await?;
    let moved = dispatch_confiscation(&mut tx, &request, AGENT)
        .await
        .map_err(native::debug)?;
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_admin_item_confiscations WHERE item_instance_id=$1)",
    )
    .bind(item)
    .fetch_one(&mut *tx)
    .await?;
    assert!(pending);
    tx.rollback().await?;

    let mut tx = pool.begin().await?;
    sqlx::query(role.set_local_role()).execute(&mut *tx).await?;
    let unauthorized: Value = sqlx::query_scalar(
        "SELECT game_admin_dispatch_item_effect($1,$2,g.lease_generation,
                    e.parent_item_instance_id,e.placed_transaction_id)
         FROM game_item_container_entries e
         JOIN game_durability_admission_character_guards g USING (character_id)
         WHERE e.item_instance_id=$3",
    )
    .bind(sqlx::types::Json(&request))
    .bind(AGENT)
    .bind(item)
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(unauthorized, "ADM_FORBIDDEN");
    let committed = dispatch_confiscation(&mut tx, &request, AGENT)
        .await
        .map_err(native::debug)?;
    assert_eq!(moved, committed);
    let receipt = commit_item_receipt(
        &mut tx,
        &request,
        NodeResult::CharacterItemConfiscate(oteryn_admin_contracts::ConfiscationResult::Committed(
            committed.clone(),
        )),
        role,
    )
    .await?;
    tx.commit().await?;
    assert_exact_replay(pool, &request, &receipt).await?;

    let (retained, old_entry, custody_revision): (Value, bool, String) = sqlx::query_as(
        "SELECT to_jsonb(i), EXISTS (
             SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id
         ), c.custody_revision::text
         FROM game_item_instances i JOIN game_admin_item_confiscations c USING(item_instance_id)
         WHERE i.item_instance_id=$1",
    )
    .bind(item)
    .fetch_one(pool)
    .await?;
    assert_eq!(retained, original);
    assert!(!old_entry);
    assert_eq!(custody_revision, committed.custody_revision);
    assert_eq!(committed.quantity, 1);
    assert!(
        sqlx::query("UPDATE game_item_instances SET quantity=quantity WHERE item_instance_id=$1")
            .bind(item)
            .execute(pool)
            .await
            .is_err()
    );
    let runtime_can_insert: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('oteryn_game_runtime','game_admin_item_confiscations','INSERT')",
    )
    .fetch_one(pool)
    .await?;
    assert!(!runtime_can_insert);
    Ok(())
}

/// Called by the native Bazaar case before its real escrow transaction.
pub(super) async fn request_for_item(pool: &PgPool, item: [u8; 16]) -> TestResult<Request> {
    let mut request: Request = serde_json::from_str(REQUEST)?;
    let item = Uuid::from_bytes(item);
    let (entries, character_revision, bag, placement, bag_revision): (
        Vec<Value>, String, String, String, String,
    ) = sqlx::query_as(
        "SELECT ARRAY(
             SELECT jsonb_build_object(
                'item', i.item_instance_id, 'parent', b.item_instance_id,
                'ordinal', e.placement_ordinal::text, 'placement_transaction', e.placed_transaction_id,
                'definition_family', i.definition_family, 'definition_key', i.definition_production_key,
                'definition_revision', i.definition_revision_ref, 'provenance', i.minted_transaction_id,
                'quantity', i.quantity, 'revision', i.state_revision::text, 'lifecycle', i.lifecycle,
                'has_children', (EXISTS (SELECT 1 FROM game_item_nested_entries n
                                          WHERE n.parent_item_instance_id=i.item_instance_id)
                                 OR EXISTS (SELECT 1 FROM game_item_container_entries child
                                             WHERE child.parent_item_instance_id=i.item_instance_id)
                                 OR EXISTS (SELECT 1 FROM game_item_corpse_container_entries child
                                             WHERE child.parent_item_instance_id=i.item_instance_id))
             )
             FROM game_item_container_entries e
             JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
             WHERE e.parent_item_instance_id=b.item_instance_id ORDER BY e.placement_ordinal
            ), r.character_revision::text, b.item_instance_id::text,
            b.placed_transaction_id::text, bag.state_revision::text
            FROM game_character_roots r
            JOIN game_item_container_slots b ON b.character_id=r.character_id
            JOIN game_item_instances bag ON bag.item_instance_id=b.item_instance_id
            WHERE r.character_id=$1",
    )
    .bind(Uuid::from_bytes(native::id(native::CHARACTER)))
    .fetch_one(pool)
    .await?;
    let item_id = item.to_string();
    let entry = entries
        .iter()
        .find(|entry| entry["item"] == item_id)
        .ok_or("test item not placed in backpack")?;
    request.params["item_instance_id"] = json!(item_id);
    request.params["item_definition_key"] = entry["definition_key"].clone();
    request.params["definition_revision"] = entry["definition_revision"].clone();
    request.params["quantity"] = entry["quantity"].clone();
    request.params["provenance_ref"] = entry["provenance"].clone();
    request.params["expected_custody_revision"] = entry["revision"].clone();
    request.params["expected_inventory_revision"] = json!(
        digest(&(
            "character.item.backpack.revision.v1",
            &request.target,
            character_revision,
            bag,
            placement,
            bag_revision,
            entries,
        ))
        .map_err(native::debug)?
    );
    refresh_window(pool, &mut request).await?;
    Ok(request)
}

pub(super) async fn refresh_window(pool: &PgPool, request: &mut Request) -> TestResult {
    (
        request.issued_at,
        request.expires_at,
        request.actor.step_up_at,
    ) = sqlx::query_as(
        "SELECT to_char(now - interval '1 second', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                to_char(now + interval '59 seconds', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                to_char(now - interval '2 seconds', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
           FROM (SELECT timezone('UTC', clock_timestamp()) AS now) time_check",
    )
    .fetch_one(pool)
    .await?;
    Ok(())
}

pub(super) async fn confiscation_preview_refuses_native_bazaar_custody(
    pool: &PgPool,
    request: &Request,
) -> TestResult {
    assert_eq!(
        preview_confiscation(pool, &enabled(request)?, request)
            .await
            .err(),
        Some(PreviewFailure::CustodyRefusal(
            ConfiscationRefusal::ItemHeldInEscrow
        ))
    );
    Ok(())
}
