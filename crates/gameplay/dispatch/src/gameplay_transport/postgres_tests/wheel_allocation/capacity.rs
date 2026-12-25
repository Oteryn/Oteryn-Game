//! Actual incoming TRANSFER admission and commit share the current Wheel capacity reader.
use super::*;
use crate::durability::item_transfer::{
    ItemTransferDestination, ItemTransferError, ItemTransferOutcome, ItemTransferRefusal,
    ItemTransferRequest,
};
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};

pub(super) async fn incoming_transfer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    gate: &SpellPremiumCoordinator,
    free: &SpellPremiumCoordinator,
) -> TestResult {
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|_| "current transfer fence")?.ok_or("transfer fence")?.item_fence();
    let native = owner.active_generation.and_then(|generation| generation.native_gameplay())
        .ok_or("native capacity content")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key| -> TestResult<_> {
        crate::gameplay_transport::item_look::typed_definition(
            index,
            index.definition_ref("Item", key, "definition-r1").ok_or("item reference")?,
        ).ok_or_else(|| "item definition".into())
    };
    let bag = generation_item_facts(native, &definition("oteryn:item.tibia.i2854")?).map_err(debug)?;
    let spear = generation_item_facts(native, &definition("oteryn:item.tibia.i3277")?).map_err(debug)?;
    let coin = generation_item_facts(native, &definition("oteryn:item.tibia.i3031")?).map_err(debug)?;
    let base = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(60, "sorcerer")
        .map_err(debug)?;
    let bag_weight = u64::from(bag.weight.ok_or("bag weight")?);
    let spear_weight = u64::from(spear.weight.ok_or("spear weight")?);
    let quantity = u32::try_from((base - bag_weight) / spear_weight)?;
    assert!((1..100).contains(&quantity));
    let carried = bag_weight + u64::from(quantity) * spear_weight;
    // Sorcerer core slot15 grants 2oz per point; the level60 budget is exactly ten points.
    let bonus = 10 * 2 * 100;
    assert!(carried <= base && carried + spear_weight > base);
    assert!(carried + spear_weight + u64::from(coin.weight.ok_or("coin weight")?) <= base + bonus);

    // Retain the existing promotion fixture's backpack, and bind its historical content
    // revision to this test's actual activated generation. Only the initial custody is seeded;
    // every capacity decision and accepted transfer below runs the production writer.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("UPDATE game_item_instances SET definition_revision_ref=$2 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(210).as_slice()).bind(&bag.definition.revision_ref).execute(&mut *tx).await?;
    let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
    assert_eq!(entries, 0, "the promotion consumed its exact coin payment");
    for (seed, facts, count) in [(220, &spear, quantity), (223, &spear, 1), (226, &coin, 1)] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                seed, &facts.definition.production_key, &facts.definition.revision_ref, count,
            ),
        )).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(fence.character_id.as_bytes().as_slice()).bind(id(210).as_slice())
        .bind(id(220).as_slice()).bind(owner.world_id.as_bytes().as_slice()).bind(id(222).as_slice())
        .execute(&mut *tx).await?;
    for seed in [223, 226] {
        sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric(20,0),$5,$6,'map-1','content-1',$7)")
            .bind(id(seed).as_slice()).bind(owner.world_id.as_bytes().as_slice())
            .bind(owner.channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string())
            .bind(crate::durability::map_item_mint_audit::map_item_spatial_position(1, 1, -7))
            .bind(id(3).as_slice()).bind([1_u8].as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool).await?;
    let paid_weights = NativeItemWeights(native).with_wheel(Some(gate));
    let free_weights = NativeItemWeights(native).with_wheel(Some(free));
    let session = admitted.game_session_id;
    let request = |seed, command, item| -> TestResult<_> {
        Ok(ItemTransferRequest {
            weight_generation_digest: native.source_digest(),
            command: crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(command).map_err(debug)?,
            ),
            source_item_instance_id: id(seed),
            destination: ItemTransferDestination::MainBackpack,
            item,
            backpack: Some(bag.clone()),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
        })
    };
    let incoming = request(223, 900, spear.clone())?;
    assert!(matches!(h.root.freeze_item_transfer(owner.character, owner.holder, fence, incoming.clone(), &paid_weights).await,
        Err(ItemTransferError::Refused(ItemTransferRefusal::Overweight))));
    let mut points = [0; 36];
    points[14] = 10;
    let save = wire::encode_wheel_request(&wire::WheelAllocationRequest {
        action: 1, occurrence: id(188), expected_revision: 0, points, vessels: None,
    }).map_err(debug)?;
    assert_eq!(send(owner, admitted, &save).await?, reply(false, 1, points)?);
    let mut frozen = h.root.freeze_item_transfer(owner.character, owner.holder, fence, incoming, &paid_weights)
        .await.map_err(debug)?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("capacity transfer lane")?;
    assert!(matches!(h.root.commit_item_transfer(&permit, owner.character, owner.holder, fence, &mut frozen, &free_weights).await,
        Err(ItemTransferError::Refused(ItemTransferRefusal::Overweight))),
        "losing Premium between freeze and commit removes the capacity bonus");
    assert!(matches!(h.root.commit_item_transfer(&permit, owner.character, owner.holder, fence, &mut frozen, &paid_weights).await.map_err(debug)?,
        ItemTransferOutcome::Committed(_)));
    assert!(matches!(h.root.commit_item_transfer(&permit, owner.character, owner.holder, fence, &mut frozen, &free_weights).await.map_err(debug)?,
        ItemTransferOutcome::AlreadyCommitted(_)), "receipt replay retains its completed result after Premium loss");
    let next = request(226, 901, coin)?;
    assert!(matches!(h.root.freeze_item_transfer(owner.character, owner.holder, fence, next.clone(), &free_weights).await,
        Err(ItemTransferError::Refused(ItemTransferRefusal::Overweight))));
    let mut frozen = h.root.freeze_item_transfer(owner.character, owner.holder, fence, next, &paid_weights)
        .await.map_err(debug)?;
    assert!(matches!(h.root.commit_item_transfer(&permit, owner.character, owner.holder, fence, &mut frozen, &paid_weights).await.map_err(debug)?,
        ItemTransferOutcome::Committed(_)));
    let stored_quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(220).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(stored_quantity, i64::from(quantity + 1), "exactly one spear was merged");
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_transfer_receipts WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 2);
    Ok(())
}

#[test]
fn wheel_capacity_grant_applies_on_admission() -> TestResult {
    run_wheel_case(Some(WheelExtensionCase::CapacityPublication { on_admission: true }))
}

#[test]
fn wheel_commit_publishes_updated_capacity() -> TestResult {
    run_wheel_case(Some(WheelExtensionCase::CapacityPublication { on_admission: false }))
}

#[test]
fn promotion_commit_publishes_updated_capacity() -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            super::super::promotion_npc_fixtures::run_capacity_promotion_scenario()
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "promotion capacity PostgreSQL thread panicked")??;
    Ok(())
}

pub(super) async fn publication<'a>(
    owner: &mut ComposedFreshAdmission<'a, '_, '_>,
    mut admitted: AdmittedSession,
    cold_gate: &'a SpellPremiumCoordinator,
    on_admission: bool,
) -> TestResult {
    use super::super::capacity_publication;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    use std::time::Duration;

    // The Sorcerer gets 2 oz per point in slots 10 and 15. The other 450
    // points in this connected build give health, mana and mitigation.
    let mut points = [0; 36];
    for (slot, points_spent) in [(1, 125), (2, 150), (3, 100), (9, 75), (10, 75), (15, 50)] {
        points[slot - 1] = points_spent;
    }
    let save = wire::encode_wheel_request(&wire::WheelAllocationRequest {
        action: 1,
        occurrence: id(189),
        expected_revision: 0,
        points,
        vessels: None,
    })
    .map_err(debug)?;
    let selected = capacity_publication::select(wire::CAPABILITY_WHEEL_ALLOCATION_V1)?;
    admitted.continuity.selected_capabilities = selected;
    let base = owner
        .observe_inventory_capacity(admitted)
        .await
        .ok_or("unallocated capacity")?;
    assert_eq!(
        u64::from(base.capacity),
        oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(2000, "sorcerer")
            .map_err(debug)?
    );
    assert!(
        base.free < base.capacity,
        "the character carries a backpack"
    );
    let expected = InventoryCapacity {
        capacity: base.capacity + 25_000,
        free: base.free + 25_000,
    };
    if on_admission {
        // Commit before the first connection publication, then use a fresh
        // Premium coordinator that has yet to read the durable delivery latch.
        let result = owner
            .wheel_allocation_command(admitted, wire::COMMAND_TYPE_WHEEL_ALLOCATION, &save)
            .await;
        assert!(matches!(
            result,
            crate::gameplay_transport::wheel_allocation::WheelAllocationReply::Payload(payload)
                if payload == reply(false, 1, points)?.1
        ));
        owner.premium_coordinator = Some(cold_gate);
        // Admission can defer its volatile Wheel projection while the durable
        // allocation is current. Vitals then has no reason to read Premium.
        owner
            .states
            .wheel_sessions
            .lock()
            .map_err(|_| "Wheel cache")?
            .insert(admitted.game_session_id, None);
    }
    let (mut server, mut client) = tokio::io::duplex(256 * 1024);
    let command_id = admitted.continuity.next_command_id;
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async move {
        let mut committed = None;
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client))
                .await
                .map_err(|_| {
                    format!(
                        "capacity frame missing (Wheel commit acknowledged: {:?})",
                        committed
                    )
                })??;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(
                    (result.status, result.payload.to_vec()),
                    reply(false, 1, points)?
                );
                committed = Some(envelope.server_sequence());
            }
            let Some(received) = capacity_publication::capacity(envelope, selected)? else {
                continue;
            };
            if let Some(sequence) = committed {
                assert_eq!(envelope.server_sequence(), sequence + 1);
            }
            if on_admission || committed.is_some() {
                assert_eq!(received, expected);
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            assert_eq!(received, base, "first capacity before the Wheel save");
            let command = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: wire::COMMAND_TYPE_WHEEL_ALLOCATION,
                    payload: &save,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &command).await?;
        }
    };
    let (end, result) = tokio::join!(serving, driving);
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}
