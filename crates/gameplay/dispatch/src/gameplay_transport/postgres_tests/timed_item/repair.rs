use super::*;
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

async fn place_aldo(
    deps: &Dependencies,
) -> TestResult<EntityRef> {
    let mut runtime = deps.runtime.lock().await;
    let position = runtime
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    runtime
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: "oteryn:npc.aldo".into(),
                    placements: vec![NpcPlacement {
                        floor: -i8::try_from(position.floor)?,
                        x: u16::try_from(position.x + 1)?,
                        y: u16::try_from(position.y)?,
                        direction: MovementFacing::South,
                    }],
                }],
            },
            |_| true,
            true,
        )
        .map_err(debug)?;
    let placed = runtime.visible_entities().npcs[0];
    Ok(EntityRef {
        identity: placed.actor.placement_identity(),
        generation: placed.generation,
    })
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    deps: &Dependencies,
    admitted: AdmittedSession,
) -> TestResult<(EntityRef, AdmittedSession)> {
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let npc = place_aldo(deps).await?;
    let command = admitted.continuity.next_command_id;
    let intent = TimedItemIntent {
        action: TimedAction::Repair,
        target: live_item_handle(owner, &admitted, id(80)).await?,
        expected_revision: 0,
        npc: Some(npc),
    };
    let payload = intent_bytes(intent)?;
    // Failure after fee execution must roll back the entire physical transaction.
    sqlx::raw_sql("CREATE FUNCTION timed_test_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.cause=8 THEN RAISE EXCEPTION 'test repair commit failure' USING ERRCODE='23514'; END IF; RETURN NULL; END $$; CREATE CONSTRAINT TRIGGER timed_test_fail AFTER INSERT ON game_item_timed_state_writes DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION timed_test_fail();").execute(&h.pool).await?;
    let (failed, admitted) = exchange(owner, admitted, &[(command, payload.clone())]).await?;
    assert!(failed.is_empty());
    let coins: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(110).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(coins, 2, "unknown repair rolled its fee back");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    sqlx::raw_sql("DROP TRIGGER timed_test_fail ON game_item_timed_state_writes; DROP FUNCTION timed_test_fail();").execute(&h.pool).await?;
    assert!(
        owner.recover_pending_use_receipt(&admitted).await.is_some(),
        "the rolled-back repair must be reconciled before a fresh retry"
    );
    let mut admitted = admitted;
    owner
        .states
        .command_ingress
        .recover_trade_continuity(&mut admitted)
        .ok_or("rolled-back repair continuity")?;
    let retry = admitted.continuity.next_command_id;
    let retry_intent = TimedItemIntent {
        target: live_item_handle(owner, &admitted, id(80)).await?,
        ..intent
    };
    let retry_payload = intent_bytes(retry_intent)?;
    let (repaired, admitted) = exchange(owner, admitted, &[(retry, retry_payload.clone())]).await?;
    assert_eq!(repaired.len(), 1);
    let result = result_value(&repaired[0])?;
    assert_eq!(result.disposition, TimedDisposition::Ok);
    assert_eq!(result.fee_gold, 10_000);
    assert_eq!(result.remaining_ms, Some(14_400_000));
    assert_eq!(result.revision, 1);
    let row:(String,i64,String)=sqlx::query_as("SELECT definition_production_key,quantity,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(80).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(row.0, "oteryn:item.tibia.i6529");
    assert_eq!(row.1, 1);
    let current = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current")?;
    assert_eq!(
        current.expected_character_revision.get(),
        1,
        "item-only fee never advances CharacterRevision"
    );
    let (replay, admitted) = exchange(owner, admitted, &[(retry, retry_payload)]).await?;
    assert_eq!(replay, repaired);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns")
            .fetch_one(&h.pool)
            .await?,
        1,
        "repair replay never charges twice"
    );
    let coins: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(110).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(coins, 1);
    let envelope:Vec<u8>=sqlx::query_scalar("SELECT envelope FROM game_item_audit_outbox WHERE transaction_id=(SELECT transaction_id FROM game_item_fee_burns)").fetch_one(&h.pool).await?;
    let (_, fee) = crate::durability::item_fee_burn_audit::decode_fee_burn_envelope(&envelope)
        .map_err(debug)?;
    assert!(matches!(
        fee.cause.and_then(|c| c.cause),
        Some(crate::durability::item_fee_burn_audit::FeeBurnCauseV1::NpcRepair(_))
    ));
    Ok((npc, admitted))
}

#[test]
fn aldo_repair_lost_ack_recovers_on_real_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("aldo-repair-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                use crate::foundation::{CommandId, CommandRef};
                use crate::gameplay_transport::session_ingress::{TimedReply, UseReceipt};

                let h = Harness::create_with_admission_seed(
                    admin,
                    "aldo_repair_lost_ack",
                    true,
                    false,
                )
                .await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let recovery = super::super::house_transfer_fixtures::RecoverySource::start(&h)
                    .await?;
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) =
                    crate::content::native_gameplay::test_support::activated_with_loot_tables(
                        world, None,
                    );
                let active = controller.active().ok_or("active")?;
                let native = active.native_gameplay().ok_or("native")?;
                let index = native.item_index().ok_or("index")?;
                let channel_pin = ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(),
                    pin.frame_binding().digest(),
                    pin.qualified_room().map_revision_digest(),
                    (2, 0, 7),
                );
                let deps = Dependencies::with_content(
                    channel_pin,
                    crate::content::qualify_native_entry_room(world).map_err(debug)?,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                deps.runtime
                    .lock()
                    .await
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &recovery.evidence;
                owner.active_generation = Some(active);
                deps.initialize(&owner).await;
                let session = deps.admitted.game_session_id;
                let (current, _) = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    h.root.clone(),
                )
                .current_session_at(session)
                .await?;
                deps.runtime
                    .lock()
                    .await
                    .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                    .map_err(debug)?;
                let fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|_| "fence")?
                    .ok_or("current")?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                for (seed, key, quantity) in [
                    (70, "oteryn:item.tibia.i2854", 1_i64),
                    (80, "oteryn:item.tibia.i6530", 1),
                    (110, "oteryn:item.tibia.i3043", 2),
                ] {
                    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$5,1,encode($6,'hex')::uuid)")
                        .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key)
                        .bind(index.revision(key).ok_or("item revision")?).bind(quantity)
                        .bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
                }
                sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                    .bind(id(41).as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
                    .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice())
                    .bind(id(72).as_slice()).execute(&mut *tx).await?;
                for (seed, ordinal) in [(80, 1_i64), (110, 2)] {
                    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,encode($6,'hex')::uuid)")
                        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice())
                        .bind(id(42).as_slice()).bind(ordinal.to_string())
                        .bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
                }
                tx.commit().await?;
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(active.identity().server_artifact_digest().as_slice())
                    .bind(active.identity().client_artifact_digest().as_slice())
                    .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;

                let selected = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[4, 6, CAPABILITY_TIMED_ITEM_V1],
                )
                .ok_or("selection")?;
                let admitted = AdmittedSession {
                    item_fence: Some(fence.item_fence()),
                    first_entry: FirstEntryOutcome::Positioned,
                    continuity: SessionContinuity {
                        selected_capabilities: selected,
                        ..SessionContinuity::FRESH
                    },
                    ..deps.admitted
                };
                let aldo = place_aldo(&deps).await?;
                let inventory = owner
                    .observe_character_inventory(deps.actor, admitted.game_session_id)
                    .await
                    .ok_or("repair inventory")?;
                let boots = inventory
                    .entries
                    .iter()
                    .position(|entry| entry.key == ItemKey::Instance(id(80)))
                    .ok_or("worn boots")?;
                let intent = TimedItemIntent {
                    action: TimedAction::Repair,
                    target: ItemHandle::new((boots + 2).try_into()?).ok_or("worn handle")?,
                    expected_revision: 0,
                    npc: Some(aldo),
                };
                let payload = intent_bytes(intent)?;
                let last_sequence = admitted.continuity.server_sequence;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let frame = oteryn_protocol_oteryn::encode_client_command(
                    admitted.continuity.connection_generation,
                    &oteryn_protocol_oteryn::ClientCommandValue {
                        command_id: 1,
                        command_type: COMMAND_TYPE_TIMED_ITEM_INTENT,
                        payload: &payload,
                    },
                )?;
                client
                    .write_all(&u32::try_from(frame.len())?.to_be_bytes())
                    .await?;
                client.write_all(&frame).await?;
                client.shutdown().await?;
                let end = crate::gameplay_transport::timed_item::TIMED_ITEM_LOST_ACK
                    .scope(
                        (),
                        serve_admitted(
                            &mut server,
                            admitted,
                            &WireOwner(&owner),
                            IDLE_LIVENESS,
                        ),
                    )
                    .await;
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err(format!("lost repair acknowledgement ended with {end:?}").into());
                };
                drop(server);
                let mut replies = Vec::new();
                client.read_to_end(&mut replies).await?;
                assert!(
                    command_results(&replies)?
                        .iter()
                        .all(|(command_id, _, _)| *command_id != 1),
                    "the positioned first stream must contain no terminal result for repair command 1"
                );

                let reference =
                    CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
                let ingress = &owner.states.command_ingress;
                assert!(ingress.pending_reconciliation(reference));
                let (pending, original, receipt) = ingress
                    .pending_use_receipt(lost.game_session_id, lost.item_fence)
                    .flatten()
                    .ok_or("repair receipt")?;
                assert_eq!(pending, reference);
                assert_eq!(original, payload);
                assert!(matches!(
                    receipt,
                    UseReceipt::TimedItem {
                        reply: TimedReply::Standalone,
                        ..
                    }
                ));
                owner.root.await_ready().await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let (resumed, replay) =
                    super::super::item_mutation_receipt::resume_replay_command(
                        &owner,
                        lost,
                        reference,
                        COMMAND_TYPE_TIMED_ITEM_INTENT,
                        &payload,
                        last_sequence,
                    )
                    .await?;
                let result = result_value(&replay)?;
                assert_eq!(result.disposition, TimedDisposition::Ok);
                assert_eq!(result.fee_gold, 10_000);
                assert_eq!(result.remaining_ms, Some(14_400_000));
                assert_eq!(result.revision, 1);
                assert_eq!(
                    sqlx::query_as::<_, (String, i64)>("SELECT definition_production_key,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(id(80).as_slice()).fetch_one(&h.pool).await?,
                    ("oteryn:item.tibia.i6529".into(), 1)
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(id(80).as_slice()).fetch_one(&h.pool).await?,
                    1
                );
                assert_eq!(
                    sqlx::query_as::<_, (i64, i64)>("SELECT count(*),sum(fee_gold_units)::bigint FROM game_item_fee_burns")
                        .fetch_one(&h.pool).await?,
                    (1, 10_000)
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(id(110).as_slice()).fetch_one(&h.pool).await?,
                    1,
                    "the 10,000-gold fee is debited once"
                );
                assert!(!ingress.pending_reconciliation(reference));
                assert_eq!(resumed.continuity.next_command_id, 2);
                eprintln!("ALDO_REPAIR_LOST_ACK_OK");
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Aldo repair lost-ack scenario panicked")?
        .map_err(Into::into)
}
