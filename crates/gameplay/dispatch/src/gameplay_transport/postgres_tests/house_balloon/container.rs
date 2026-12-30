//! W18: real named-House cupboards use the existing container observer and item loop.
use super::*;
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;

pub(super) async fn access_scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    cupboard: std::num::NonZeroU32,
    expected: &[u8],
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_wire_envelope, encode_client_command, item_view as item,
        world_map as map,
    };
    use tokio::io::AsyncWriteExt;

    let receipts = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_loop_move_receipts")
            .fetch_one(&h.pool)
            .await
    };
    let before = receipts().await?;
    let before_custody = super::scenario::custody(h).await?;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_flow = async move {
        let mut source = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit => break,
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == map::STATE_DOMAIN_WORLD_MAP_VIEW {
                            source = map::decode_world_map_snapshot(domain.payload)
                                .map_err(debug)?
                                .tiles
                                .into_iter()
                                .flat_map(|tile| tile.items)
                                .find_map(|entry| match (entry.definition, entry.origin) {
                                    (
                                        map::MapDefinition::Item(definition),
                                        map::MapOrigin::Handle(handle),
                                    ) if definition == cupboard => Some(handle),
                                    _ => None,
                                })
                                .or(source);
                        }
                    }
                }
                _ => {}
            }
        }
        let source = source.ok_or("House tile cupboard handle")?;
        revoke_guest(h).await?;
        let payload = item::encode_item_move_intent_for(
            &item::ItemMoveIntent {
                source,
                destination: item::ItemMoveDestination::MainBackpack,
            },
            item::ItemMoveSelection {
                equip_drop: true,
                container_tree: true,
                world_interaction: true,
                manual_sort: false,
            },
        )
        .map_err(debug)?;
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: item::COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &command).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(reply.payload, expected, "House ACL denial wire payload");
                break;
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let server_flow = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(server_flow, client_flow)
    })
    .await?;
    result?;
    assert_eq!(
        receipts().await?,
        before,
        "an ACL refusal writes no move receipt"
    );
    assert_eq!(super::scenario::custody(h).await?, before_custody);
    Ok(())
}

pub(super) async fn revoke_guest(h: &Harness) -> TestResult {
    // Change only the ACL fixture. The move uses production ingress and SQL guards.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let removed = sqlx::query("DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND list_key='guest' AND character_id=encode($3,'hex')::uuid")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(removed.rows_affected(), 1);
    Ok(())
}

pub(super) async fn scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    let started = std::time::Instant::now();
    let actor = admitted.runtime_actor.ok_or("House container actor")?;
    let fence = admitted.item_fence.ok_or("House container fence")?;
    // Historical carried inventory, using the existing fixture seam. Every
    // subsequent House admission/edge change uses the real native loop owner;
    // no contained-MINT receipt or audit event is fabricated for this setup.
    let mut fixture = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixture)
        .await?;
    for number in 80_u8..185 {
        let parent = if number < 85 {
            72
        } else {
            80 + (number - 85) / 20
        };
        let ordinal = if number < 85 {
            i64::from(number - 80) + 1
        } else {
            i64::from((number - 85) % 20) + 1
        };
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i2854','definition-r1',1,1,encode($3,'hex')::uuid)")
            .bind(id(number).as_slice()).bind(id(42).as_slice()).bind(id(201).as_slice()).execute(&mut *fixture).await?;
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($5,'hex')::uuid)")
            .bind(id(number).as_slice()).bind(id(42).as_slice()).bind(id(parent).as_slice()).bind(ordinal).bind(id(202).as_slice()).execute(&mut *fixture).await?;
    }
    fixture.commit().await?;
    let cupboard = ItemKey::Instance(id(71));
    let bag = ItemKey::Instance(id(72));
    let gold = ItemKey::Instance(id(73));
    const FOREIGN_HOUSE: &str = "oteryn:content.house.admiral_s_avenue_2";
    let mut foreign = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *foreign)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_account_guards(account_id) VALUES(encode($1,'hex')::uuid)",
    )
    .bind(id(206).as_slice())
    .execute(&mut *foreign)
    .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Other Container Owner',sex FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid")
        .bind(id(205).as_slice()).bind(id(206).as_slice()).bind(id(101).as_slice()).execute(&mut *foreign).await?;
    foreign.commit().await?;
    sqlx::query(include_str!(
        "../../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(FOREIGN_HOUSE)
    .bind(id(205).as_slice())
    .execute(&h.pool)
    .await?;
    let mut foreign = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *foreign)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i34276','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(id(185).as_slice()).bind(id(42).as_slice()).bind(id(207).as_slice()).execute(&mut *foreign).await?;
    // Deliberately identical coordinates: the named House, not position alone,
    // determines custody even when an attacker supplies the other InstanceId.
    let at: Vec<u8> = POSITION
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(185).as_slice()).bind(id(42).as_slice()).bind(FOREIGN_HOUSE).bind(at).bind(id(208).as_slice()).execute(&mut *foreign).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(185).as_slice()).bind(id(42).as_slice()).bind(FOREIGN_HOUSE).bind(id(205).as_slice()).bind(id(208).as_slice()).execute(&mut *foreign).await?;
    foreign.commit().await?;
    let foreign_box = ItemKey::Instance(id(185));
    assert!(
        !matches!(
            owner
                .observe_container(actor, Some(fence), foreign_box)
                .await,
            Some(ContainerObservation::Container { .. })
        ),
        "same coordinates cannot grant another House's container graph"
    );
    assert_ne!(
        owner
            .move_loop_item(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 99,
                    item_fence: Some(fence)
                },
                LoopMove {
                    item: bag,
                    count: None,
                    target: LoopTarget::Container(foreign_box),
                    slot: None,
                }
            )
            .await,
        LoopMoveResult::Committed,
        "cross-House insertion cannot borrow the current House's ACL or range"
    );
    let observe = |target| owner.observe_container(actor, Some(fence), target);
    let Some(ContainerObservation::Container {
        capacity, entries, ..
    }) = observe(cupboard).await
    else {
        return Err(
            "current empty House cupboard must open through the real container observer".into(),
        );
    };
    assert_eq!(capacity, 8);
    assert!(entries.is_empty());
    let lineage: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(minted_transaction_id) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(73).as_slice()).fetch_one(&h.pool).await?;
    let move_item = |command_id, item, target| {
        owner.move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            LoopMove {
                item,
                count: None,
                target,
                slot: None,
            },
        )
    };
    assert_eq!(
        move_item(100, bag, LoopTarget::Container(cupboard)).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container { entries, .. }) = observe(cupboard).await else {
        return Err("full cupboard remains observable".into());
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, bag);
    assert_eq!(
        move_item(101, bag, LoopTarget::MainBackpack).await,
        LoopMoveResult::Refused(crate::durability::item_loop_move::LoopMoveRefusal::Overweight),
        "pickup must include the full existing106-item subtree's weight"
    );
    // Unload the five populated branches within the same House, allowing the
    // original small bag pickup checks without changing their source identities.
    for number in 80_u8..85 {
        assert_eq!(
            move_item(
                102 + u64::from(number - 80),
                ItemKey::Instance(id(number)),
                LoopTarget::Container(cupboard)
            )
            .await,
            LoopMoveResult::Committed
        );
    }
    assert_eq!(
        move_item(107, gold, LoopTarget::Container(bag)).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container {
        parent, entries, ..
    }) = observe(bag).await
    else {
        return Err("nested House bag must open from its real House graph".into());
    };
    assert_eq!(parent, Some(cupboard));
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, gold);
    assert_eq!(entries[0].count.get(), 10);
    let subjects: Vec<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(reclaim_subject_character_id) FROM game_house_nested_reclaim_provenance ORDER BY item_instance_id")
        .fetch_all(&h.pool).await?;
    assert_eq!(subjects.len(), 107);
    assert!(
        subjects.iter().all(|subject| *subject == id(41)),
        "cupboard owner cannot acquire any item of the guest's inserted tree"
    );
    // Native reentry/reconnect projection must retain a populated cupboard.
    // House nested entries differ from the legacy carried-container table;
    // the source renderer reads the actual root, never a synthetic item.
    let house = crate::durability::house_scope_handoff::HouseId::new(owner.world_id, HOUSE)
        .ok_or("House identity for populated native snapshot")?;
    let mut snapshot_tx = h.pool.begin().await?;
    let snapshot = crate::durability::house_interior::load_house_interior_in_transaction(
        &mut snapshot_tx,
        &house,
        fence.scope_ownership_generation.get(),
        owner.holder,
    )
    .await
    .map_err(|error| format!("populated native House snapshot refused: {error:?}"))?;
    assert!(
        snapshot
            .items
            .iter()
            .any(|item| item.item_instance_id == id(71)),
        "populated cupboard survives the native House projection used on reentry"
    );
    snapshot_tx.rollback().await?;
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        move_item(107, gold, LoopTarget::Container(bag)).await,
        LoopMoveResult::Committed
    );
    let replay_receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        receipts, replay_receipts,
        "same command replays without a second move"
    );
    assert_eq!(
        move_item(108, gold, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        move_item(109, bag, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container { entries, .. }) = observe(cupboard).await else {
        return Err("emptied cupboard remains observable".into());
    };
    assert_eq!(
        entries.len(),
        5,
        "the five other guest branches remain in House custody"
    );
    let after_lineage: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(minted_transaction_id) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(73).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        lineage, after_lineage,
        "container moves never remint their existing contents"
    );
    let remaining_provenance: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_nested_reclaim_provenance")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        remaining_provenance, 105,
        "taking the small subtree out retires only its own House provenance"
    );
    // A populated bag moves as its existing subtree, without new item identities.
    assert_eq!(
        move_item(110, gold, LoopTarget::Container(bag)).await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        move_item(111, bag, LoopTarget::Container(cupboard)).await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        move_item(112, bag, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container { entries, .. }) = observe(bag).await else {
        return Err("populated bag returns to carried custody".into());
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, gold);
    // CONTAINER-MANUAL-SORT-1 (capability 510): a slotted move into the House cupboard places
    // the bag at slot 2 under a container sort receipt that migration 2856 admits for the current
    // House; the same command replays without a second rotation.
    let cupboard_order = || {
        sqlx::query_scalar::<_, Vec<u8>>("SELECT uuid_send(item_instance_id) FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal DESC")
            .bind(id(71).to_vec())
            .fetch_all(&h.pool)
    };
    let branches: Vec<Vec<u8>> = (80_u8..85).rev().map(|n| id(n).to_vec()).collect();
    assert_eq!(cupboard_order().await?, branches);
    let slotted = |command_id| {
        owner.move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            LoopMove {
                item: bag,
                count: None,
                target: LoopTarget::Container(cupboard),
                slot: Some(2),
            },
        )
    };
    assert_eq!(slotted(130).await, LoopMoveResult::Committed);
    let mut placed = branches.clone();
    placed.insert(2, id(72).to_vec());
    assert_eq!(cupboard_order().await?, placed);
    assert_eq!(slotted(130).await, LoopMoveResult::Committed);
    assert_eq!(cupboard_order().await?, placed);
    let sort_receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_container_sort_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        sort_receipts, 1,
        "one House ordinal receipt for the slotted move"
    );
    assert_eq!(
        move_item(131, bag, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    assert_eq!(cupboard_order().await?, branches);
    let mut stale = fence;
    stale.scope_ownership_generation = crate::foundation::ScopeOwnershipGeneration::new(
        fence.scope_ownership_generation.get() + 1,
    )
    .map_err(debug)?;
    assert!(
        !matches!(
            owner.observe_container(actor, Some(stale), cupboard).await,
            Some(ContainerObservation::Container { .. })
        ),
        "stale House generation cannot observe contents"
    );
    assert_ne!(
        owner
            .move_loop_item(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 113,
                    item_fence: Some(stale)
                },
                LoopMove {
                    item: gold,
                    count: None,
                    target: LoopTarget::Container(cupboard),
                    slot: None,
                }
            )
            .await,
        LoopMoveResult::Committed,
        "stale House generation cannot insert contents"
    );
    // Leave through the native transfer owner before the existing disposition
    // runner drains a historical overdue notice (same fixture seam as HOUSE-1b).
    assert_eq!(
        move_item(114, bag, LoopTarget::Container(cupboard)).await,
        LoopMoveResult::Committed
    );
    for number in 80_u8..85 {
        assert_eq!(
            move_item(
                115 + u64::from(number - 80),
                ItemKey::Instance(id(number)),
                LoopTarget::Container(bag)
            )
            .await,
            LoopMoveResult::Committed
        );
    }
    let mut exit = vec![8, 2, 18, u8::try_from(HOUSE.len())?];
    exit.extend_from_slice(HOUSE.as_bytes());
    let exit_context = {
        let runtime = owner.runtime.lock().await;
        let state = runtime
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        (
            owner.movement_cells.scope().generation_digest
                == runtime.content_pin().server_artifact_digest(),
            (state.position.x, state.position.y, state.position.floor),
            (
                state.origin_position.x,
                state.origin_position.y,
                state.origin_position.floor,
            ),
        )
    };
    match owner.transfer_house(admitted, 120, &exit).await {
        Some((Some(_outside), _)) => {}
        outcome => {
            let kind = if outcome.is_none() {
                "uncertain"
            } else {
                "refused"
            };
            return Err(format!("actual House exit {kind}: same_content_generation={}, actor_position={:?}, origin_position={:?}, entrance={:?}",
                exit_context.0,exit_context.1,exit_context.2,
                crate::gameplay_transport::house_query::entrance(HOUSE).map(|p|(p.x,p.y,p.floor))).into());
        }
    }
    sqlx::query("INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at) SELECT world_id,house_key,owner_character_id,ownership_revision,1,floor(extract(epoch FROM clock_timestamp())*1000)::bigint-86400001,floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1 FROM game_house_ownership WHERE house_key=$1")
        .bind(HOUSE).execute(&h.pool).await?;
    for _ in 0..3 {
        owner
            .drain_source_house_dispositions()
            .await
            .map_err(debug)?;
    }
    let delivered: Vec<(Vec<u8>, Vec<u8>)> = sqlx::query_as("SELECT uuid_send(item_instance_id),uuid_send(character_id) FROM game_item_character_inbox_locations WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid) ORDER BY item_instance_id")
        .bind(id(71).as_slice()).bind(id(72).as_slice()).bind(id(73).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        delivered,
        vec![
            (id(71).to_vec(), id(101).to_vec()),
            (id(72).to_vec(), id(101).to_vec())
        ],
        "T135 wraps the cupboard and sends the unbound bag to the seller's depot inbox"
    );
    let wrapped:String=sqlx::query_scalar("SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        wrapped, "oteryn:item.tibia.i23398",
        "T135 cupboard becomes a kit after collecting its contents"
    );
    let retained_parent:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(n.parent_item_instance_id) FROM game_item_nested_entries n JOIN game_item_character_inbox_locations root ON root.item_instance_id=n.parent_item_instance_id WHERE n.item_instance_id=encode($1,'hex')::uuid AND root.character_id=encode($2,'hex')::uuid")
        .bind(id(73).as_slice()).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        retained_parent,
        id(72),
        "same-subject contents retain their exact bag edge through Inbox delivery"
    );
    let counts: Vec<i32> = sqlx::query_scalar(
        "SELECT tree_count FROM game_house_disposition_census ORDER BY item_instance_id",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        counts,
        vec![1, 107],
        "the107-item subtree remains one whole transfer across the old100-item boundary"
    );
    let remaining_provenance: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_nested_reclaim_provenance")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(remaining_provenance, 0);
    eprintln!(
        "W18_PG house_container_open_insert_nested_remove_replay_stale elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}

pub(super) async fn capacity_scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    let started = std::time::Instant::now();
    assert!(
        admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2
        )
    );
    let actor = admitted.runtime_actor.ok_or("House rack actor")?;
    let fence = admitted.item_fence.ok_or("House rack fence")?;
    let rack = ItemKey::Instance(id(71));
    let bag = ItemKey::Instance(id(72));
    let gold = ItemKey::Instance(id(73));
    assert!(
        !matches!(
            owner.observe_container(actor, Some(fence), rack).await,
            Some(ContainerObservation::Container { .. })
        ),
        "legacy observer cannot truncate a25-slot rack to20"
    );
    let Some(ContainerObservation::Container {
        capacity, entries, ..
    }) = owner
        .observe_container_with_house_capacity(actor, Some(fence), rack, true)
        .await
    else {
        return Err("negotiated House rack must open through the native observer".into());
    };
    assert_eq!(capacity, 25);
    assert!(entries.is_empty());
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let request = |item, target| LoopMove {
        item,
        count: None,
        target,
        slot: None,
    };
    assert_ne!(
        owner
            .move_loop_item(
                actor,
                command(200),
                request(bag, LoopTarget::Container(rack))
            )
            .await,
        LoopMoveResult::Committed,
        "legacy writer cannot silently clamp source capacity25"
    );
    let move_item = |command_id, item, target| {
        owner.move_loop_item_with_house_capacity(
            actor,
            command(command_id),
            request(item, target),
            true,
        )
    };
    assert_eq!(
        move_item(201, bag, LoopTarget::Container(rack)).await,
        LoopMoveResult::Committed
    );
    assert_ne!(
        owner
            .move_loop_item(
                actor,
                command(201),
                request(bag, LoopTarget::Container(rack))
            )
            .await,
        LoopMoveResult::Committed,
        "same command cannot replay under a different authenticated capacity mode"
    );
    let attested:(i16,i16)=sqlx::query_as("SELECT a.capacity,p.capacity_limit FROM game_house_container_roots a JOIN game_house_container_loop_proofs p ON p.transaction_id=a.admitted_transaction_id WHERE a.item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        attested,
        (25, 25),
        "SQL retains exact donor capacity and negotiated ceiling"
    );
    assert_eq!(
        move_item(202, gold, LoopTarget::Container(bag)).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container {
        parent, entries, ..
    }) = owner
        .observe_container_with_house_capacity(actor, Some(fence), bag, true)
        .await
    else {
        return Err("nested native rack contents must remain readable".into());
    };
    assert_eq!(parent, Some(rack));
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, gold);
    assert_eq!(
        move_item(202, gold, LoopTarget::Container(bag)).await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        move_item(203, bag, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    let Some(ContainerObservation::Container { entries, .. }) = owner
        .observe_container_with_house_capacity(actor, Some(fence), bag, true)
        .await
    else {
        return Err("rack pickup must preserve the populated bag".into());
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, gold);
    eprintln!(
        "W18_PG House rack native25 legacy20 nested_insert_read_pickup_replay elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}

pub(super) async fn wire_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    cupboard: std::num::NonZeroU32,
    bag: std::num::NonZeroU32,
    fault: Option<crate::gameplay_transport::loop_move::HouseMoveCommitFault>,
    check: MoveCheck,
) -> TestResult {
    use crate::gameplay_transport::loop_move::{HOUSE_MOVE_COMMIT_FAULT, HouseMoveCommitFault};
    use crate::gameplay_transport::{
        connection::{IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_command,
    };
    use oteryn_protocol_oteryn::{
        container_tree as tree, item_view as item, world_map as map, world_spatial as movement,
    };
    use tokio::io::AsyncWriteExt;
    let first_command_id = admitted.continuity.next_command_id;
    let actor = admitted.runtime_actor.ok_or("House container actor")?;
    let fence = admitted.item_fence.ok_or("House container fence")?;
    let stale = check == MoveCheck::StaleSource;
    let receipt_fault = match check {
        MoveCheck::ReceiptReadFailed => Some((
            "ALTER TABLE game_item_loop_move_receipts RENAME TO test_hidden_move_receipts",
            "ALTER TABLE test_hidden_move_receipts RENAME TO game_item_loop_move_receipts",
        )),
        MoveCheck::EquipmentReceiptReadFailed | MoveCheck::GuardParkedReceiptReadFailed => Some((
            "ALTER TABLE game_character_equipment_receipts RENAME TO test_hidden_move_receipts",
            "ALTER TABLE test_hidden_move_receipts RENAME TO game_character_equipment_receipts",
        )),
        _ => None,
    };
    let read_failed = receipt_fault.is_some();
    let commit_rejected = check == MoveCheck::CommitRejected;
    let probe_eof = check == MoveCheck::ProbeBusyEof;
    let guard_parked = check == MoveCheck::GuardParkedReceiptReadFailed;
    let interrupted = matches!(fault, Some(HouseMoveCommitFault::LostResponse | HouseMoveCommitFault::Rollback));
    let recovering = interrupted || read_failed || probe_eof;
    let step_first = fault.is_some() || read_failed || probe_eof;
    let open_id = first_command_id + u64::from(step_first);
    let move_id = open_id + 1;
    if fault.is_none() && !probe_eof {
        assert!(admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::refusal_detail::CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
        ));
    }
    let move_item = |command_id, item, target| async move {
        assert_eq!(
            owner
                .move_loop_item(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id,
                        item_fence: Some(fence),
                    },
                    LoopMove {
                        item: ItemKey::Instance(id(item)),
                        count: None,
                        target: LoopTarget::Container(ItemKey::Instance(id(target))),
                        slot: None,
                    },
                )
                .await,
            LoopMoveResult::Committed,
        );
    };
    if !step_first {
        move_item(90, 73, 71).await;
    }
    if stale {
        move_item(91, 72, 71).await;
    }
    let move_sent = std::cell::Cell::new(None);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let probe = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let server_probe = probe.clone();
    let server = async move {
        let connection = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        if let Some(fault) = fault {
            HOUSE_MOVE_COMMIT_FAULT.scope(fault, connection).await
        } else if guard_parked {
            crate::gameplay_transport::connection::serve::PARK_HOUSE_MOVE_GUARD
                .scope(std::cell::Cell::new(true), connection)
                .await
        } else if probe_eof {
            crate::gameplay_transport::connection::HOUSE_MOVE_PROBE_BUSY
                .scope(server_probe, connection)
                .await
        } else {
            connection.await
        }
    };
    let send = |id, command_type, payload: &[u8]| {
        encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: id,
                command_type,
                payload,
            },
        )
        .map_err(debug)
    };
    let client = async {
        let (mut destination, mut source) = (None, None);
        let mut original_move = None;
        let mut move_reply_seen = false;
        let mut last_applied_server_sequence = 0;
        loop {
            let raw = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            last_applied_server_sequence =
                last_applied_server_sequence.max(envelope.server_sequence());
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                if domain.domain_id == item::STATE_DOMAIN_CHARACTER_INVENTORY {
                    source = item::decode_character_inventory_with_equip_drop(domain.payload, true)
                        .map_err(debug)?
                        .entries
                        .into_iter()
                        .find(|entry| entry.item_definition_ref == bag)
                        .map(|entry| entry.handle);
                } else if domain.domain_id == map::STATE_DOMAIN_WORLD_MAP_VIEW {
                    destination = map::decode_world_map_snapshot(domain.payload)
                        .map_err(debug)?
                        .tiles
                        .into_iter()
                        .flat_map(|tile| tile.items)
                        .find_map(|entry| match entry {
                            map::MapItem {
                                definition: map::MapDefinition::Item(definition),
                                origin: map::MapOrigin::Handle(handle),
                                ..
                            } if definition == cupboard => Some(handle),
                            _ => None,
                        });
                }
            }
        }
        let destination = destination.ok_or("House cupboard handle")?;
        let open = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
            handle: destination,
            replace_view: None,
        })
        .map_err(debug)?;
        if step_first {
            let step = movement::encode_step_intent(movement::StepDirection::East);
            write_frame(
                &mut client,
                &send(
                    first_command_id,
                    movement::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    &step,
                )?,
            )
            .await?;
        } else {
            write_frame(
                &mut client,
                &send(open_id, tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &open)?,
            )
            .await?;
        }
        let selection = item::ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            world_interaction: true,
            manual_sort: true,
        };
        loop {
            let raw = match read_frame(&mut client).await {
                Ok(raw) => raw,
                Err(error)
                    if error.kind() == std::io::ErrorKind::UnexpectedEof
                        && (recovering || commit_rejected)
                        && move_sent.get().is_some() =>
                {
                    break;
                }
                Err(error) => return Err(error.into()),
            };
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            last_applied_server_sequence =
                last_applied_server_sequence.max(envelope.server_sequence());
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.status, CommandStatus::Accepted);
            if step_first && reply.command_id == first_command_id {
                assert_eq!(
                    movement::decode_step_result(reply.payload).map_err(debug)?,
                    movement::StepDisposition::Moved
                );
                move_item(90, 73, 71).await;
                write_frame(
                    &mut client,
                    &send(open_id, tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &open)?,
                )
                .await?;
            } else if reply.command_id == open_id {
                assert_eq!(
                    tree::decode_container_view_result(reply.payload).map_err(debug)?,
                    tree::ContainerViewOutcome::Opened
                );
                let intent = if stale {
                    let gold = loop {
                        let raw = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&raw)?;
                        if envelope.message_type() == MessageType::StateDelta {
                            let delta = decode_state_delta(envelope.payload())?;
                            if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                                let views =
                                    tree::decode_container_views(delta.payload).map_err(debug)?;
                                break views
                                    .views
                                    .first()
                                    .and_then(|view| {
                                        view.entries.iter().find(|entry| entry.count.get() == 10)
                                    })
                                    .ok_or("gold in the open cupboard")?
                                    .handle;
                            }
                        }
                    };
                    // Change custody through the same writer while the stream's original view is open.
                    move_item(92, 73, 72).await;
                    item::ItemMoveIntent {
                        source: gold,
                        destination: item::ItemMoveDestination::MainBackpack,
                    }
                } else {
                    item::ItemMoveIntent {
                        source: source.ok_or("carried bag handle")?,
                        destination: item::ItemMoveDestination::Container(destination, Some(1)),
                    }
                };
                let payload =
                    item::encode_item_move_intent_for(&intent, selection).map_err(debug)?;
                if let Some((hide, _)) = receipt_fault {
                    sqlx::query(hide).execute(&h.pool).await?;
                }
                if commit_rejected {
                    // The move checks its constraints before placing the item at the slot.
                    // Defer this fault from the later sort receipt so it fires at COMMIT.
                    sqlx::raw_sql(
                        "CREATE SEQUENCE test_house_move_commit_hits;
                         CREATE FUNCTION test_reject_house_move_commit() RETURNS trigger LANGUAGE plpgsql AS
                         $$ BEGIN
                             PERFORM nextval('test_house_move_commit_hits');
                             RAISE EXCEPTION 'test House move rollback' USING ERRCODE = '23514';
                         END $$;
                         CREATE CONSTRAINT TRIGGER test_reject_house_move_commit
                         AFTER INSERT ON game_item_container_sort_receipts DEFERRABLE INITIALLY DEFERRED
                         FOR EACH ROW EXECUTE FUNCTION test_reject_house_move_commit();
                         CREATE FUNCTION test_defer_house_move_commit() RETURNS trigger LANGUAGE plpgsql AS
                         $$ BEGIN
                             SET CONSTRAINTS test_reject_house_move_commit DEFERRED;
                             RETURN NEW;
                         END $$;
                         CREATE TRIGGER test_defer_house_move_commit
                         BEFORE INSERT ON game_item_container_sort_receipts
                         FOR EACH ROW EXECUTE FUNCTION test_defer_house_move_commit()",
                    )
                    .execute(&h.pool)
                    .await?;
                }
                move_sent.set(Some(tokio::time::Instant::now()));
                write_frame(
                    &mut client,
                    &send(move_id, item::COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?,
                )
                .await?;
                original_move = Some(payload);
                if probe_eof {
                    probe.0.notified().await;
                    client.shutdown().await?;
                    probe.1.notify_one();
                }
            } else {
                assert_eq!(reply.command_id, move_id);
                assert!(!recovering, "the interrupted Move must await recovery");
                move_reply_seen = true;
                let (base, detail) =
                    oteryn_protocol_oteryn::refusal_detail::split_item_move_refusal_detail(reply.payload)
                        .map_err(debug)?;
                let expected = if stale {
                    item::ItemMoveOutcome::Stale
                } else if commit_rejected {
                    item::ItemMoveOutcome::Rejected
                } else {
                    item::ItemMoveOutcome::Moved
                };
                assert_eq!(
                    item::decode_item_move_result_for(base, selection).map_err(debug)?,
                    expected
                );
                if expected == item::ItemMoveOutcome::Moved {
                    assert_eq!(reply.payload, [8, 1]);
                    assert_eq!(detail, None);
                }
                break;
            }
        }
        if commit_rejected {
            assert!(move_reply_seen, "a confirmed rollback must sequence a move rejection");
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((original_move, last_applied_server_sequence))
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
        tokio::join!(server, client)
    })
    .await?;
    if let Some((_, restore)) = receipt_fault {
        sqlx::query(restore).execute(&h.pool).await?;
    }
    let (original_move, last_applied_server_sequence) = result?;
    let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current) =
        end
    else {
        return Err(format!("House move connection ended with {end:?}").into());
    };
    let sent = move_sent.get().ok_or("move was sent")?;
    // A pending Move disconnects before its reply and gameplay idle stamp are committed.
    assert_eq!(
        current
            .continuity
            .gameplay_idle
            .last_activity()
            .is_some_and(|activity| activity >= sent),
        !recovering
    );
    if check == MoveCheck::EquipmentReceiptReadFailed {
        use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, UseReceipt};
        let pending = owner
            .states
            .command_ingress
            .pending_use_receipt(current.game_session_id, current.item_fence);
        assert!(matches!(
            pending,
            Some(Some((reference, wire, UseReceipt::ItemMutation(receipt))))
                if reference.command_id().get() == move_id
                    && Some(wire.as_slice()) == original_move.as_deref()
                    && matches!(receipt.as_ref(), ItemMutationReceipt::Move)
        ));
        assert_eq!(current.continuity.next_command_id, move_id);
    } else if recovering {
        use super::super::item_mutation_receipt::resume_replay_move;
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::connection::ControlLossResult;
        let reference = CommandRef::new(
            current.game_session_id,
            CommandId::new(move_id).map_err(debug)?,
        );
        assert!(owner.quest_catalogue.is_some());
        assert_eq!(current.continuity.next_command_id, move_id);
        super::super::maintain_ready(owner.root).await?;
        assert_eq!(
            owner
                .lose_control_for_cause(current, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        assert!(
            owner
                .runtime
                .lock()
                .await
                .house_player_control_facts(actor, current.game_session_id)
                .map_err(debug)?
                .control_loss
                .is_some()
        );
        assert!(
            owner
                .read_house_resume(actor, current.game_session_id)
                .await
                .map_err(debug)?,
            "the native resident must be on a valid House resume tile"
        );
        let original_move = original_move.ok_or("original House Move payload")?;
        use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, UseReceipt};
        if guard_parked {
            assert!(matches!(
                owner.states.command_ingress.pending_use_receipt(current.game_session_id, current.item_fence),
                None | Some(None)
            ), "the wake probe must fail before the original is bound to a writer");
        } else {
            assert!(matches!(
            owner.states.command_ingress.pending_use_receipt(current.game_session_id, current.item_fence),
            Some(Some((pending, wire, UseReceipt::ItemMutation(receipt))))
                if pending == reference && wire == original_move
                    && if probe_eof {
                        matches!(receipt.as_ref(), ItemMutationReceipt::UnissuedMove)
                    } else {
                        matches!(receipt.as_ref(), ItemMutationReceipt::HouseMove(_))
                    }
        ));
        }
        if fault == Some(HouseMoveCommitFault::LostResponse) {
            super::super::item_mutation_receipt::fail_recovery_read(owner, &current, reference)
                .await?;
        }
        let (recovered, reply) = if check == MoveCheck::Revoked {
            revoke_guest(h).await?;
            recover_revoked_move(
                owner,
                current,
                reference,
                &original_move,
                last_applied_server_sequence,
            )
            .await?
        } else {
            resume_replay_move(
                owner,
                current,
                reference,
                &original_move,
                last_applied_server_sequence,
            )
            .await?
        };
        assert_eq!(recovered.continuity.next_command_id, move_id + 1);
        let expected = if fault == Some(HouseMoveCommitFault::LostResponse) {
            item::ItemMoveOutcome::Moved
        } else {
            item::ItemMoveOutcome::Rejected
        };
        use oteryn_protocol_oteryn::refusal_detail::{
            CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_item_move_refusal_detail,
        };
        let (base, detail) = split_item_move_refusal_detail(&reply).map_err(debug)?;
        assert_eq!(item::decode_item_move_result(base).map_err(debug)?, expected);
        assert_eq!(
            detail,
            (expected == item::ItemMoveOutcome::Rejected
                && !guard_parked
                && admitted.continuity.selected_capabilities.contains(CAPABILITY_REFUSAL_DETAIL_V1))
                .then_some(RefusalDetail::NotPossible)
        );
        eprintln!("NAMED_HOUSE_MOVE_RECEIPT_PG {check:?} {fault:?}: {expected:?}");
    }
    if stale {
        let parent: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(73).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(parent, id(72));
        return Ok(());
    }
    if commit_rejected {
        assert_eq!(current.continuity.next_command_id, move_id + 1);
        let (hits, fired): (i64, bool) =
            sqlx::query_as("SELECT last_value, is_called FROM test_house_move_commit_hits")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!((hits, fired), (1, true));
    }
    let rolled_back =
        read_failed || commit_rejected || probe_eof || fault == Some(HouseMoveCommitFault::Rollback);
    let order: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal DESC",
    )
    .bind(id(71).as_slice())
    .fetch_all(&h.pool)
    .await?;
    let expected_order = if rolled_back {
        vec![id(73).to_vec()]
    } else {
        vec![id(73).to_vec(), id(72).to_vec()]
    };
    assert_eq!(order, expected_order);
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_container_sort_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, i64::from(!rolled_back));
    Ok(())
}

async fn recover_revoked_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut lost: AdmittedSession,
    reference: crate::foundation::CommandRef,
    original_wire: &[u8],
    last_applied_server_sequence: u64,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    use crate::durability::{
        command_replay::ReceiptKey, consume_transform::HouseReceiptContext,
        item_loop_move::LoopMoveReplay,
    };
    use crate::foundation::{AuthenticatedTransportRefV1, CommandId, CommandRef, GameSessionId};
    use crate::gameplay_transport::{
        connection::{ConnectionIdentifiers, admit_frame},
        session_ingress::{CommandAction, SessionCommandStream},
    };
    use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
    use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};

    struct Replacement(AuthenticatedTransportRefV1);
    impl ConnectionIdentifiers for Replacement {
        fn game_session_id(&self) -> Option<GameSessionId> {
            None
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            Some(self.0)
        }
    }

    super::super::maintain_ready(owner.root).await?;
    let token = RecoverySource::token(71)?;
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?);
    let resume = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence,
        schema_revision: 1,
        client_build_id: "house-move-receipt",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    // Revocation prevents live placement. The authenticated resume must still bank Moved.
    assert!(matches!(
        admit_frame(&mut server, &resume, owner, &transport).await,
        Err(ConnectionEnd::ResumeUnavailable)
    ));
    let ingress = &owner.states.command_ingress;
    assert!(
        !ingress.pending_reconciliation(reference),
        "the receipt must settle before live placement"
    );
    ingress
        .recover_trade_continuity(&mut lost)
        .ok_or("recovered continuity")?;
    let mut stream = SessionCommandStream::open(Some(ingress), &lost).ok_or("open command bank")?;
    let replay = stream.begin(
        reference.command_id().get(),
        lost.continuity.connection_generation,
        lost.continuity.server_sequence,
        false,
    );
    let Ok(CommandAction::Replay(frame, _)) = replay else {
        return Err("the bank must replay the committed House move".into());
    };
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    let result = decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.status, CommandStatus::DuplicateReplay);

    let fence = lost.item_fence.ok_or("lost fence")?;
    let actor = lost.runtime_actor.ok_or("lost actor")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        HouseReceiptContext::from_native_owner(&runtime, actor, lost.game_session_id, fence)?
    };
    let key = ReceiptKey {
        command: reference,
        command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload: original_wire,
    };
    let moved = owner
        .root
        .read_house_item_loop_move_receipt(owner.character, owner.holder, &context, key)
        .await
        .map_err(debug)?;
    assert_eq!(moved, LoopMoveReplay::Moved);
    let mut changed_wire = original_wire.to_vec();
    changed_wire.push(0);
    let legacy = CommandRef::new(lost.game_session_id, CommandId::new(90).map_err(debug)?);
    for (command, wire) in [
        (reference, changed_wire.as_slice()),
        (legacy, original_wire),
    ] {
        let replay = owner
            .root
            .read_house_item_loop_move_receipt(
                owner.character,
                owner.holder,
                &context,
                ReceiptKey {
                    command,
                    payload: wire,
                    ..key
                },
            )
            .await
            .map_err(debug)?;
        assert_eq!(replay, LoopMoveReplay::Conflicting);
    }

    assert!(matches!(
        owner.root.read_house_item_loop_move_receipt(
            owner.character,
            owner.holder,
            &context,
            ReceiptKey {
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                ..key
            },
        ).await,
        Err(crate::durability::DurabilityError::CommitRejected)
    ));
    let mut different_fence = fence;
    different_fence.connection_generation =
        crate::foundation::ConnectionGeneration::new(fence.connection_generation.get() + 1)
            .map_err(debug)?;
    let different_context = {
        let runtime = owner.runtime.lock().await;
        HouseReceiptContext::from_native_owner(
            &runtime,
            actor,
            lost.game_session_id,
            different_fence,
        )?
    };
    assert!(matches!(
        owner
            .root
            .read_house_item_loop_move_receipt(
                owner.character,
                owner.holder,
                &different_context,
                key,
            )
            .await,
        Err(crate::durability::DurabilityError::CommitRejected)
    ));
    Ok((lost, result.payload.to_vec()))
}
