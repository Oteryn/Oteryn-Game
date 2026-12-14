use super::*;

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3081','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(id(120).as_slice()).bind(id(42).as_slice()).bind(id(121).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,5,encode($5,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(120).as_slice()).bind(id(42).as_slice()).bind(id(122).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    // Existing ITEM_USE_V1 sessions also reach the timed writer through ordinary USE.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 12, 15, CAPABILITY_TIMED_ITEM_V1],
        )
        .ok_or("use selection")?;
    let command = admitted.continuity.next_command_id;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_item_intent(
        live_item_handle(owner, &admitted, id(120)).await?,
    );
    sqlx::raw_sql("CREATE FUNCTION timed_use_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'test timed use commit failure' USING ERRCODE='23514'; END $$; CREATE CONSTRAINT TRIGGER timed_use_fail AFTER INSERT ON game_item_timed_commands DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION timed_use_fail();").execute(&h.pool).await?;
    let (failed, retained) = exchange_kind(
            owner,
            admitted,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            &[(command, payload.clone())]
        )
        .await?;
    assert!(
        failed.is_empty(),
        "unknown ordinary USE cannot consume its command id"
    );
    admitted = retained;
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(120).as_slice()).fetch_one(&h.pool).await?, 0, "failed USE rolls back its charge");
    sqlx::raw_sql(
        "DROP TRIGGER timed_use_fail ON game_item_timed_commands; DROP FUNCTION timed_use_fail();",
    )
    .execute(&h.pool)
    .await?;
    assert!(
        owner.recover_pending_use_receipt(&admitted).await.is_some(),
        "the rolled-back native USE must be reconciled before a fresh retry"
    );
    owner
        .states
        .command_ingress
        .recover_trade_continuity(&mut admitted)
        .ok_or("rolled-back native USE continuity")?;
    let retry = admitted.continuity.next_command_id;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_item_intent(
        live_item_handle(owner, &admitted, id(120)).await?,
    );
    let (results, admitted) = exchange_kind(
        owner,
        admitted,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        &[(retry, payload.clone())],
    )
    .await?;
    assert_eq!(
        results,
        [oteryn_protocol_oteryn::world_object::encode_use_result(
            oteryn_protocol_oteryn::world_object::UseDisposition::Committed
        )
        .map_err(debug)?]
    );
    let (replay, admitted) = exchange_kind(
            owner,
            admitted,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            &[(retry, payload)]
        )
        .await?;
    assert_eq!(
        replay, results,
        "ordinary USE receipt replays exactly"
    );
    let charges: Option<i32> = sqlx::query_scalar(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(120).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(charges, Some(4));
    eprintln!("N3_ORDINARY_USE_REPLAY_OK command={retry} charges=4");
    Ok(admitted)
}

pub(super) async fn nested_charges(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use sqlx::types::Uuid;

    let item = Uuid::from_bytes(id(100));
    let parent = Uuid::from_bytes(id(130));
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
        definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES($1,$2,'Item','oteryn:item.tibia.i2854','definition-r1',1,1,$1)")
        .bind(parent).bind(Uuid::from_bytes(id(42))).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,
        item_instance_id,world_id,placement_ordinal,placed_transaction_id)
        SELECT character_id,parent_item_instance_id,$2,world_id,5,$2
        FROM game_item_container_entries WHERE item_instance_id=$1")
        .bind(item).bind(parent).execute(&mut *tx).await?;
    let change = sqlx::query("WITH moved AS (
        DELETE FROM game_item_container_entries WHERE item_instance_id=$1 RETURNING *
        ) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,
        placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,$2,1,placed_transaction_id FROM moved")
        .bind(item).bind(parent).execute(&mut *tx).await?;
    assert_eq!(change.rows_affected(), 1);
    tx.commit().await?;

    let actor = admitted.runtime_actor.ok_or("current actor")?;
    let use_once = async |command_id| {
        owner.use_item_completion(actor, UseCommand {
            game_session_id: admitted.game_session_id,
            command_id,
            item_fence: admitted.item_fence,
        }, ItemKey::Instance(id(100))).await.map(|outcome| outcome.disposition)
    };
    for (command_id, expected) in [(1, 4), (2, 3), (3, 2), (4, 1)] {
        assert_eq!(use_once(command_id).await, Some(UseDisposition::Committed));
        let row: (i32, String, i16) = sqlx::query_as("SELECT t.charges, t.state_revision::text, i.lifecycle
            FROM game_item_timed_states t JOIN game_item_instances i USING(item_instance_id)
            WHERE t.item_instance_id=$1").bind(item).fetch_one(&h.pool).await?;
        assert_eq!(row, (expected, command_id.to_string(), 1));
    }
    assert_eq!(use_once(5).await, Some(UseDisposition::Committed));
    assert_eq!(use_once(5).await, Some(UseDisposition::Committed));
    let retired: (i16, i64, bool, i64) = sqlx::query_as(
        "SELECT i.lifecycle, i.quantity,
          EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=i.item_instance_id),
          (SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=i.item_instance_id)
         FROM game_item_instances i WHERE i.item_instance_id=$1",
    ).bind(item).fetch_one(&h.pool).await?;
    assert_eq!(retired, (2, 0, false, 5));
    Ok(())
}
