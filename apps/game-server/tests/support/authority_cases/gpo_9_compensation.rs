use super::gpo_9_confiscation::{
    AGENT, ItemCommitRole, REQUEST, assert_exact_replay, commit_item_receipt, item_grant, record_item_preview,
    refresh_window, register_item_execution, replace_item_grants,
};
use crate::item_transfer_postgres_cases as native;
use native::TestResult;
use oteryn_admin_contracts::{
    COMPENSATE_OPERATION, COMPENSATE_PERMISSION, CompensationRefusal, CompensationResult,
    ItemCorrectionPreviewImpact, NodeResult, Request, RiskClass,
};
use production_server::admin_item_compensation::{
    CompensationFailure, CompensationPreviewPolicy, dispatch_compensation, preview_compensation,
    read_compensation_candidate,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

pub(super) async fn compensation_debits_one_native_loss_across_cases(
    pool: &PgPool,
    retired: [u8; 16],
    role: ItemCommitRole,
) -> TestResult {
    let mut request: Request = serde_json::from_str(REQUEST)?;
    let account = Uuid::parse_str(request.target.account_ref.as_deref().ok_or("account")?)?;
    let world = Uuid::from_bytes(native::id(native::WORLD));
    let channel = Uuid::from_bytes(native::id(native::CHANNEL));
    let character = Uuid::from_bytes(native::id(native::CHARACTER));
    let retired = Uuid::from_bytes(retired);
    let (loss, key, revision): (Uuid, String, String) = sqlx::query_as(
        "SELECT r.transaction_id,i.definition_production_key,i.definition_revision_ref
           FROM game_item_decay_retire_receipts r JOIN game_item_instances i USING(item_instance_id)
          WHERE r.item_instance_id=$1",
    )
    .bind(retired)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL
          WHERE character_id=$1",
    )
    .bind(character)
    .execute(pool)
    .await?;
    let content: Vec<u8> = sqlx::query_scalar(
        "SELECT server_artifact_digest FROM game_content_activations
         WHERE world_id=$1 AND channel_id=$2 ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(world)
    .bind(channel)
    .fetch_one(pool)
    .await?;
    let created: bool = sqlx::query_scalar("SELECT game_admin_register_item_loss($1,$2,1,$3)")
        .bind(loss)
        .bind(account)
        .bind(&content)
        .fetch_one(pool)
        .await?;
    assert!(created);
    let policy = CompensationPreviewPolicy {
        enabled_worlds: vec![world],
    };
    let candidate = read_compensation_candidate(pool, &policy, &request.target, &loss.to_string())
        .await
        .map_err(native::debug)?;
    let mut reader = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *reader)
        .await?;
    let read_api: Value =
        sqlx::query_scalar("SELECT game_admin_read_item_candidate($1,'compensation',$2)")
            .bind(sqlx::types::Json(&request.target))
            .bind(loss)
            .fetch_one(&mut *reader)
            .await?;
    assert_eq!(read_api["candidate"], serde_json::to_value(&candidate)?);
    reader.rollback().await?;
    assert_eq!(candidate.remaining_quantity, 1);
    assert_eq!(
        (
            candidate.item_definition_key.as_str(),
            candidate.definition_revision.as_str()
        ),
        (key.as_str(), revision.as_str())
    );
    request.operation = COMPENSATE_OPERATION.into();
    request.actor.permission = COMPENSATE_PERMISSION.into();
    request.risk_class = RiskClass::R3;
    request.params = json!({
        "expected_inventory_revision": candidate.expected_inventory_revision,
        "item_definition_key": key,
        "definition_revision": revision,
        "quantity": 1,
        "provenance_ref": retired.to_string(),
        "line_id": native::uuid_text(native::id(84)),
        "loss_id": loss.to_string(),
        "expected_loss_revision": candidate.expected_loss_revision
    });
    refresh_window(pool, &mut request).await?;
    request.params["preview_digest"] = Value::Null;
    let mut reader = pool.acquire().await?;
    sqlx::query(role.set_role()).execute(&mut *reader).await?;
    let preview = preview_compensation(&mut *reader, &policy, &request).await;
    sqlx::query("RESET ROLE").execute(&mut *reader).await?;
    drop(reader);
    let preview = preview.map_err(native::debug)?;
    assert_eq!(preview.remaining_quantity, 0);

    replace_item_grants(
        pool,
        1,
        json!([item_grant(&request, &request.actor.admin_id)]),
    )
    .await?;
    let preview_digest = record_item_preview(
        pool,
        &request,
        ItemCorrectionPreviewImpact::CharacterItemCompensate {
            projection: Box::new(preview.clone()),
        },
        NodeResult::CharacterItemCompensate(CompensationResult::Preview(preview)),
    )
    .await?;
    request.dry_run = false;
    request.request_id = native::uuid_text(native::id(91));
    request.admin_operation_id = native::uuid_text(native::id(92));
    request.params["preview_digest"] = json!(preview_digest);

    let mut missing = request.clone();
    missing.request_id = Uuid::now_v7().to_string();
    missing.admin_operation_id = Uuid::now_v7().to_string();
    missing.target.character_id = Some(Uuid::now_v7().to_string());
    register_item_execution(pool, &missing).await?;
    let mut tx = pool.begin().await?;
    assert!(matches!(dispatch_compensation(&mut tx, &missing, AGENT).await,
        Err(CompensationFailure::NotIssued(oteryn_admin_contracts::ErrorCode::AdmForbidden))));
    tx.rollback().await?;

    let mut other_case = request.clone();
    other_case.request_id = native::uuid_text(native::id(93));
    other_case.admin_operation_id = native::uuid_text(native::id(94));
    other_case.reason.as_mut().ok_or("case")?.ticket_ref = Some("GM-4829".into());
    register_item_execution(pool, &other_case).await?;
    let mut tx = pool.begin().await?;
    let runtime_execute: bool = sqlx::query_scalar(
        "SELECT to_regprocedure('game_admin_dispatch_compensation(jsonb,text,numeric)') IS NOT NULL",
    ).fetch_one(&mut *tx).await?;
    assert!(!runtime_execute);
    let rejected = dispatch_compensation(&mut tx, &other_case, AGENT).await;
    assert!(matches!(rejected, Err(CompensationFailure::NotIssued(oteryn_admin_contracts::ErrorCode::AdmPreviewStale))));
    tx.rollback().await?;

    register_item_execution(pool, &request).await?;
    let mut tx = pool.begin().await?;
    let staged = dispatch_compensation(&mut tx, &request, AGENT)
        .await
        .map_err(native::debug)?;
    assert_eq!(staged.quantity, 1);
    let error = tx.commit().await.expect_err("grant committed without receipt");
    assert_eq!(
        error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("23514")
    );
    let after_rollback: i64 =
        sqlx::query_scalar("SELECT remaining FROM game_admin_item_losses WHERE loss_id=$1")
            .bind(loss)
            .fetch_one(pool)
            .await?;
    assert_eq!(after_rollback, 1);

    let mut tx = pool.begin().await?;
    sqlx::query(role.set_local_role())
        .execute(&mut *tx)
        .await?;
    let granted = dispatch_compensation(&mut tx, &request, AGENT)
        .await
        .map_err(native::debug)?;
    let receipt = commit_item_receipt(
        &mut tx,
        &request,
        NodeResult::CharacterItemCompensate(CompensationResult::Committed(granted.clone())),
        role,
    )
    .await?;
    tx.commit().await?;
    assert_exact_replay(pool, &request, &receipt).await?;
    let item = Uuid::parse_str(&granted.item_instance_id)?;
    let (quantity, remaining): (i64, i64) = sqlx::query_as(
        "SELECT i.quantity,l.remaining FROM game_admin_item_losses l
          JOIN game_admin_item_compensation_grants g USING(loss_id)
          JOIN game_item_instances i USING(item_instance_id)
          JOIN game_item_character_inbox_locations b USING(item_instance_id)
         WHERE l.loss_id=$1 AND b.item_instance_id=$2 AND b.character_id=$3",
    )
    .bind(loss)
    .bind(item)
    .bind(character)
    .fetch_one(pool)
    .await?;
    assert_eq!((quantity, remaining), (1, 0));

    let recreated: bool = sqlx::query_scalar("SELECT game_admin_register_item_loss($1,$2,1,$3)")
        .bind(loss)
        .bind(account)
        .bind(&content)
        .fetch_one(pool)
        .await?;
    assert!(!recreated);
    request.dry_run = true;
    request.admin_operation_id = native::uuid_text(native::id(85));
    request.reason.as_mut().ok_or("case")?.ticket_ref = Some("GM-4828".into());
    request.params["line_id"] = json!(native::uuid_text(native::id(86)));
    request.params["expected_loss_revision"] = json!(granted.loss_revision);
    request.params["expected_inventory_revision"] = json!(granted.inventory_revision);
    request
        .params
        .as_object_mut()
        .ok_or("params")?
        .remove("preview_digest");
    assert_eq!(
        preview_compensation(pool, &policy, &request).await.err(),
        Some(CompensationFailure::LossRefusal(
            CompensationRefusal::LossAllowanceExceeded
        ))
    );
    Ok(())
}
