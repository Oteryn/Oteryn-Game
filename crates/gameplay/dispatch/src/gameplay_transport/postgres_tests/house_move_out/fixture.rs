use super::*;
use crate::durability::{
    house_interior::{HouseCharacterSource, HouseItemAction, HouseItemOutcome, HouseItemRequest},
    house_scope_handoff::{
        HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentOutcome,
        HouseScopeAssignmentRequest,
    },
    item_mint::{
        GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
    },
    item_transfer::{
        CurrentCharacterItemFence, ItemDefinitionFacts, ItemStackClass, ItemTransferDestination,
        ItemTransferOutcome, ItemTransferRequest, ItemWeightLookup, ItemWeightRefused,
    },
    runtime_scope_assignment::{ControlActor, OperationKey},
    spell_owner_commit::SpellLanePermit,
};
use crate::foundation::{
    CommandId, CommandRef, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
};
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
        "requested_sex":"Male","requested_vocation":"Knight","requested_name": format!("House Reclaimer {}x{}", char::from(b'A' + character / 26), char::from(b'a' + character % 26)),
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

pub(super) async fn set_historical_house_owner(h: &Harness, owner: [u8; 16]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let rows: (i64, i64, i64) = sqlx::query_as(
        "WITH new_owner AS (
            SELECT character_id, account_id FROM game_character_roots WHERE character_id=$3::uuid
         ), property AS (
            UPDATE game_house_properties
            SET owner_character_id=new_owner.character_id, owner_account_id=new_owner.account_id
            FROM new_owner WHERE world_id=$1::uuid AND house_key=$2 RETURNING 1
         ), ownership AS (
            UPDATE game_house_ownership SET owner_character_id=new_owner.character_id
            FROM new_owner WHERE world_id=$1::uuid AND house_key=$2 RETURNING 1
         ), housing AS (
            UPDATE game_account_housing_slots AS slot SET account_id=new_owner.account_id
            FROM new_owner WHERE slot.world_id=$1::uuid AND slot.house_key=$2 RETURNING 1
         )
         SELECT (SELECT count(*) FROM property), (SELECT count(*) FROM ownership),
                (SELECT count(*) FROM housing)",
    )
    .bind(uuid(&id(WORLD)))
    .bind(HOUSE)
    .bind(uuid(&owner))
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(rows, (1, 1, 1));
    tx.commit().await?;
    Ok(())
}

pub(super) async fn retire_recipient(h: &Harness, recipient: [u8; 16]) -> TestResult {
    use crate::native_admission_source::character_commands::{Decision, Input};

    let character = uuid(&recipient);
    let account = uuid(&id(70));
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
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
            (command, &operation, 61),
            Input::Intent(raw.as_bytes()),
        )
        .await;
    assert!(
        matches!(&decision, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
        "{decision:?}"
    );

    use crate::native_admission_source::character_services_v2::MAX_INTENT_TTL_SECONDS;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT LANGUAGE sql
         STABLE SET search_path=pg_catalog,public AS
         'SELECT effective_at + {MAX_INTENT_TTL_SECONDS} FROM public.game_character_service_deletions LIMIT 1'",
    )))
    .execute(&h.pool)
    .await?;
    let page = h.root.finalize_character_service_deletion_page(&authority, &h.node, None, &Default::default())
        .await.map_err(debug)?;
    assert_eq!(page.finalized, 1);
    assert_eq!(page.failed, 0);
    sqlx::query(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT LANGUAGE sql
         STABLE SET search_path=pg_catalog,public AS 'SELECT public.game_account_closure_now()'",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

pub(super) async fn assert_bazaar_owner_lock_refused(h: &Harness, recipient: [u8; 16]) -> TestResult {
    use crate::native_admission_source::character_commands::Decision;

    let character = uuid(&recipient);
    let account = uuid(&id(70));
    let world = uuid(&id(WORLD));
    let operation = uuid(&id(61));
    let command = "LockBazaarCharacter";
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let raw = format!(
        r#"{{"contract_version":2,"command":"{command}","variant":"PLATFORM_BAZAAR","issuer_authority":"OTERYN_PLATFORM_BAZAAR_AUTHORITY","issuer_decision_id":"{}","source_revision":"61","operation_id":"{operation}","listing_id":"{}","seller_account_id":"{account}","world_id":"{world}","character_id":"{character}","expected_character_revision":"1","eligibility_revision":"1","snapshot_schema_version":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_BAZAAR_AUTHORITY"}}"#,
        uuid(&id(81)), uuid(&id(62)), now - 1, now + 120,
    );
    sqlx::query("UPDATE game_bazaar_configuration SET enabled=true,policy=$1::jsonb WHERE singleton")
        .bind(serde_json::json!({"escrow_account_id": uuid(&id(73))}))
        .execute(&h.pool)
        .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let decision = h.root.decide_bazaar_command(
        &authority, &h.node, "oteryn:character-authority:primary", command, &operation, raw.as_bytes(),
    ).await;
    assert!(
        matches!(&decision, Decision::Publish { result_code, .. }
            if result_code == "CHAR_CMD_HOUSING_NOT_PREPARED"),
        "{decision:?}"
    );
    Ok(())
}

pub(super) async fn house_and_items(h: &Harness, recipient: [u8; 16], count: i32) -> TestResult {
    house_and_items_for_recipient(h, recipient, count, false, false).await
}

pub(super) async fn house_and_items_for_recipient(
    h: &Harness,
    recipient: [u8; 16],
    count: i32,
    recipient_owns_house: bool,
    corrupt_cross_world: bool,
) -> TestResult {
    let owner = if recipient_owns_house {
        recipient
    } else {
        id(41)
    };
    seed_house(h, owner, (!recipient_owns_house).then_some(recipient)).await?;
    place_house_items(
        h,
        owner,
        if corrupt_cross_world {
            owner
        } else {
            recipient
        },
        count,
    )
    .await?;
    if corrupt_cross_world {
        let mut tx = h.pool.begin().await?;
        // The historical guest ACL above deliberately names a Character in another World.
        // Corrupt only the placed item's reclaim subject to exercise InboxWorldMismatch.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let updated = sqlx::query(
            "UPDATE game_item_house_reclaim_provenance
             SET reclaim_subject_character_id=$2::uuid WHERE house_key=$1",
        )
        .bind(HOUSE)
        .bind(uuid(&recipient))
        .execute(&mut *tx)
        .await?;
        assert_eq!(updated.rows_affected(), 1);
        tx.commit().await?;
    }
    Ok(())
}

async fn seed_house(h: &Harness, owner: [u8; 16], guest: Option<[u8; 16]>) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // Historical ownership, bed revision and guest ACL precede the placement writer.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/tests/support/owned_house_fixture.sql"
    )))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(owner.as_slice())
    .execute(&mut *tx)
    .await?;
    // Historical ownership also includes BED-1's revision anchor; the real
    // owner-change trigger requires it even when this house has no sleepers.
    sqlx::query("INSERT INTO game_house_bed_revisions(world_id,house_key,revision) VALUES(encode($1,'hex')::uuid,$2,1)")
        .bind(id(WORLD).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
    if let Some(recipient) = guest {
        sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) VALUES(encode($1,'hex')::uuid,$2,'guest',encode($3,'hex')::uuid)")
            .bind(id(WORLD).as_slice()).bind(HOUSE).bind(recipient.as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn oversized_house(h: &Harness) -> TestResult {
    // The oversized-census test needs 2,001 historical rows. The production
    // placement writer rejects a deposit once the House holds 2,000 items.
    let owner = id(41);
    seed_house(h, owner, Some(owner)).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("CREATE TEMP TABLE house_items ON COMMIT DROP AS SELECT game_character_uuid_v7() AS item,game_character_uuid_v7() AS mint,game_character_uuid_v7() AS placement,n AS ordinal FROM generate_series(1,$1) n")
        .bind(2001).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT item,encode($1,'hex')::uuid,'Item','oteryn:content.item.vase','r1',1,1,mint FROM house_items")
        .bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations SELECT item,encode($1,'hex')::uuid,$2,'\x01'::bytea,ordinal,placement FROM house_items")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) SELECT item,encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,placement,1 FROM house_items")
        .bind(id(42).as_slice()).bind(HOUSE).bind(owner.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn place_house_items(
    h: &Harness,
    owner: [u8; 16],
    recipient: [u8; 16],
    count: i32,
) -> TestResult {
    let base = fixture::fence(1)?.item_fence();
    let RuntimeScopeRefV1::Channel { channel_id, .. } = base.runtime_scope else {
        return Err("expected fixture Channel".into());
    };
    let house = HouseId::new(base.runtime_scope.world_id(), HOUSE).ok_or("fixture House")?;
    // Ground mints use an adjacent Channel tile outside this World-global House.
    let position = vec![0, 0, 0, 2, 0, 0, 0, 2, 0, 3];
    sqlx::query("INSERT INTO game_house_tiles VALUES($1::uuid,$2,$3)")
        .bind(uuid(&id(WORLD)))
        .bind(HOUSE)
        .bind(&position)
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants VALUES(session_user,$1::uuid,$2,1)")
        .bind(uuid(&id(WORLD)))
        .bind(HOUSE)
        .execute(&h.pool)
        .await?;
    let assignment = h
        .root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: house.clone(),
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(matches!(
        assignment,
        HouseScopeAssignmentOutcome::Committed(_)
    ));

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let scope_generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let permit = SpellLanePermit::of_fresh_scope(base.runtime_scope).await?;
    for character in [recipient, owner] {
        let first_ordinal = if character == recipient { 1 } else { 2 };
        let step = if recipient == owner { 1 } else { 2 };
        let (fence, temporary) = placement_session(h, base, character).await?;
        let command = |id| -> TestResult<_> {
            Ok(CommandRef::new(
                fence.game_session_id,
                CommandId::new(id).map_err(debug)?,
            ))
        };
        for ordinal in (first_ordinal..=count).step_by(step) {
            let definition = backpack_definition();
            let mut mint = h
                .root
                .freeze_item_mint(
                    &authority,
                    &h.node,
                    ItemMintRequest {
                        cause: ItemMintCause::for_test(
                            house.world_id(),
                            channel_id,
                            scope_generation,
                            u32::try_from(9000 + ordinal)?,
                            1,
                            TypedDefinitionRef {
                                family: "LootTable".into(),
                                production_key: "fixture:house-move-out".into(),
                                revision_ref: "definition-r1".into(),
                            },
                            "fixture:house-move-out".into(),
                            0,
                        ),
                        item: definition.clone(),
                        quantity: 1,
                        ground: GroundPlacement {
                            spatial_position: vec![0, 0, 0, 1, 0, 0, 0, 2, 0, 3],
                            corpse_ref: id(3).to_vec(),
                            map_revision: "map-1".into(),
                            content_revision: "content-1".into(),
                            native_room_placement_context: id(6).to_vec(),
                        },
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                )
                .await
                .map_err(debug)?;
            let ItemMintOutcome::Committed(minted) = h
                .root
                .commit_item_mint(&permit, &authority, &h.node, &mut mint)
                .await
                .map_err(debug)?
            else {
                return Err("fixture item mint did not commit".into());
            };
            let item = minted.item_instance_id;
            let command_id = 10_000 + 2 * u64::try_from(ordinal)?;
            let mut transfer = h
                .root
                .freeze_item_transfer(
                    &authority,
                    &h.node,
                    fence,
                    ItemTransferRequest {
                        weight_generation_digest: PlacementWeights.generation_digest(),
                        command: command(command_id)?,
                        source_item_instance_id: item,
                        destination: ItemTransferDestination::ContainerSlot,
                        item: ItemDefinitionFacts {
                            definition,
                            weight: Some(1),
                            stack: ItemStackClass::NonStackable,
                            container_capacity: Some(20),
                            container_slot_equip_pattern: true,
                        },
                        backpack: None,
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                    &PlacementWeights,
                )
                .await
                .map_err(debug)?;
            let picked_up = h
                .root
                .commit_item_transfer(
                    &permit,
                    &authority,
                    &h.node,
                    fence,
                    &mut transfer,
                    &PlacementWeights,
                )
                .await
                .map_err(debug)?;
            assert!(matches!(picked_up, ItemTransferOutcome::Committed(_)));

            stage_placement_scope(h, fence, Some(&house)).await?;
            let house_fence = CurrentCharacterItemFence {
                runtime_scope: house.runtime_scope()?,
                scope_ownership_generation: scope_generation,
                ..fence
            };
            let request = HouseItemRequest {
                command: command(command_id + 1)?,
                house: house.clone(),
                item_instance_id: item,
                action: HouseItemAction::Place {
                    source: HouseCharacterSource::ContainerSlot,
                    position: position.clone(),
                },
                expected_acl_revision: 1,
                expected_guild_revisions: None,
                backpack: None,
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            };
            let candidate = h
                .root
                .freeze_house_item(&authority, &h.node, house_fence, request)
                .await
                .map_err(|error| format!("House placement preflight: {error:?}"))?;
            let placed = h
                .root
                .commit_house_item(&authority, &h.node, house_fence, &candidate)
                .await
                .map_err(|error| format!("House placement commit: {error:?}"))?;
            assert!(matches!(placed, HouseItemOutcome::Committed(_)));
            stage_placement_scope(h, fence, None).await?;
        }
        if temporary {
            let mut tx = h.pool.begin().await?;
            let character = uuid(&character);
            let session = uuid(fence.game_session_id.as_bytes());
            sqlx::query("DELETE FROM game_durability_admission_character_guards WHERE character_id=$1::uuid")
                .bind(&character).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_durability_admission_account_guards WHERE holder_game_session_id=$1::uuid")
                .bind(&session).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3, current_transport_ref=NULL WHERE game_session_id=$1::uuid")
                .bind(&session).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        if recipient == owner {
            break;
        }
    }
    let proven: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_house_interior_locations l
         JOIN game_item_house_placement_transactions ledger USING (placed_transaction_id,item_instance_id)
         JOIN game_item_house_shape_proofs proof
           ON proof.transaction_id=l.placed_transaction_id AND proof.item_instance_id=l.item_instance_id
         JOIN game_item_house_reclaim_provenance p
           ON (p.item_instance_id,p.world_id,p.house_key)=(l.item_instance_id,l.world_id,l.house_key)
         WHERE l.world_id=$1::uuid AND l.house_key=$2 AND proof.shape=5
           AND p.placement_transaction_id=l.placed_transaction_id
           AND p.written_xact_id=proof.created_xact_id",
    ).bind(uuid(&id(WORLD))).bind(HOUSE).fetch_one(&h.pool).await?;
    assert_eq!(proven, i64::from(count));
    Ok(())
}

fn backpack_definition() -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i2854".into(),
        revision_ref: "definition-r1".into(),
    }
}

struct PlacementWeights;

impl ItemWeightLookup for PlacementWeights {
    fn generation_digest(&self) -> [u8; 32] {
        [0xD1; 32]
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        if definition == &backpack_definition() {
            Ok(1)
        } else {
            Err(ItemWeightRefused::Unknown)
        }
    }
}

async fn placement_session(
    h: &Harness,
    base: CurrentCharacterItemFence,
    character: [u8; 16],
) -> TestResult<(CurrentCharacterItemFence, bool)> {
    let character_text = uuid(&character);
    let existing: Option<(Vec<u8>, i64, i64)> = sqlx::query_as(
        "SELECT uuid_send(game_session_id),current_generation::bigint,character_lease_generation::bigint
         FROM game_durability_reconnect_sessions WHERE character_id=$1::uuid AND session_state IN (1,2)")
        .bind(&character_text).fetch_optional(&h.pool).await?;
    let (session, connection, lease, temporary) = if let Some((session, connection, lease)) =
        existing
    {
        (session, connection, lease, false)
    } else {
        let RuntimeScopeRefV1::Channel { channel_id, .. } = base.runtime_scope else {
            return Err("expected fixture Channel".into());
        };
        let mut tx = h.pool.begin().await?;
        // Install level-one capacity for bootstrap-only recipients, preserving any existing level.
        sqlx::query(
            "INSERT INTO game_character_progression_state(character_id,character_revision,level,
             total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,
             evidence_revision,declaration_revision,policy_revision,reward_revision)
             VALUES($1::uuid,1,1,0,'profile-1','ruleset-1','content-1','simulation-1',
                    'evidence-1','declaration-1','policy-1','reward-1')
             ON CONFLICT (character_id) DO NOTHING",
        )
        .bind(&character_text)
        .execute(&mut *tx)
        .await?;
        // Match the historical Channel session and guard setup in the sale fixture.
        let session: Vec<u8> = sqlx::query_scalar(
            "INSERT INTO game_durability_reconnect_sessions(game_session_id,account_id,character_id,
                world_id,runtime_scope_kind,runtime_scope_world_id,runtime_scope_channel_id,
                control_loss_epoch,original_grace_deadline,predecessor_generation,character_lease_generation,
                scope_ownership_generation,current_generation,current_transport_ref,session_state)
             SELECT game_character_uuid_v7(),account_id,character_id,world_id,1,world_id,$2::uuid,
                    1,999999,1,1,1,1,$3,1 FROM game_character_roots WHERE character_id=$1::uuid
             RETURNING uuid_send(game_session_id)")
            .bind(&character_text).bind(uuid(channel_id.as_bytes())).bind(id(51).as_slice())
            .fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_durability_admission_account_guards
            SELECT account_id,character_id,game_session_id,1,'test',1,'account-current',1,0,'{}'
            FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid",
        )
        .bind(uuid(session.as_slice().try_into()?))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_durability_admission_character_guards
            SELECT character_id,account_id,world_id,true,1,game_session_id,1,'test',1,'character-current',1,0,'{}'
            FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid")
            .bind(uuid(session.as_slice().try_into()?)).execute(&mut *tx).await?;
        tx.commit().await?;
        (session, 1, 1, true)
    };
    Ok((
        CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(character).map_err(debug)?,
            game_session_id: GameSessionId::decode(&session).map_err(debug)?,
            connection_generation: ConnectionGeneration::new(u64::try_from(connection)?)
                .map_err(debug)?,
            character_lease_generation: u64::try_from(lease)?,
            ..base
        },
        temporary,
    ))
}

async fn stage_placement_scope(
    h: &Harness,
    fence: CurrentCharacterItemFence,
    house: Option<&HouseId>,
) -> TestResult {
    let RuntimeScopeRefV1::Channel { channel_id, .. } = fence.runtime_scope else {
        return Err("expected fixture Channel".into());
    };
    let mut tx = h.pool.begin().await?;
    // Supply historical session scope for the placement writer and restore the
    // Channel session before the move-out scenario. Item writes run outside this transaction.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query("UPDATE game_durability_reconnect_sessions
        SET runtime_scope_kind=CASE WHEN $3::text IS NULL THEN 1 ELSE 2 END,
            runtime_scope_channel_id=CASE WHEN $3 IS NULL THEN $2::uuid END,
            runtime_scope_instance_id=CASE WHEN $3 IS NOT NULL THEN game_house_scope_instance_id(world_id,$3) END,
            runtime_scope_house_key=$3,origin_channel_id=CASE WHEN $3 IS NOT NULL THEN $2::uuid END
        WHERE game_session_id=$1::uuid")
        .bind(uuid(fence.game_session_id.as_bytes())).bind(uuid(channel_id.as_bytes()))
        .bind(house.map(HouseId::house_key)).execute(&mut *tx).await?;
    assert_eq!(changed.rows_affected(), 1);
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
