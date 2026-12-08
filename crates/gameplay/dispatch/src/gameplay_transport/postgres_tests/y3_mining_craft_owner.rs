use super::fixture::{debug, id, run, Harness};
use super::{prepare_current_session, Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    serve_admitted, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
};
use oteryn_protocol_oteryn::world_object::{
    encode_item_use_intent, MapUseTarget, UseDisposition, UseIntent, UseTarget,
};
use tokio::io::AsyncWriteExt;

const DOUGH: &str = "oteryn:item.tibia.i3604";
const OVEN: &str = "oteryn:item.tibia.i2535";
const BREAD: &str = "oteryn:item.tibia.i3600";

#[test]
fn y3_mining_declines_then_craft_delegation_keeps_owner_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("y3-mining-craft-owner".into())
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "y3 mining/craft owner scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "y3_mining_craft_owner", true, false)
                .await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (OVEN, reference(OVEN).ok_or("oven")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        super::item_look_fixtures::seed_main_backpack(&harness, &[(DOUGH, 1)]).await?;

        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft capabilities")?;
        let last_sequence = admitted.continuity.server_sequence;
        let mut intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let dough_ref = reference(DOUGH).ok_or("dough ref")?;
        let oven_ref = reference(OVEN).ok_or("oven ref")?;
        let client_task = async {
            let mut source = None;
            let mut oven = None;
            loop {
                let raw = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = crate::foundation::decode_wire_envelope(&raw)?;
                if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                    let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                    for domain in domains {
                        if domain.domain_id == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let inventory = oteryn_protocol_oteryn::item_view::decode_character_inventory_with_equip_drop(domain.payload, false).map_err(debug)?;
                            source = inventory.entries.iter().find(|entry| entry.item_definition_ref == dough_ref).map(|entry| entry.handle).or(source);
                        }
                        if domain.domain_id == oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                            let snapshot = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                            oven = snapshot.tiles.iter().flat_map(|tile| &tile.items).find_map(|item| {
                                (item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(oven_ref)).then_some(item.origin)
                            }).and_then(|origin| match origin {
                                oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => Some(handle),
                                _ => None,
                            }).or(oven);
                        }
                    }
                }
                if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit {
                    break;
                }
            }
            intent.target = UseTarget::Item(source.ok_or("carried dough handle")?);
            intent.use_with_map_item = Some(MapUseTarget::Item(oven.ok_or("published oven handle")?));
            let payload = encode_item_use_intent(&intent).map_err(debug)?;
            let frame = oteryn_protocol_oteryn::encode_client_command(
                1,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: 1,
                    command_type:
                        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                    payload: &payload,
                },
            )?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(payload)
        };
        let serving = crate::durability::item_craft::lose_item_craft_ack(serve_admitted(
            &mut server,
            admitted,
            &owner,
            IDLE_LIVENESS,
        ));
        let (end, sent) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(serving, client_task)
        })
        .await?;
        let payload = sent?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("lost Craft acknowledgement ended with {end:?}").into());
        };
        let command = CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
        assert!(owner.states.command_ingress.pending_reconciliation(command));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&harness.pool)
                .await?,
            1,
            "the Crystal dough (i3604) on oven (i2535) recipe committed before acknowledgement loss"
        );
        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
            &owner,
            lost,
            command,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            &payload,
            last_sequence,
        )
        .await?;
        assert_eq!(resumed.continuity.next_command_id, 2);
        assert!(!owner.states.command_ingress.pending_reconciliation(command));
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
            UseDisposition::Committed
        );
        let (dough, bread, records): (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1), (SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$2 AND lifecycle=1), (SELECT count(*) FROM game_item_craft_records)",
        )
        .bind(DOUGH)
        .bind(BREAD)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!((dough, bread, records), (0, 1, 1), "durable Craft effect occurs exactly once");
        eprintln!("Y3_MINING_CRAFT_OWNER_OK mining=NothingToUse handoff=Craft status=DuplicateReplay recipe=i3604+i2535->i3600");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
