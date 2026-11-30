//! Migration 3990 permits the runtime's successor guard to lock immutable evidence.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignment,
};
use crate::foundation::RuntimeScopeRefV1;

#[test]
fn activity_handoff_runtime_row_locks_postgres() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name("activity-handoff-row-locks".into())
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "activity_handoff_locks", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "activity handoff PostgreSQL thread failed")??;
    Ok(())
}

async fn assign_instance(h: &fixture::Harness) -> fixture::TestResult<RuntimeScopeAssignment> {
    let instance = fixture::id(88);
    let world = fixture::scope()?.world_id();
    let scope = RuntimeScopeRefV1::instance(world, instance).map_err(fixture::debug)?;
    sqlx::query(
        "INSERT INTO game_control_activity_scope_grants
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(instance.as_slice())
    .execute(&h.pool)
    .await?;
    let outcome = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([88; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
            command: AssignmentCommand::Assign {
                scope,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(fixture::debug)?;
    let AssignmentOutcome::Committed(receipt) = outcome else {
        return Err(format!("Instance assignment refused: {outcome:?}").into());
    };
    let generation = receipt.assignment.ownership_generation;
    fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, generation, scope).await?;
    Ok(receipt.assignment)
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let assignment = assign_instance(h).await?;
    let RuntimeScopeRefV1::Instance { world_id, instance_id } = assignment.scope else {
        return Err("expected Instance assignment".into());
    };
    let handoff = fixture::id(89);
    let destination = fixture::id(90);
    let source = fixture::id(fixture::SESSION);
    let character = fixture::id(fixture::CHARACTER);
    let pin = [0x11_u8; 32];
    sqlx::query(
        "INSERT INTO game_character_last_positions(
            character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
            map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence)
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,100,101,7,$3,$3,$3,1,1)",
    )
    .bind(character.as_slice())
    .bind(world_id.as_bytes().as_slice())
    .bind(pin.as_slice())
    .execute(&h.pool)
    .await?;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_activity_handoff_groups(
            handoff_id,world_id,instance_id,activity_key,template_revision,content_revision,
            ownership_generation,participant_count,state,prepared_at)
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
                 'oteryn:activity.row_locks','fixture-1','content-1',$4::text::numeric,1,1,1)",
    )
    .bind(handoff.as_slice())
    .bind(world_id.as_bytes().as_slice())
    .bind(instance_id.as_slice())
    .bind(assignment.ownership_generation.to_string())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_activity_handoff_participants(
            handoff_id,world_id,character_id,account_id,origin_channel_id,source_game_session_id,
            destination_game_session_id,source_connection_generation,source_lease_generation,
            source_ownership_generation,profile_revision,ruleset_revision,content_revision,
            starter_template_revision,entry_x,entry_y,entry_floor,coordinate_frame_digest,
            map_revision_digest,server_artifact_digest)
         SELECT encode($1,'hex')::uuid,s.world_id,s.character_id,s.account_id,
                s.runtime_scope_channel_id,s.game_session_id,encode($2,'hex')::uuid,
                s.current_generation,s.character_lease_generation,s.scope_ownership_generation,
                r.profile_revision,r.ruleset_revision,r.content_revision,r.starter_template_revision,
                p.tile_x,p.tile_y,p.tile_floor,p.coordinate_frame_digest,
                p.map_revision_digest,p.server_artifact_digest
           FROM game_durability_reconnect_sessions s
           JOIN game_character_roots r USING (character_id)
           JOIN game_character_last_positions p USING (character_id)
          WHERE s.game_session_id=encode($3,'hex')::uuid",
    )
    .bind(handoff.as_slice())
    .bind(destination.as_slice())
    .bind(source.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_activity_runtime_entries(
            handoff_id,initiating_character_id,initiating_game_session_id,
            initiating_connection_generation,command_id,request_binding,holder_node_id,
            holder_registration_revision,assignment_source_revision,destination_coordinate_frame_digest,
            destination_map_revision_digest,destination_server_artifact_digest,deadline)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,1,$4,
                encode($5,'hex')::uuid,$6::text::numeric,$7::text::numeric,$4,$4,$4,60000)",
    )
    .bind(handoff.as_slice())
    .bind(character.as_slice())
    .bind(source.as_slice())
    .bind(pin.as_slice())
    .bind(h.node.fact().node_id().as_bytes().as_slice())
    .bind(h.node.fact().registration_revision().to_string())
    .bind(assignment.source_revision.to_string())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_activity_runtime_placements(
            handoff_id,character_id,destination_x,destination_y,destination_floor,exit_x,exit_y,
            exit_floor,exit_coordinate_frame_digest,exit_map_revision_digest,
            exit_server_artifact_digest,selected_capabilities)
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,200,201,7,100,101,7,$3,$3,$3,
                 ARRAY[117]::bigint[])",
    )
    .bind(handoff.as_slice())
    .bind(character.as_slice())
    .bind(pin.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_activity_handoff_groups SET state=2,decided_at=2 WHERE handoff_id=encode($1,'hex')::uuid")
        .bind(handoff.as_slice()).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(source.as_slice()).execute(&mut *tx).await?;
    // Both active and reconnectable successors run the same FOR SHARE proof.
    // The reconnectable row uses the harness source's existing loss lineage.
    // NotEntitled, NotRearmed at generation 1, with no start or deadline.
    let mut protection = [0_u8; 12];
    protection[2..10].copy_from_slice(&1_u64.to_be_bytes());
    let inserted = sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions(
            game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
            runtime_scope_instance_id,origin_channel_id,character_lease_generation,
            scope_ownership_generation,current_generation,session_state,control_loss_epoch,
            original_grace_deadline,predecessor_generation,activity_handoff_id,
            activity_recovery_protection)
         SELECT p.destination_game_session_id,p.account_id,p.character_id,p.world_id,2,p.world_id,
                g.instance_id,p.origin_channel_id,p.source_lease_generation+1,g.ownership_generation,
                1,1,1,s.original_grace_deadline,1,p.handoff_id,$2
           FROM game_activity_handoff_participants p
           JOIN game_activity_handoff_groups g USING (handoff_id)
           JOIN game_durability_reconnect_sessions s ON s.game_session_id=p.source_game_session_id
          WHERE p.handoff_id=encode($1,'hex')::uuid",
    )
    .bind(handoff.as_slice())
    .bind(protection.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await?;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    for (statement, trigger_message) in [
        (
            "UPDATE game_activity_handoff_participants SET handoff_id=handoff_id WHERE handoff_id=encode($1,'hex')::uuid",
            "activity participant provenance is immutable",
        ),
        (
            "UPDATE game_activity_runtime_entries SET handoff_id=handoff_id WHERE handoff_id=encode($1,'hex')::uuid",
            "activity runtime receipts are immutable",
        ),
        (
            "UPDATE game_activity_runtime_placements SET handoff_id=handoff_id WHERE handoff_id=encode($1,'hex')::uuid",
            "activity runtime receipts are immutable",
        ),
    ] {
        sqlx::query("SAVEPOINT immutable_handoff_row").execute(&mut *tx).await?;
        let error = sqlx::query(statement).bind(handoff.as_slice()).execute(&mut *tx)
            .await.expect_err("runtime must not update handoff evidence");
        let database = error.as_database_error().ok_or("expected PostgreSQL trigger error")?;
        assert_eq!(database.code().as_deref(), Some("23514"));
        assert_eq!(database.message(), trigger_message);
        sqlx::query("ROLLBACK TO SAVEPOINT immutable_handoff_row").execute(&mut *tx).await?;
    }
    tx.rollback().await?;
    eprintln!("PG3990 runtime successor committed and all three no-op updates rejected by immutability triggers");
    Ok(())
}
