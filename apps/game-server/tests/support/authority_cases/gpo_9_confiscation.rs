use crate::item_transfer_postgres_cases as native;
use native::{Harness, TestResult};
use oteryn_admin_contracts::{ConfiscationRefusal, ErrorCode, Request, digest};
use production_server::admin_item_confiscation::{
    ConfiscationPreviewPolicy, PreviewFailure, preview_confiscation, stage_confiscation,
};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Uuid};

pub(super) const REQUEST: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json");

#[test]
fn postgres_confiscation_previews_exact_custody_and_refuses_expired_stale_and_online() -> TestResult
{
    let Some(admin) = native::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                native::runtime()?.block_on(async {
                    let harness = Harness::create(admin, "gpo_9_confiscation").await?;
                    let result = exercise_owner(&harness).await;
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

async fn exercise_owner(h: &Harness) -> TestResult {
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

    let before = h.footprint().await?;
    let mut reader = h.pool.acquire().await?;
    let first = preview_confiscation(&mut *reader, &policy, &request)
        .await
        .map_err(native::debug)?;
    drop(reader);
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
        &h.pool,
        good,
        &first.preview.digest,
        item,
    )
    .await?;
    eprintln!("GPO9_CONFISCATION_OWNER_POSTGRES_EXECUTED");
    Ok(())
}

async fn confiscation_effect_conserves_instance_and_rolls_back_with_outer_transaction(
    pool: &PgPool,
    mut request: Request,
    preview: &str,
    item: [u8; 16],
) -> TestResult {
    let item = Uuid::from_bytes(item);
    request.dry_run = false;
    request.params["preview_digest"] = json!(preview);
    let intent = digest(&request.params).map_err(native::debug)?;
    let original: Value = sqlx::query_scalar(
        "SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=$1",
    )
    .bind(item)
    .fetch_one(pool)
    .await?;

    let mut tx = pool.begin().await?;
    let moved = stage_confiscation(&mut tx, &request, "game-qualification", &intent)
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
    let committed = stage_confiscation(&mut tx, &request, "game-qualification", &intent)
        .await
        .map_err(native::debug)?;
    assert_eq!(moved, committed);
    tx.commit().await?;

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
                'has_children', EXISTS (SELECT 1 FROM game_item_nested_entries n
                                         WHERE n.parent_item_instance_id=i.item_instance_id)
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
