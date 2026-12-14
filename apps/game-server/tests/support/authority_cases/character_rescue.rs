//! Exercise the node's placement transaction on the canonical PostgreSQL schema.
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, id, runtime,
};
use oteryn_admin_contracts::{ErrorCode, NodeAdminReply, NodeAdminRequest, NodeReceipt, Request};
use production_server::{
    content::qualify_native_entry_room,
    durability::{
        DurabilityRoot,
        character_last_position::{
            FinalLastPosition, LastPositionCell, LastPositionRecord, LastVitals,
        },
        fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore},
    },
    foundation::{AuthenticatedTransportRefV1, ChannelId, GameSessionId, WorldId},
    map::boot::{boot, tests as map_fixture},
    node::{RescuePlacementMap, execute_character_rescue},
};
use serde_json::json;

const FIXTURE: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/request.preview.json"
);

fn uuid(seed: u8) -> String {
    let [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p] = id(seed);
    format!(
        "{a:02x}{b:02x}{c:02x}{d:02x}-{e:02x}{f:02x}-{g:02x}{h:02x}-{i:02x}{j:02x}-{k:02x}{l:02x}{m:02x}{n:02x}{o:02x}{p:02x}"
    )
}

async fn request(h: &Harness) -> TestResult<NodeAdminRequest> {
    let mut request: Request = serde_json::from_str(FIXTURE)?;
    request.target.account_ref = Some(uuid(40));
    request.target.character_id = Some(uuid(CHARACTER));
    request.target.world_id = Some(uuid(WORLD));
    request.params["channel_id"] = json!(uuid(CHANNEL));
    request.params["expected_location_revision"] = json!("1:1");
    request.params["destination_policy_revision"] = json!("1");
    let (issued_at, expires_at) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '4 minutes',
                          'YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    )
    .fetch_one(&h.pool)
    .await?;
    request.actor.step_up_at = Some(issued_at);
    request.issued_at = request.actor.step_up_at.clone().ok_or("missing step-up")?;
    request.expires_at = expires_at;
    Ok(NodeAdminRequest {
        agent_id: "rescue-pg-agent".into(),
        request,
    })
}

// This database owns only the fixture grant. Signature and deployment trust are
// verified in the agent test; GPO-0 will provide the production implementation.
async fn install_authorizer(h: &Harness) -> TestResult {
    sqlx::raw_sql(
        "CREATE TABLE rescue_fixture_grants (
             admin_id text PRIMARY KEY, account_id uuid, world_id uuid, channel_id uuid, revision text
         );
         CREATE FUNCTION public.game_admin_authorize_character_rescue(
             envelope jsonb, world uuid, channel uuid, generation numeric, intent text
         ) RETURNS TABLE (issuer text, authorization_revision text)
         LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
             SELECT 'rescue-pg-issuer'::text, revision
             FROM public.rescue_fixture_grants g
             WHERE g.admin_id=envelope#>>'{request,actor,admin_id}'
               AND g.account_id=(envelope#>>'{request,target,account_ref}')::uuid
               AND envelope#>>'{request,actor,permission}'='game.player.rescue'
               AND g.world_id=world AND g.channel_id=channel AND generation=1 AND length(intent)=43
             FOR SHARE OF g
         $$;
         REVOKE ALL ON FUNCTION public.game_admin_authorize_character_rescue(jsonb,uuid,uuid,numeric,text) FROM PUBLIC;
         GRANT EXECUTE ON FUNCTION public.game_admin_authorize_character_rescue(jsonb,uuid,uuid,numeric,text)
             TO oteryn_game_runtime;",
    ).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO rescue_fixture_grants VALUES('gm-fixture',$1::uuid,$2::uuid,$3::uuid,'1')",
    )
    .bind(uuid(40))
    .bind(uuid(WORLD))
    .bind(uuid(CHANNEL))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn seed_placement(h: &Harness, map: &RescuePlacementMap<'_>) -> TestResult {
    let server_digest = map.cells.scope().generation_digest;
    // Only fixture setup bypasses lifecycle provenance. The production decision
    // still has to prove the live guards, owner, map and eligible offline state.
    let mut tx = h.pool.begin().await?;
    sqlx::raw_sql(
        "SET LOCAL session_replication_role = replica;
         UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL;
         UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL;
         UPDATE game_durability_admission_account_guards SET holder_game_session_id=NULL,presence_character_id=NULL;
         UPDATE game_platform_enforcement_configuration SET enabled=true,supported_policy_revision=1;",
    ).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_channel_switch_guards(character_id,world_id,last_channel_id,last_game_session_id)
         VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid)",
    )
        .bind(uuid(CHARACTER)).bind(uuid(WORLD)).bind(uuid(CHANNEL)).bind(uuid(SESSION))
        .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_character_last_positions(character_id,world_id,tile_x,tile_y,tile_floor,
            coordinate_frame_digest,map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence)
         VALUES($1::uuid,$2::uuid,3,1,8,$3,$4,$5,1,1)",
    )
        .bind(uuid(CHARACTER)).bind(uuid(WORLD)).bind(map.frame_digest.as_slice())
        .bind(map.map_digest.as_slice()).bind(server_digest.as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    seed_content_activation(h, map).await
}

async fn position(h: &Harness) -> TestResult<(i32, i32, i16, String)> {
    Ok(sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,write_sequence::text FROM game_character_last_positions
         WHERE character_id=$1::uuid",
    )
    .bind(uuid(CHARACTER))
    .fetch_one(&h.pool)
    .await?)
}

async fn issue(
    h: &Harness,
    map: &RescuePlacementMap<'_>,
    request: &NodeAdminRequest,
) -> TestResult<NodeAdminReply> {
    h.root.await_ready().await?;
    Ok(
        DurabilityRoot::with_holder_owner(execute_character_rescue(&h.root, map, request.clone()))
            .await,
    )
}

fn receipt(reply: NodeAdminReply) -> TestResult<Box<NodeReceipt>> {
    match reply {
        NodeAdminReply::Completed { receipt } => Ok(receipt),
        other => Err(format!("expected durable receipt, got {other:?}").into()),
    }
}

#[track_caller]
fn refused(reply: NodeAdminReply, expected: ErrorCode) {
    assert!(
        matches!(reply, NodeAdminReply::NotIssued { code } if code == expected),
        "expected {expected:?}, got {reply:?}"
    );
}

#[test]
fn character_rescue_commits_placement_and_receipt_together_and_exact_replay_returns_original()
-> TestResult {
    run_case("character_rescue", false)
}

#[test]
fn character_rescue_uses_the_position_writer_after_a_same_channel_relog() -> TestResult {
    run_case("character_rescue_relog", true)
}

fn run_case(tag: &'static str, relog: bool) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create_with_admission_seed(admin, tag, true, !relog).await?;
                    let result = exercise_owner(&h, relog).await;
                    h.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "rescue PostgreSQL thread panicked")??;
    Ok(())
}

async fn exercise_owner(h: &Harness, relog: bool) -> TestResult {
    let world_id = WorldId::decode(&id(WORLD))?;
    let channel_id = ChannelId::decode(&id(CHANNEL))?;
    let (bundle, pins) = map_fixture::teleport_bundle();
    let world = boot(
        &bundle,
        &map_fixture::floor_pins(pins),
        world_id,
        channel_id,
        map_fixture::floor_items,
    )?;
    let room = qualify_native_entry_room(world_id)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let map = RescuePlacementMap {
        world: world_id,
        channel: channel_id,
        registration: h.node.fact(),
        generation: 1,
        cells: &cells,
        activation_sequence: 1,
        frame_digest: world.frame_binding_digest(world_id),
        client_digest: cells.scope().generation_digest,
        map_digest: world.map_revision_digest(),
        reset_epoch: 0,
    };
    if relog {
        return exercise_relog(h, &map).await;
    }
    seed_placement(h, &map).await?;
    let preview = request(h).await?;
    assert_refusals_before_preview(h, &map, &preview).await?;
    seed_destination(h, &map).await?;
    let mut restriction = h.pool.begin().await?;
    seed_jail(&mut restriction, 79).await?;
    restriction.commit().await?;
    refused(issue(h, &map, &preview).await?, ErrorCode::AdmForbidden);
    sqlx::query(
        "UPDATE game_platform_enforcement_streams SET state='REVOKED',decision_revision=2
                 WHERE sanction_stream_id=$1::uuid",
    )
    .bind(uuid(79))
    .execute(&h.pool)
    .await?;
    // A client without a live transport is still ineligible while its lease is held.
    sqlx::query(
        "UPDATE game_durability_admission_character_guards
                 SET holder_game_session_id=$1::uuid",
    )
    .bind(uuid(SESSION))
    .execute(&h.pool)
    .await?;
    refused(issue(h, &map, &preview).await?, ErrorCode::AdmBusy);
    sqlx::query(
        "UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL",
    )
    .execute(&h.pool)
    .await?;
    let dry_run = receipt(issue(h, &map, &preview).await?)?;
    assert_eq!(position(h).await?, (3, 1, 8, "1".into()));
    let mut execute = preview.clone();
    execute.request.request_id = uuid(81);
    execute.request.admin_operation_id = uuid(82);
    execute.request.dry_run = false;
    execute.request.params["preview_digest"] =
        json!(dry_run.preview.ok_or("missing preview digest")?.digest);
    assert_execution_refusals_keep_placement(h, &map, &execute).await?;

    let committed = receipt(issue(h, &map, &execute).await?)?;
    assert!(committed.preview.is_none());
    assert_eq!(position(h).await?, (5, 1, 8, "2".into()));
    assert_eq!(h.count("admin_character_rescue_audit").await?, 2);
    let replay = receipt(issue(h, &map, &execute).await?)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(committed)?
    );
    let mut different = execute;
    different.request.params["stuck_evidence_ref"] = json!("case:other");
    refused(
        issue(h, &map, &different).await?,
        ErrorCode::AdmIdempotencyConflict,
    );
    assert_eq!(position(h).await?, (5, 1, 8, "2".into()));
    Ok(())
}

async fn seed_content_activation(h: &Harness, map: &RescuePlacementMap<'_>) -> TestResult {
    let server_digest = map.cells.scope().generation_digest;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_content_activations(world_id,channel_id,activation_sequence,server_artifact_digest,
            client_artifact_digest,frame_binding_digest,issued_by,issued_at)
         VALUES($1::uuid,$2::uuid,1,$3,$4,$5,session_user,1)",
    )
        .bind(uuid(WORLD)).bind(uuid(CHANNEL)).bind(server_digest.as_slice())
        .bind(map.client_digest.as_slice()).bind(map.frame_digest.as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_destination(h: &Harness, map: &RescuePlacementMap<'_>) -> TestResult {
    sqlx::query(
        "INSERT INTO admin_character_rescue_destinations
         VALUES($1::uuid,$2::uuid,'thais_temple',1,$3,$4,5,1,8)",
    )
    .bind(uuid(WORLD))
    .bind(uuid(CHANNEL))
    .bind(map.cells.scope().generation_digest.as_slice())
    .bind(map.map_digest.as_slice())
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn exercise_relog(h: &Harness, map: &RescuePlacementMap<'_>) -> TestResult {
    let previous = uuid(49);
    // The first login's remembered Channel survives a same-Channel admission.
    sqlx::query(
        "INSERT INTO game_channel_switch_guards
             (character_id, world_id, last_channel_id, last_game_session_id)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid)",
    )
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .bind(uuid(CHANNEL))
    .bind(&previous)
    .execute(&h.pool)
    .await?;
    super::engnpc2_live_transport::fresh(h)
        .await
        .map_err(|error| format!("same-Channel fresh admission: {error}"))?;
    let session = GameSessionId::decode(&id(SESSION))?;
    let transport = AuthenticatedTransportRefV1::decode(&[9; 16])
        .map_err(crate::bestiary_postgres_harness::debug)?;
    let release = FreshAdmissionStore::from_root(h.root.clone())
        .with_final_position(FinalLastPosition {
            record: LastPositionRecord {
                world_id: map.world,
                cell: LastPositionCell {
                    x: 3,
                    y: 1,
                    floor: 8,
                },
                rest: None,
                coordinate_frame_digest: map.frame_digest,
                map_revision_digest: map.map_digest,
                server_artifact_digest: map.cells.scope().generation_digest,
                vitals: LastVitals::new(12, 3),
            },
            write_sequence: 1,
        })
        .release_logout_session(session, &uuid(40), transport)
        .await
        .map_err(|error| format!("same-Channel logout: {error}"))?;
    assert!(matches!(release, ExpiredLossReleaseV1::Released { .. }));

    let (switch_session, lease): (String, String) = sqlx::query_as(
        "SELECT c.last_game_session_id::text, p.character_lease_generation::text
         FROM game_channel_switch_guards c
         JOIN game_character_last_positions p USING (character_id, world_id)
         WHERE c.character_id=$1::uuid AND c.world_id=$2::uuid",
    )
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(switch_session, previous);
    assert_eq!(lease, "2");

    seed_content_activation(h, map).await?;
    seed_destination(h, map).await?;
    install_authorizer(h).await?;
    sqlx::query(
        "UPDATE game_platform_enforcement_configuration SET enabled=true,supported_policy_revision=1",
    )
    .execute(&h.pool)
    .await?;
    let mut command = request(h).await?;
    command.request.params["expected_location_revision"] = json!("2:1");
    let preview = receipt(issue(h, map, &command).await?)?
        .preview
        .ok_or("missing relog preview")?;
    command.request.request_id = uuid(81);
    command.request.admin_operation_id = uuid(82);
    command.request.dry_run = false;
    command.request.params["preview_digest"] = json!(preview.digest);
    assert!(receipt(issue(h, map, &command).await?)?.preview.is_none());
    assert_eq!(position(h).await?, (5, 1, 8, "2".into()));
    Ok(())
}

async fn assert_refusals_before_preview(
    h: &Harness,
    map: &RescuePlacementMap<'_>,
    preview: &NodeAdminRequest,
) -> TestResult {
    refused(issue(h, map, preview).await?, ErrorCode::AdmForbidden);
    install_authorizer(h).await?;
    refused(
        issue(h, map, preview).await?,
        ErrorCode::AdmPreconditionFailed,
    );
    let mut expired = preview.clone();
    expired
        .request
        .expires_at
        .clone_from(&expired.request.issued_at);
    refused(issue(h, map, &expired).await?, ErrorCode::AdmExpired);
    let mut invalid = preview.clone();
    invalid.request.params["world_id"] = json!(uuid(WORLD));
    refused(issue(h, map, &invalid).await?, ErrorCode::AdmInvalidParams);
    assert_eq!(h.count("admin_character_rescue_audit").await?, 0);
    Ok(())
}

async fn assert_execution_refusals_keep_placement(
    h: &Harness,
    map: &RescuePlacementMap<'_>,
    execute: &NodeAdminRequest,
) -> TestResult {
    sqlx::query("UPDATE admin_character_rescue_destinations SET policy_revision=2")
        .execute(&h.pool)
        .await?;
    refused(issue(h, map, execute).await?, ErrorCode::AdmPreviewStale);
    sqlx::query("UPDATE admin_character_rescue_destinations SET policy_revision=1")
        .execute(&h.pool)
        .await?;
    sqlx::query("UPDATE rescue_fixture_grants SET channel_id=$1::uuid")
        .bind(uuid(71))
        .execute(&h.pool)
        .await?;
    refused(issue(h, map, execute).await?, ErrorCode::AdmForbidden);
    sqlx::query("UPDATE rescue_fixture_grants SET channel_id=$1::uuid")
        .bind(uuid(CHANNEL))
        .execute(&h.pool)
        .await?;

    let mut restriction = h.pool.begin().await?;
    seed_jail(&mut restriction, 78).await?;
    refused(issue(h, map, execute).await?, ErrorCode::AdmBusy);
    restriction.rollback().await?;

    // Force the receipt write to fail after UPDATE. The pending transaction must
    // leave the placement, ledger and operation claim available for a clean attempt.
    sqlx::query(
        "ALTER TABLE admin_node_receipts ADD CONSTRAINT rescue_fixture_refuse_execute
                 CHECK ((receipt->'preview') <> 'null'::jsonb)",
    )
    .execute(&h.pool)
    .await?;
    refused(
        issue(h, map, execute).await?,
        ErrorCode::AdmTargetUnavailable,
    );
    sqlx::query("ALTER TABLE admin_node_receipts DROP CONSTRAINT rescue_fixture_refuse_execute")
        .execute(&h.pool)
        .await?;
    // Simulate time advancing after the final node-side check, before PostgreSQL
    // decides COMMIT. The real deferred deadline check aborts the effect.
    sqlx::raw_sql(
        "CREATE FUNCTION rescue_fixture_expire_at_commit() RETURNS trigger
         LANGUAGE plpgsql AS $$
         BEGIN
             NEW.expires_at := clock_timestamp() - interval '1 second';
             RETURN NEW;
         END $$;
         CREATE TRIGGER rescue_fixture_expire_at_commit BEFORE INSERT ON admin_character_rescue_audit
         FOR EACH ROW EXECUTE FUNCTION rescue_fixture_expire_at_commit();",
    ).execute(&h.pool).await?;
    refused(issue(h, map, execute).await?, ErrorCode::AdmExpired);
    sqlx::query("DROP TRIGGER rescue_fixture_expire_at_commit ON admin_character_rescue_audit")
        .execute(&h.pool)
        .await?;
    assert_eq!(position(h).await?, (3, 1, 8, "1".into()));
    assert_eq!(h.count("admin_character_rescue_audit").await?, 1);
    assert_eq!(h.count("admin_node_receipts").await?, 1);
    Ok(())
}

async fn seed_jail(connection: &mut sqlx::PgConnection, seed: u8) -> TestResult {
    sqlx::query(
        "INSERT INTO game_platform_enforcement_streams
         (sanction_stream_id,decision_revision,profile,account_id,character_id,state,
          effective_at_ms,expires_at_ms,reason_code,policy_revision)
         VALUES($1::uuid,1,'JAIL',$2::uuid,$3::uuid,'PENDING',
          game_platform_enforcement_now_ms()+60000,game_platform_enforcement_now_ms()+120000,1,1)",
    )
    .bind(uuid(seed))
    .bind(uuid(40))
    .bind(uuid(CHARACTER))
    .execute(connection)
    .await?;
    Ok(())
}
