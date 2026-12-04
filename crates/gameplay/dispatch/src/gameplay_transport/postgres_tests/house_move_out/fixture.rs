use super::*;
const PREPARE_ENTRANT_SQL: &str = "INSERT INTO game_house_scope_handoffs(handoff_id,direction,character_id,account_id,world_id,origin_channel_id,source_game_session_id,source_connection_generation,source_character_lease_generation,source_scope_ownership_generation,house_key,destination_scope_ownership_generation,acl_revision,reserved_tile,state,prepared_at) SELECT game_character_uuid_v7(),1,character_id,account_id,world_id,runtime_scope_channel_id,game_session_id,current_generation,character_lease_generation,scope_ownership_generation,$1,1,0,'entry',1,1 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($2,'hex')::uuid";
fn uuid(id: &[u8; 16]) -> String {
    let h = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}
pub(super) async fn reclaim_character(
    h: &Harness,
    character: u8,
    account: u8,
    world: u8,
    now: i64,
) -> TestResult<crate::domain::CharacterId> {
    // The independent producer fixture supplies a bounded authenticated decision. Only the
    // real bootstrap writer creates the root, issuer floor, operation receipt and audit data.
    use crate::durability::native_admission_source::{
        DescriptorRegistration, FreshStoreProvenance, NativeSourceOperation, NativeSourceSubject,
        SourceObservation,
    };
    if character == 60 {
        let descriptor = DescriptorRegistration {
            revision: 1,
            facts: vec![1],
            installed_at: now,
        };
        let provenance = FreshStoreProvenance {
            namespace: "house-fixture-source".into(),
            authorization: "independent-platform-fixture".into(),
            source_authority: "platform".into(),
            initialized_at: now,
        };
        assert!(
            h.root
                .record_native_source_descriptor_issuance(
                    "platform",
                    descriptor.clone(),
                    Some(provenance.clone())
                )
                .await
                .map_err(debug)?
        );
        h.root
            .initialize_native_admission_source(&h.node, provenance, descriptor)
            .await
            .map_err(debug)?;
    }
    let account_text = uuid(&id(account));
    let revision = u64::from(character);
    let security = serde_json::json!({
        "version": 1, "operation": "ReadAccountSecurityV1", "result": "observed",
        "source_authority": "platform", "source_revision": revision.to_string(),
        "decision_identity": revision.to_string(), "source_observed_at": now.to_string(),
        "clock_uncertainty_seconds": "0", "account_id": account_text,
        "purpose": "platform_security", "scope": "fresh_admission", "allowed": true,
        "minimum_valid_generation": "1",
    });
    h.root
        .accept_native_source_observation(
            &h.node,
            SourceObservation {
                source_authority: "platform".into(),
                operation: NativeSourceOperation::ReadAccountSecurityV1,
                subject: NativeSourceSubject::account_security(account_text.clone())
                    .map_err(debug)?,
                source_revision: revision,
                decision_identity: revision.to_string(),
                observed_at: now,
                semantic_facts: serde_json::to_vec(&security)?,
            },
        )
        .await
        .map_err(debug)?;
    let wire = serde_json::json!({
        "contract_version": 4, "variant": "OPERATOR_CONTROL_PLANE_BOOTSTRAP",
        "issuer_authority": "OTERYN_PLATFORM_CHARACTER_AUTHORITY",
        "issuer_decision_id": uuid(&id(character + 20)),
        "source_revision": revision.to_string(),
        "operation_id": uuid(&id(character)),
        "operation": "INITIAL_CHARACTER_BOOTSTRAP", "account_id": account_text,
        "target_world_id": uuid(&id(world)),
        "requested_sex":"Male","requested_vocation":"Knight","requested_name": format!("House Reclaimer {}{}", char::from(b'A' + character / 26), char::from(b'a' + character % 26)),
        "interpretation_context": {"profile_revision":"profile-1", "ruleset_revision":"ruleset-1",
            "content_revision":"content-1", "starter_template_revision":"starter-1"},
        "issued_at_source": (now - 1).to_string(), "expires_at_source": (now + 120).to_string(),
        "audience":"OTERYN_GAME_CHARACTER_AUTHORITY",
    });
    let intent = crate::character_bootstrap_intent::decode_producer_response(
        &serde_json::to_vec(&wire)?,
        id(character),
    )
    .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let bootstrapped = h
        .root
        .bootstrap_character(&recovery, &h.node, &intent)
        .await
        .map_err(debug)?;
    assert_eq!(bootstrapped.revision.get(), 1);
    Ok(bootstrapped.character_id)
}

pub(super) async fn assign_recipient_world(h: &Harness, world: u8) -> TestResult {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};

    let world = id(world);
    let channel = id(44);
    sqlx::query(
        "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation)
         VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .execute(&h.pool)
    .await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([44; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope: RuntimeScopeRefV1::channel(
                    WorldId::decode(&world).map_err(debug)?,
                    ChannelId::decode(&channel).map_err(debug)?,
                ),
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, AssignmentOutcome::Committed(_)),
        "{outcome:?}"
    );
    Ok(())
}

pub(super) async fn set_recipient_lifecycle(
    h: &Harness,
    recipient: [u8; 16],
    lifecycle: i16,
    now: i64,
) -> TestResult {
    let character = uuid(&recipient);
    let account = uuid(&id(70));
    sqlx::query(
        "INSERT INTO game_character_progression_state(character_id,character_revision,level,
         total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,
         evidence_revision,declaration_revision,policy_revision,reward_revision)
         VALUES($1::uuid,1,1,0,'profile-1','ruleset-1','content-1','simulation-1',
                'evidence-1','declaration-1','policy-1','reward-1')",
    )
    .bind(&character)
    .execute(&h.pool)
    .await?;
    match lifecycle {
        2 => lock_recipient(h, &character, &account, now).await,
        4 => retire_recipient(h, &character, &account, now).await,
        _ => Err(format!("unexpected fixture lifecycle {lifecycle}").into()),
    }
}

async fn retire_recipient(h: &Harness, character: &str, account: &str, now: i64) -> TestResult {
    use crate::native_admission_source::character_commands::{Decision, Input};

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let operation = uuid(&id(61));
    let command = "ScheduleCharacterDeletion";
    let raw = format!(
        r#"{{"contract_version":2,"command":"{command}","variant":"PLATFORM_USER_DELETE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"61","operation_id":"{operation}","character_id":"{character}","account_id":"{account}","expected_character_revision":"1","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(&id(81)), now - 1, now + 120,
    );
    let decision = h
        .root
        .decide_character_service(
            &authority,
            &h.node,
            "oteryn:character-authority:primary",
            (command, &operation),
            Input::Intent(raw.as_bytes()),
        )
        .await;
    assert!(
        matches!(&decision, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
        "{decision:?}"
    );

    sqlx::query(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT LANGUAGE sql
         STABLE SET search_path=pg_catalog,public AS
         'SELECT effective_at FROM public.game_character_service_deletions LIMIT 1'",
    )
    .execute(&h.pool)
    .await?;
    assert!(
        h.root
            .finalize_character_service_deletion(&authority, &h.node)
            .await
            .map_err(debug)?
    );
    sqlx::query(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT LANGUAGE sql
         STABLE SET search_path=pg_catalog,public AS 'SELECT public.game_account_closure_now()'",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn lock_recipient(h: &Harness, character: &str, account: &str, now: i64) -> TestResult {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};

    const ISSUER: &str = "OTERYN_PLATFORM_BAZAAR_AUTHORITY";
    const KID: &str = "house-reclaim-fixture";
    let world = uuid(&id(WORLD));
    let operation = uuid(&id(61));
    let issuer_decision = uuid(&id(81));
    let listing = uuid(&id(62));
    let lock = uuid(&id(63));
    let (name, created): (String, i64) = sqlx::query_as(
        "SELECT r.name,c.occurred_at/1000 FROM game_character_roots r
         JOIN game_character_creation_receipts c USING(character_id) WHERE r.character_id=$1::uuid",
    )
    .bind(character)
    .fetch_one(&h.pool)
    .await?;
    let (health, mana, _) =
        oteryn_gameplay_characters::vitals::maxima("knight", 1, 268435455, 16383)
            .ok_or("recipient vitals")?;
    let capacity = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(1, "knight")
        .map_err(debug)?;
    let speed = oteryn_gameplay_characters::speed::player_base_speed(1).ok_or("recipient speed")?;
    let snapshot = format!(
        concat!(
            "{{\"contract_version\":1,\"issuer_authority\":\"OTERYN_GAME_BAZAAR_AUTHORITY\",",
            "\"audience\":\"{issuer}\",\"source_authority\":\"oteryn:game:primary\",",
            "\"listing_id\":\"{listing}\",\"seller_account_id\":\"{account}\",\"character_id\":\"{character}\",",
            "\"world_id\":\"{world}\",\"lock_id\":\"{lock}\",\"lock_revision\":\"1\",\"character_revision\":\"2\",",
            "\"eligibility_revision\":\"1\",\"projection_epoch\":\"1\",\"captured_at\":\"{now}\",\"name\":{name},",
            "\"vocation\":2,\"level\":\"1\",\"experience\":\"0\",\"created_at\":\"{created}\",",
            "\"health\":\"{health}\",\"health_max\":\"{health}\",\"mana\":\"{mana}\",\"mana_max\":\"{mana}\",",
            "\"capacity_centi_oz\":\"{capacity}\",\"speed\":\"{speed}\",\"blessings\":[],\"skills\":[],",
            "\"world_transfer_eligible\":null,\"appearance\":null,\"items\":null,\"store_grants\":null,",
            "\"outfits\":null,\"mounts\":null,\"achievements\":null,\"quests\":null}}",
        ),
        issuer = ISSUER,
        listing = listing,
        account = account,
        character = character,
        world = world,
        lock = lock,
        now = now,
        name = serde_json::to_string(&name)?,
        created = created,
        health = health,
        mana = mana,
        capacity = capacity,
        speed = speed,
    );
    let signing = SigningKey::from_bytes(&[23; 32]);
    let digest: String = Sha256::digest(snapshot.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let signing_input = format!(
        "oteryn-v2-bazaar-character-snapshot-v1.{}",
        URL_SAFE_NO_PAD.encode(&snapshot),
    );
    let signed = format!(
        r#"{{"snapshot":{snapshot},"snapshot_hash":"{digest}","alg":"Ed25519","kid":"{KID}","signature":"{}"}}"#,
        URL_SAFE_NO_PAD.encode(signing.sign(signing_input.as_bytes()).to_bytes()),
    );
    let intent = format!(
        r#"{{"contract_version":2,"command":"LockBazaarCharacter","variant":"PLATFORM_BAZAAR","issuer_authority":"{ISSUER}","issuer_decision_id":"{issuer_decision}","source_revision":"61","operation_id":"{operation}","listing_id":"{listing}","seller_account_id":"{account}","world_id":"{world}","character_id":"{character}","expected_character_revision":"1","eligibility_revision":"1","snapshot_schema_version":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_BAZAAR_AUTHORITY"}}"#,
        now - 1, now + 120,
    );
    let receipt = format!(
        r#"{{"contract_version":2,"operation":"PublishCharacterCommandReceiptV1","source_authority":"oteryn:character-authority:primary","command":"LockBazaarCharacter","operation_id":"{operation}","outcome":"COMMITTED","result_code":"CHAR_CMD_OK","result_data":{{"character_id":"{character}","lock_id":"{lock}","lock_revision":"1","eligibility_revision":"1","signed_snapshot":{signed}}},"recovery_generation":"1","decided_at":"{now}"}}"#,
    );

    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_bazaar_signing_keys(kid,public_key,revoked) VALUES($1,$2,false)")
        .bind(KID)
        .bind(signing.verifying_key().as_bytes().as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_bazaar_character_transitions
         (issuer,operation_id,character_id,old_account,new_account,old_lifecycle,new_lifecycle,old_revision,new_revision)
         VALUES($1,$2::uuid,$3::uuid,$4::uuid,$4::uuid,1,2,1,2)",
    )
    .bind(ISSUER)
    .bind(&operation)
    .bind(character)
    .bind(account)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_character_roots SET lifecycle=2,character_revision=2 WHERE character_id=$1::uuid")
        .bind(character)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_bazaar_locks
         (lock_id,listing_id,character_id,seller_account_id,world_id,revision,state,snapshot,
          snapshot_hash,signed_snapshot,terminal_owner,last_operation_id)
         VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,$5::uuid,1,'locked',$6,sha256($6),$7,$4::uuid,$8::uuid)",
    )
    .bind(lock)
    .bind(listing)
    .bind(character)
    .bind(account)
    .bind(&world)
    .bind(snapshot.as_bytes())
    .bind(signed.as_bytes())
    .bind(&operation)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_bazaar_decisions
         (issuer,operation_id,command,intent,receipt,result_code,recovery_generation,decided_at,
          event_id,transaction_id,world_id,payload)
         VALUES($1,$2::uuid,'LockBazaarCharacter',$3,$4,'CHAR_CMD_OK',1,$5,
          game_character_uuid_v7(),game_character_uuid_v7(),$6::uuid,
          game_bazaar_bytes(1,sha256($3)) || game_bazaar_bytes(2,sha256($4)) || decode('1801','hex'))",
    )
    .bind(ISSUER)
    .bind(operation)
    .bind(intent.as_bytes())
    .bind(receipt.as_bytes())
    .bind(now)
    .bind(world)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn house_and_items(h: &Harness, recipient: [u8; 16], count: i32) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/tests/support/owned_house_fixture.sql"
    )))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    // Historical ownership also includes BED-1's revision anchor; the real
    // owner-change trigger requires it even when this house has no sleepers.
    sqlx::query("INSERT INTO game_house_bed_revisions(world_id,house_key,revision) VALUES(encode($1,'hex')::uuid,$2,1)")
        .bind(id(WORLD).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) VALUES(encode($1,'hex')::uuid,$2,'guest',encode($3,'hex')::uuid)")
        .bind(id(WORLD).as_slice()).bind(HOUSE).bind(recipient.as_slice()).execute(&mut *tx).await?;
    sqlx::query("CREATE TEMP TABLE house_items ON COMMIT DROP AS SELECT game_character_uuid_v7() AS item,game_character_uuid_v7() AS mint,game_character_uuid_v7() AS placement,n AS ordinal FROM generate_series(1,$1) n")
        .bind(count).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT item,encode($1,'hex')::uuid,'Item','oteryn:content.item.vase','r1',1,1,mint FROM house_items")
        .bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations SELECT item,encode($1,'hex')::uuid,$2,'\x01'::bytea,ordinal,placement FROM house_items")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) SELECT item,encode($1,'hex')::uuid,$2,CASE WHEN ordinal%2=0 THEN encode($3,'hex')::uuid ELSE encode($4,'hex')::uuid END,placement,1 FROM house_items")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(recipient.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn overdue(h: &Harness) -> TestResult {
    sqlx::query("INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at) SELECT world_id,house_key,owner_character_id,ownership_revision,1,floor(extract(epoch FROM clock_timestamp())*1000)::bigint-86400001,floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1 FROM game_house_ownership WHERE house_key=$1")
        .bind(HOUSE).execute(&h.pool).await?;
    Ok(())
}

pub(super) fn invalid_commands(
    original: AdmittedSession,
    admitted: AdmittedSession,
    due: i64,
) -> TestResult<Vec<(AdmittedSession, u32, Vec<u8>)>> {
    let encoded = |house: &str, action, due| {
        encode_house_move_out_request(&HouseMoveOutRequest {
            house: house.into(),
            action,
            due_at_unix_ms: due,
        })
        .map_err(debug)
    };
    let mut no_cap = admitted;
    no_cap.continuity.selected_capabilities = SelectedCapabilities::NONE;
    Ok(vec![
        (
            original,
            COMMAND_TYPE_HOUSE_MOVE_OUT,
            encoded(HOUSE, 1, due)?,
        ),
        (no_cap, COMMAND_TYPE_HOUSE_MOVE_OUT, encoded(HOUSE, 1, due)?),
        (admitted, COMMAND_TYPE_HOUSE_MOVE_OUT, vec![0]),
        (admitted, COMMAND_TYPE_HOUSE_MOVE_OUT, encoded(HOUSE, 1, 1)?),
        (
            admitted,
            COMMAND_TYPE_HOUSE_MOVE_OUT,
            encoded(HOUSE, 1, i64::MAX)?,
        ),
        (
            admitted,
            COMMAND_TYPE_HOUSE_MOVE_OUT,
            encoded("oteryn:content.house.other", 1, due)?,
        ),
        (admitted, COMMAND_TYPE_HOUSE_MOVE_OUT, encoded(HOUSE, 0, 0)?),
        (
            admitted,
            COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
            encoded(HOUSE, 2, 0)?,
        ),
    ])
}

pub(super) async fn assert_frozen(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    let error = sqlx::query(PREPARE_ENTRANT_SQL)
        .bind(HOUSE)
        .bind(id(50).as_slice())
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("new entry was not fenced")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("55P03")
    );
    tx.rollback().await?;

    let mut tx = h.pool.begin().await?;
    let error=sqlx::query("DELETE FROM game_item_house_reclaim_provenance WHERE item_instance_id=(SELECT item_instance_id FROM game_item_house_reclaim_provenance LIMIT 1)").execute(&mut *tx).await.err().ok_or("provenance fence missing")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("55P03")
    );
    tx.rollback().await?;
    let mut tx = h.pool.begin().await?;
    let error=sqlx::query("UPDATE game_item_instances SET quantity=quantity+1 WHERE item_instance_id=(SELECT item_instance_id FROM game_item_house_interior_locations LIMIT 1)").execute(&mut *tx).await.err().ok_or("item fence missing")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("55P03")
    );
    tx.rollback().await?;
    let mut tx = h.pool.begin().await?;
    let deleted = sqlx::query("DELETE FROM game_house_acl_entries WHERE house_key=$1")
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?;
    assert_eq!(deleted.rows_affected(), 1);
    let error = sqlx::query("SET CONSTRAINTS game_house_management_acl_proven IMMEDIATE")
        .execute(&mut *tx)
        .await
        .expect_err("ACL deletion without release or management receipt committed");
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
    tx.rollback().await?;
    Ok(())
}

pub(super) async fn assert_final(h: &Harness, recipient: [u8; 16], bound: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations SELECT item_instance_id,world_id,$1,'frozen',1,game_character_uuid_v7() FROM game_character_inbox_deliveries LIMIT 1")
        .bind(HOUSE).execute(&mut *tx).await?;
    // Release removes the immediate content fence; native placement proof is
    // still checked by the deferred constraint at commit.
    let error = sqlx::query("SET CONSTRAINTS game_house_location_proven IMMEDIATE")
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("unproven placement accepted after release")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
    tx.rollback().await?;

    let rows:Vec<(Vec<u8>,i64)>=sqlx::query_as("SELECT uuid_send(character_id),count(*) FROM game_character_inbox_deliveries WHERE cause_kind='HOUSE_DISPOSITION' GROUP BY character_id ORDER BY character_id")
        .fetch_all(&h.pool).await?;
    assert_eq!(rows.len(), if bound { 2 } else { 1 });
    assert_eq!(
        rows.iter()
            .find(|(id, _)| id == &recipient)
            .map(|(_, n)| *n),
        if bound { Some(51) } else { None }
    );
    assert_eq!(
        rows.iter().find(|(c, _)| c == &id(41)).map(|(_, n)| *n),
        Some(if bound { 50 } else { 101 })
    );
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_house_interior_locations")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(remaining, 0);
    let released: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_house_ownership WHERE house_key=$1 AND owner_character_id IS NULL) AND EXISTS(SELECT 1 FROM game_house_properties WHERE house_key=$1 AND state=1 AND owner_character_id IS NULL AND owner_account_id IS NULL AND content_fence_operation IS NULL) AND NOT EXISTS(SELECT 1 FROM game_account_housing_slots WHERE house_key=$1) AND NOT EXISTS(SELECT 1 FROM game_house_acl_entries WHERE house_key=$1) AND NOT EXISTS(SELECT 1 FROM game_house_acl WHERE house_key=$1) AND NOT EXISTS(SELECT 1 FROM game_house_editors WHERE house_key=$1) AND EXISTS(SELECT 1 FROM game_house_dispositions WHERE house_key=$1 AND state=3 AND released_at IS NOT NULL)")
            .bind(HOUSE)
            .fetch_one(&h.pool)
            .await?;
    assert!(released);
    assert!(
        !sqlx::query_scalar::<_, bool>(
            "SELECT game_house_move_out_release(operation_id) FROM game_house_dispositions WHERE house_key=$1 AND state=3",
        )
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?
    );
    // A released operation no longer content-fences the vacant house.
    sqlx::query("SELECT game_house_disposition_fence_check(encode($1,'hex')::uuid,$2,NULL,FALSE)")
        .bind(id(WORLD).as_slice())
        .bind(HOUSE)
        .execute(&h.pool)
        .await?;
    let events:i64=sqlx::query_scalar("SELECT count(*) FROM game_house_disposition_audit_outbox WHERE event_type_id=8 AND envelope_sha256=sha256(envelope)").fetch_one(&h.pool).await?;
    assert_eq!(events, 7); // notice/cancel twice, freeze, 100, 1
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_house_disposition_guild_fence_abi()=1")
            .fetch_one(&h.pool)
            .await?
    );
    Ok(())
}

pub(super) async fn assert_runtime_privileges(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_house_disposition_guild_fence_abi()=1")
            .fetch_one(&mut *tx)
            .await?
    );
    for table in [
        "game_house_dispositions",
        "game_house_disposition_commands",
        "game_house_disposition_census",
        "game_house_disposition_steps",
    ] {
        let access: bool = sqlx::query_scalar(
            "SELECT has_table_privilege(current_user,$1,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE')",
        )
        .bind(table)
        .fetch_one(&mut *tx)
        .await?;
        assert!(!access, "private {table}");
    }
    for signature in [
        "game_house_disposition_advance(uuid,integer,integer,integer)",
        "game_house_move_out_apply(uuid,text,uuid,boolean,bigint,bigint)",
        "game_house_disposition_fence_check(uuid,text,uuid,boolean)",
        "game_character_inbox_deliver(uuid,uuid,uuid,text,text)",
    ] {
        let access: bool =
            sqlx::query_scalar("SELECT has_function_privilege(current_user,$1,'EXECUTE')")
                .bind(signature)
                .fetch_one(&mut *tx)
                .await?;
        assert!(!access, "private {signature}");
    }
    tx.rollback().await?;
    Ok(())
}

pub(super) async fn prepare_entrant(h: &Harness) -> TestResult {
    sqlx::query(PREPARE_ENTRANT_SQL)
        .bind(HOUSE)
        .bind(id(50).as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}

pub(super) async fn blocked_steps_rollback(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    // A retained PREPARED entrant prevents any delivery after the census is frozen.
    owner
        .drain_source_house_dispositions()
        .await
        .map_err(debug)?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_house_disposition_steps")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    sqlx::query("DELETE FROM game_house_scope_handoffs WHERE house_key=$1 AND state=1")
        .bind(HOUSE)
        .execute(&h.pool)
        .await?;
    // Inject an Inbox failure without replacing/disabling any production guard.
    sqlx::raw_sql("CREATE FUNCTION test_house_inbox_failure() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected Inbox failure' USING ERRCODE='23514'; END $$; CREATE TRIGGER test_house_inbox_failure BEFORE INSERT ON game_character_inbox_deliveries FOR EACH ROW EXECUTE FUNCTION test_house_inbox_failure();").execute(&h.pool).await?;
    assert!(owner.drain_source_house_dispositions().await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_house_disposition_steps")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_house_interior_locations")
            .fetch_one(&h.pool)
            .await?,
        101
    );
    sqlx::raw_sql("DROP TRIGGER test_house_inbox_failure ON game_character_inbox_deliveries; DROP FUNCTION test_house_inbox_failure();").execute(&h.pool).await?;
    Ok(())
}

pub(super) async fn runtime_root(
    h: &Harness,
    admin: &str,
) -> TestResult<crate::durability::DurabilityRoot> {
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&h.pool)
        .await?;
    let prefix = admin.strip_suffix("/postgres").ok_or("admin route")?;
    let url = format!("{prefix}/{database}?options=-c%20role%3Doteryn_game_runtime");
    let probe = sqlx::PgPool::connect(&url).await?;
    let role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&probe)
        .await?;
    assert_eq!(role, "oteryn_game_runtime");
    probe.close().await;
    let root = crate::durability::DurabilityRoot::connect_test_runtime(&url)?;
    assert!(root.maintain_ready_once().await?);
    Ok(root)
}

pub(super) async fn assert_unproven_removal_closed(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("DELETE FROM game_item_house_interior_locations WHERE item_instance_id=(SELECT item_instance_id FROM game_item_house_interior_locations LIMIT 1)").execute(&mut *tx).await?;
    let error = sqlx::query("SET CONSTRAINTS game_house_location_proven IMMEDIATE")
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("unproven native removal committed")?;
    assert!(
        error
            .to_string()
            .contains("house removal lacks actual source shape")
    );
    tx.rollback().await?;
    Ok(())
}

pub(super) async fn assert_unproven_checkpoint_closed(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SELECT game_house_disposition_advance(operation_id,2000,100,0) FROM game_house_dispositions WHERE state=1").execute(&mut *tx).await?;
    let error = sqlx::query("SET CONSTRAINTS game_house_disposition_checkpoint_event IMMEDIATE")
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("checkpoint without event committed")?;
    assert!(
        error
            .to_string()
            .contains("house disposition lacks own physical HouseOperation event")
    );
    tx.rollback().await?;
    Ok(())
}

// An initial bound-item fixture supplies the existing authoritative owner field.
// The new unbound case intentionally leaves every item without that field.
pub(super) async fn bind_fixture_items(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause) SELECT item_instance_id,world_id,reclaim_subject_character_id,'DAILY_REWARD' FROM game_item_house_reclaim_provenance WHERE house_key=$1").bind(HOUSE).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn furniture_item(h: &Harness) -> TestResult<[u8; 16]> {
    let item:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_house_interior_locations WHERE house_key=$1 ORDER BY item_instance_id LIMIT 1").bind(HOUSE).fetch_one(&h.pool).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i6355',definition_revision_ref='definition-r1' WHERE item_instance_id=encode($1,'hex')::uuid").bind(&item).execute(&mut *tx).await?;
    tx.commit().await?;
    item.try_into().map_err(|_| "fixture item UUID".into())
}
pub(super) async fn assert_wrapped(h: &Harness, item: [u8; 16]) -> TestResult {
    let row:(String,i64,i16)=sqlx::query_as("SELECT i.definition_production_key,i.quantity,i.lifecycle FROM game_item_instances i JOIN game_item_character_inbox_locations l USING(item_instance_id,world_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND l.character_id=encode($2,'hex')::uuid").bind(item.as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        row,
        ("oteryn:item.tibia.i23398".into(), 1, 1),
        "Canary wrapItem uses a decoration kit and preserves the source identity"
    );
    let seal=h.recovery.seal_current().map_err(debug)?;
    let authority=h.root.open_character_authority(&seal).await.map_err(debug)?;
    let target=h.root.house_furniture_kit_target(&authority,item).await?.ok_or("wrapped origin must remain usable")?;
    assert_eq!((target.family.as_str(),target.production_key.as_str(),target.revision_ref.as_str()),("Item","oteryn:item.tibia.i6355","definition-r1"));
    Ok(())
}
