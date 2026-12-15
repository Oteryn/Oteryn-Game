use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use oteryn_admin_contracts::{HouseModerationImpact, HouseModerationParams, HouseTransferParams};

const HOUSE: &str = "oteryn:content.house.adm_g12";
const SALE: u8 = 93;
const DISPOSITION: u8 = 94;
const ITEM: u8 = 95;

#[test]
fn adm_g12_house_evict_uses_the_production_socket_and_disposition_worker() -> TestResult {
    qualify(Operation::HouseEvict)
}

#[test]
fn adm_g12_house_reset_keeps_tenure_through_the_production_owner() -> TestResult {
    qualify(Operation::HouseReset)
}

#[test]
fn adm_g12_house_transfer_uses_the_accepted_native_sale_and_real_worker() -> TestResult {
    qualify(Operation::HouseTransfer)
}

fn qualify(operation: Operation) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = Harness::create(admin, "adm_g12_house_socket", true).await?;
                    let result = exercise(&h, operation).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ADM-G12 House PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness, operation: Operation) -> TestResult {
    // Reconcile the fresh store before installing the scenario's live state.
    h.root.await_ready().await?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    seed(h).await?;
    let transfer = operation == Operation::HouseTransfer;
    let world = uuid_text(&id(WORLD));
    let recipient = uuid_text(&id(VICE));
    seed_house(h, operation).await?;
    let mut target = json!({"world_id":world,"house_key":HOUSE});
    if transfer {
        target["character_id"] = json!(recipient);
    }
    let grants = json!([grant(operation, target)]);
    install_grants(h, 1, &grants).await?;
    let owner: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(owner);
    let vector = parse_json(include_bytes!("../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/house.evict.request.json")).map_err(fixture::debug)?;
    let mut base: Request = serde_json::from_value(vector["request"].clone())?;
    let (issued, expires, plan_deadline): (String,String,String) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '4 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '20 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    base.operation = operation.name().into();
    base.issued_at = issued.clone();
    base.actor.step_up_at = Some(issued);
    base.expires_at = expires;
    base.target.world_id = Some(world.clone());
    let stage_count = if operation == Operation::HouseReset {
        3
    } else {
        2
    };
    let stage_ids: Vec<_> = (210..210 + stage_count)
        .map(|n| uuid_text(&id(n)))
        .collect();
    base.params["house_key"] = json!(HOUSE);
    base.params["stage_ids"] = json!(stage_ids);
    base.params["plan_expires_at"] = json!(plan_deadline);
    let sale = transfer.then(|| uuid_text(&id(SALE)));
    if let Some(offer) = &sale {
        base.params["offer_id"] = json!(offer);
    }
    let mut reader = h.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *reader)
        .await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *reader)
        .await?;
    let sqlx::types::Json(impact): sqlx::types::Json<HouseModerationImpact> =
        sqlx::query_scalar("SELECT game_house_admin_plan_read($1::text::uuid,$2,$3::text::uuid)")
            .bind(&world)
            .bind(HOUSE)
            .bind(sale)
            .fetch_one(&mut *reader)
            .await?;
    reader.commit().await?;
    assert_eq!(impact.drain_batches, stage_count - 1);
    let params: HouseModerationParams = if transfer {
        serde_json::from_value::<HouseTransferParams>(base.params.clone())?.into()
    } else {
        serde_json::from_value(base.params.clone())?
    };
    let plan = params.plan(&impact).map_err(fixture::debug)?;
    let plan_digest = plan.digest().map_err(fixture::debug)?;
    base.params["plan_digest"] = json!(plan_digest);
    let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);

    let mut invalid = base.clone();
    invalid.params["extra"] = json!(true);
    assert_refused(
        call(h, &signed(invalid, 181, &key)?).await?,
        ErrorCode::AdmInvalidParams,
    )?;
    let mut expired = base.clone();
    expired.dry_run = true;
    expired.expires_at = expired.issued_at.clone();
    let expired = signed(expired, 183, &key)?;
    register(h, &expired).await?;
    assert_refused(call(h, &expired).await?, ErrorCode::AdmExpired)?;
    let mut stale = base.clone();
    stale.dry_run = true;
    stale.params["plan_digest"] = json!(digest(&"incorrect House plan").map_err(fixture::debug)?);
    let stale = signed(stale, 185, &key)?;
    register(h, &stale).await?;
    assert_refused(call(h, &stale).await?, ErrorCode::AdmPreviewStale)?;
    let mut preview = base.clone();
    preview.dry_run = true;
    let preview = signed(preview, 187, &key)?;
    register(h, &preview).await?;
    let NodeAdminReply::Completed { receipt } = call(h, &preview).await? else {
        return Err("House preview missing".into());
    };
    base.params["preview_digest"] = json!(receipt.preview.ok_or("House preview missing")?.digest);
    install_grants(h, 2, &json!([])).await?;
    let mut refused = base.clone();
    refused.dry_run = true;
    let refused = signed(refused, 189, &key)?;
    register(h, &refused).await?;
    assert_refused(call(h, &refused).await?, ErrorCode::AdmForbidden)?;
    install_grants(h, 3, &grants).await?;
    let apply = signed_job(base, 200, &plan.job_id, &key)?;
    register(h, &apply).await?;
    let reply = call(h, &apply).await?;
    assert!(
        matches!(&reply,NodeAdminReply::Completed {receipt} if receipt.result.operation()==operation),
        "{reply:?}"
    );
    assert_eq!(
        serde_json::to_value(call(h, &apply).await?)?,
        serde_json::to_value(reply)?
    );
    let mut conflict = apply;
    conflict.params["expected_revision"] = json!("2");
    conflict.signature = sign(&conflict, &key).map_err(fixture::debug)?;
    assert_refused(call(h, &conflict).await?, ErrorCode::AdmIdempotencyConflict)?;

    let scope = fixture::scope()?;
    h.root.await_ready().await?;
    let permit = SpellLanePermit::of_fresh_scope(scope)
        .await
        .map_err(fixture::debug)?;
    h.root
        .drain_house_dispositions(&permit, &authority, &h.node, scope, 1)
        .await
        .map_err(fixture::debug)?;
    assert_eq!(admin_stages(h).await?, 0);
    provision_disband_stage(h, &stage_ids[0], 1, &plan_digest, &plan_deadline).await?;
    h.root
        .drain_house_dispositions(&permit, &authority, &h.node, scope, 1)
        .await
        .map_err(fixture::debug)?;
    assert_eq!(admin_stages(h).await?, 1);
    provision_disband_stage(h, &stage_ids[1], 1, &plan_digest, &plan_deadline).await?;
    install_grants(h, 4, &json!([])).await?;
    h.root
        .drain_house_dispositions(&permit, &authority, &h.node, scope, 1)
        .await
        .map_err(fixture::debug)?;
    assert_eq!(admin_stages(h).await?, 1);
    let refusal: String = sqlx::query_scalar("SELECT receipt->>'code' FROM admin_effect_stage_decisions WHERE stage_id=$1::text::uuid AND revision=1")
        .bind(&stage_ids[1]).fetch_one(&h.pool).await?;
    assert_eq!(refusal, "ADM_FORBIDDEN");
    install_grants(h, 5, &grants).await?;
    for (index, stage) in stage_ids.iter().enumerate().skip(1) {
        provision_disband_stage(
            h,
            stage,
            if index == 1 { 2 } else { 1 },
            &plan_digest,
            &plan_deadline,
        )
        .await?;
        h.root
            .drain_house_dispositions(&permit, &authority, &h.node, scope, 1)
            .await
            .map_err(fixture::debug)?;
        assert_eq!(admin_stages(h).await?, i64::try_from(index + 1)?);
    }
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT owner_character_id::text FROM game_house_properties WHERE house_key=$1",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?;
    let expected = match operation {
        Operation::HouseEvict => None,
        Operation::HouseReset => Some(uuid_text(&id(CHARACTER))),
        Operation::HouseTransfer => Some(recipient),
        _ => return Err("unexpected House operation".into()),
    };
    assert_eq!(owner, expected);
    let (released, receipts): (i64,i64)=sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_house_dispositions WHERE house_key=$1 AND state=3 AND released_at IS NOT NULL),
                (SELECT count(*) FROM game_house_admin_jobs j JOIN admin_node_receipts r ON r.operation_id=j.job_id)",
    ).bind(HOUSE).fetch_one(&h.pool).await?;
    assert_eq!((released, receipts), (1, 1));
    let (delivered, acl_entries): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_character_inbox_locations
                   WHERE item_instance_id=$1::text::uuid AND character_id=$2::text::uuid),
                (SELECT count(*) FROM game_house_acl_entries WHERE house_key=$3)",
    )
    .bind(uuid_text(&id(ITEM)))
    .bind(uuid_text(&id(CHARACTER)))
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((delivered, acl_entries), (1, 0));
    if transfer {
        let state: i16 = sqlx::query_scalar(
            "SELECT state FROM game_house_sale_offers WHERE offer_id=$1::text::uuid",
        )
        .bind(uuid_text(&id(SALE)))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(state, 5);
    }
    Ok(())
}

async fn admin_stages(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM admin_effect_stage_decisions WHERE state='committed'",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn seed_house(h: &Harness, operation: Operation) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let world = uuid_text(&id(WORLD));
    let owner = uuid_text(&id(CHARACTER));
    let seller_account = uuid_text(&id(40));
    let recipient = uuid_text(&id(VICE));
    let recipient_account = uuid_text(&id(VICE_ACCOUNT));
    sqlx::query("WITH property AS (
        INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,
           owner_account_id,acquisition_receipt_ref,paid_until)
        VALUES($1::text::uuid,$2,'private_house',3,0,sha256('ADM G12 House'::bytea),$3::text::uuid,$4::text::uuid,
            uuidv7(),statement_timestamp()+interval '30 days') RETURNING *)
        INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
        SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM property")
        .bind(&world).bind(HOUSE).bind(&owner).bind(&seller_account).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_account_housing_slots VALUES($1::text::uuid,$2::text::uuid,$3)")
        .bind(&seller_account)
        .bind(&world)
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_house_bed_revisions(world_id,house_key,revision) VALUES($1::text::uuid,$2,1)")
        .bind(&world).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_house_acl_entries VALUES($1::text::uuid,$2,'guest',$3::text::uuid)",
    )
    .bind(&world)
    .bind(HOUSE)
    .bind(&recipient)
    .execute(&mut *tx)
    .await?;
    sqlx::query("WITH item AS (
        INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,
            definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES($1::text::uuid,$2::text::uuid,'Item','fixture:rent.item','r1',1,1,uuidv7())
        RETURNING item_instance_id,world_id), placement AS (
        INSERT INTO game_item_house_interior_locations SELECT item_instance_id,world_id,$3,decode('01','hex'),1,uuidv7()
        FROM item RETURNING *)
        INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,
            placement_transaction_id,provenance_revision)
        SELECT item_instance_id,world_id,house_key,$4::text::uuid,placed_transaction_id,1 FROM placement")
        .bind(uuid_text(&id(ITEM))).bind(&world).bind(HOUSE).bind(&owner).execute(&mut *tx).await?;
    if operation == Operation::HouseReset {
        sqlx::query("WITH item AS (
            INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,
                definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT uuidv7(),$1::text::uuid,'Item','fixture:rent.item','r1',1,1,uuidv7() FROM generate_series(1,100)
            RETURNING item_instance_id,world_id), placement AS (
            INSERT INTO game_item_house_interior_locations SELECT item_instance_id,world_id,$2,decode('01','hex'),row_number() OVER(ORDER BY item_instance_id)+1,uuidv7()
            FROM item RETURNING *)
            INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,
                placement_transaction_id,provenance_revision)
            SELECT item_instance_id,world_id,house_key,$3::text::uuid,placed_transaction_id,1 FROM placement")
            .bind(&world).bind(HOUSE).bind(&owner).execute(&mut *tx).await?;
    }
    if operation == Operation::HouseTransfer {
        sqlx::query("WITH times AS (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1000 due),
          disposition AS (INSERT INTO game_house_dispositions(operation_id,world_id,house_key,owner_character_id,
            ownership_revision,state,noticed_at,due_at)
          SELECT $1::text::uuid,$2::text::uuid,$3,$4::text::uuid,1,1,due-86400000,due FROM times RETURNING *)
          INSERT INTO game_house_sale_offers(offer_id,world_id,house_key,seller,seller_account,recipient,recipient_account,
            ownership_revision,price,rent,due_at,created_at,state,disposition,last_event)
          SELECT $5::text::uuid,world_id,house_key,owner_character_id,$6::text::uuid,$7::text::uuid,$8::text::uuid,
            1,0,0,due_at,noticed_at,2,operation_id,uuidv7() FROM disposition")
            .bind(uuid_text(&id(DISPOSITION))).bind(&world).bind(HOUSE).bind(&owner).bind(uuid_text(&id(SALE)))
            .bind(&seller_account).bind(&recipient).bind(&recipient_account).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_sale_holds VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid,0,0)")
            .bind(uuid_text(&id(SALE))).bind(&world).bind(&recipient_account).bind(&seller_account).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
