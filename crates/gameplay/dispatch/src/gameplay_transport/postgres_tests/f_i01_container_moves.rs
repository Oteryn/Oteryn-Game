use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::durability::item_loop_move::LoopMoveRefusal;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    self, AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_ref_admission::NativeItemWeights,
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::{
    self as protocol, CommandStatus, MessageType,
    container_tree::{self, ContainerView, ContainerViewIntent},
    item_view::{
        self, ItemHandle, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
    },
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const GOLD: &str = "oteryn:item.tibia.i3031";
const BAG: &str = "oteryn:item.tibia.i2854";
const MOVE: ItemMoveSelection = ItemMoveSelection {
    equip_drop: true,
    container_tree: true,
    world_interaction: false,
    manual_sort: false,
};

#[derive(Clone, Copy)]
enum Case {
    Overflow,
    Cycle,
    ClosedView,
    LostReply,
    Overweight,
}

#[test]
fn counted_nested_merge_caps_the_stack_and_places_the_overflow_first() -> TestResult {
    run_case(
        Case::Overflow,
        stringify!(counted_nested_merge_caps_the_stack_and_places_the_overflow_first),
    )
}

#[test]
fn moving_a_bag_into_itself_or_its_descendant_preserves_custody() -> TestResult {
    run_case(
        Case::Cycle,
        stringify!(moving_a_bag_into_itself_or_its_descendant_preserves_custody),
    )
}

#[test]
fn moving_from_a_closed_nested_view_preserves_custody() -> TestResult {
    run_case(
        Case::ClosedView,
        stringify!(moving_from_a_closed_nested_view_preserves_custody),
    )
}

#[test]
fn reconnect_replays_a_committed_nested_merge_with_one_receipt_and_fences_the_old_generation()
-> TestResult {
    run_case(Case::LostReply, stringify!(reconnect_replays_a_committed_nested_merge_with_one_receipt_and_fences_the_old_generation))
}

#[test]
fn overweight_pickup_keeps_ground_custody_and_carried_capacity() -> TestResult {
    run_case(
        Case::Overweight,
        stringify!(overweight_pickup_keeps_ground_custody_and_carried_capacity),
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I01 scenario panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "i01_container_moves", true, false).await?;
        let recovery = if matches!(case, Case::LostReply) {
            let source = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
            super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BAG, reference(BAG).ok_or("bag")?.get() - 1),
            (GOLD, reference(GOLD).ok_or("gold")?.get() - 1),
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
        if let Some(source) = &recovery {
            owner.evidence = &source.evidence;
        }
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
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let stack = if matches!(case, Case::Overweight) {
            ("oteryn:item.tibia.i3277", 100)
        } else {
            (GOLD, 60)
        };
        item_look_fixtures::seed_main_backpack(&harness, &[stack, (BAG, 1)]).await?;
        // The destination contains an empty child bag and an existing gold stack.
        {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (seed, key, quantity) in [
                (74, "oteryn:item.tibia.i2854", 1),
                (75, "oteryn:item.tibia.i3031", 90),
            ] {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        key,
                        "definition-r1",
                        quantity,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)").bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).bind(i64::from(seed-73)).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 12, 14, 18, item_view::CAPABILITY_ITEM_STACK_COUNT_V1],
        )
        .ok_or("I01 capabilities")?;

        if matches!(case, Case::Overweight) {
            overweight_pickup(&harness, &owner, admitted).await?;
        } else if matches!(case, Case::LostReply) {
            lost_reply(&harness, &owner, admitted).await?;
        } else {
            let before_capacity = capacity(&owner, admitted).await?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serve = async {
                let end = connection::serve_admitted(
                    &mut server,
                    admitted,
                    &owner,
                    connection::IDLE_LIVENESS,
                )
                .await;
                assert!(
                    matches!(end, connection::ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let exercise = async {
                exercise(&harness, &mut client, case).await?;
                client.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::time::timeout(Duration::from_secs(30), async {
                tokio::try_join!(Box::pin(serve), Box::pin(exercise))
            })
            .await??;
            assert_eq!(capacity(&owner, admitted).await?, before_capacity);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn exercise(harness: &Harness, client: &mut DuplexStream, case: Case) -> TestResult {
    let inventory = inventory(client).await?;
    let coin = inventory
        .entries
        .iter()
        .find(|item| item.count.get() == 60)
        .ok_or("source stack")?
        .handle;
    let bag = inventory
        .entries
        .iter()
        .find(|item| item.count.get() == 1)
        .ok_or("parent bag")?
        .handle;
    let before = custody(harness).await?;
    let view = open_bag(client, bag).await?;
    assert_eq!((view.capacity, view.entries.len()), (20, 2));

    match case {
        Case::Overflow => {
            let wire = move_wire(coin, ItemMoveDestination::Container(bag, None), Some(30))?;
            assert_eq!(move_result(client, 2, &wire).await?, ItemMoveOutcome::Moved);
            // Crystal 201189f8 src/game/game.cpp:2384-2404 fills the existing stack
            // and inserts the remainder. src/items/containers/container.cpp:721-736
            // inserts at the front. https://tibia.fandom.com/wiki/Gold_Coin (100 per stack).
            let entries = custody(harness).await?;
            assert_eq!(entries.len(), before.len() + 1);
            assert_eq!(entries[0], before[0]);
            assert_eq!(entries[1], (id(71).to_vec(), id(70).to_vec(), 30));
            assert_eq!(
                (entries[2].1.as_slice(), entries[2].2),
                (id(72).as_slice(), 20)
            );
            assert_eq!(
                entries[3..],
                [
                    (id(75).to_vec(), id(72).to_vec(), 100),
                    (id(74).to_vec(), id(72).to_vec(), 1)
                ]
            );
            assert_eq!(receipt_count(harness).await?, 1);
        }
        Case::Cycle => {
            let child = view
                .entries
                .iter()
                .find(|item| item.count.get() == 1)
                .ok_or("child bag")?
                .handle;
            for (command, destination) in [(2, bag), (3, child)] {
                let wire = move_wire(bag, ItemMoveDestination::Container(destination, None), None)?;
                assert_eq!(
                    move_result(client, command, &wire).await?,
                    ItemMoveOutcome::NotSupported
                );
                assert_eq!(custody(harness).await?, before);
                assert_eq!(receipt_count(harness).await?, 0);
            }
        }
        Case::ClosedView => {
            let nested = view
                .entries
                .iter()
                .find(|item| item.count.get() == 90)
                .ok_or("nested stack")?
                .handle;
            let close = container_tree::encode_container_view_intent(&ContainerViewIntent::Close {
                view_id: view.view_id,
            })
            .map_err(debug)?;
            send(
                client,
                2,
                container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                &close,
            )
            .await?;
            let (_, reply) = result(client, 2).await?;
            assert_eq!(
                container_tree::decode_container_view_result(&reply).map_err(debug)?,
                container_tree::ContainerViewOutcome::Closed
            );
            let wire = move_wire(nested, ItemMoveDestination::MainBackpack, Some(30))?;
            assert_eq!(move_result(client, 3, &wire).await?, ItemMoveOutcome::Stale);
            assert_eq!(custody(harness).await?, before);
            assert_eq!(receipt_count(harness).await?, 0);
        }
        Case::LostReply | Case::Overweight => unreachable!(),
    }
    Ok(())
}

async fn inventory(client: &mut DuplexStream) -> TestResult<item_view::CharacterInventory> {
    let mut inventory = None;
    loop {
        let raw = item_look_fixtures::read_frame(client).await?;
        let frame = protocol::decode_wire_envelope(&raw)?;
        match frame.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = protocol::decode_snapshot_chunk(frame.payload())?;
                for domain in domains {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        inventory = Some(
                            item_view::decode_character_inventory_with_equip_drop(
                                domain.payload,
                                true,
                            )
                            .map_err(debug)?,
                        );
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return inventory.ok_or_else(|| "inventory snapshot absent".into());
            }
            _ => {}
        }
    }
}

async fn open_bag(client: &mut DuplexStream, bag: ItemHandle) -> TestResult<ContainerView> {
    let open = container_tree::encode_container_view_intent(&ContainerViewIntent::Open {
        handle: bag,
        replace_view: None,
    })
    .map_err(debug)?;
    send(
        client,
        1,
        container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &open,
    )
    .await?;
    loop {
        let raw = item_look_fixtures::read_frame(client).await?;
        let frame = protocol::decode_wire_envelope(&raw)?;
        if frame.message_type() == MessageType::StateDelta {
            let delta = protocol::decode_state_delta(frame.payload())?;
            if delta.domain_id == container_tree::STATE_DOMAIN_CONTAINER_VIEWS {
                let views = container_tree::decode_container_views(delta.payload).map_err(debug)?;
                return views
                    .views
                    .into_iter()
                    .find(|view| view.container_handle == bag)
                    .ok_or_else(|| "bag view absent".into());
            }
        }
    }
}

fn move_wire(
    source: ItemHandle,
    destination: ItemMoveDestination,
    count: Option<u8>,
) -> TestResult<Vec<u8>> {
    let mut wire = item_view::encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination,
        },
        MOVE,
    )
    .map_err(debug)?;
    if let Some(count) = count {
        wire.extend([0x30, count]);
    }
    Ok(wire)
}

async fn move_result(
    client: &mut DuplexStream,
    command: u64,
    wire: &[u8],
) -> TestResult<ItemMoveOutcome> {
    send(
        client,
        command,
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        wire,
    )
    .await?;
    let (status, payload) = result(client, command).await?;
    assert_eq!(status, CommandStatus::Accepted);
    item_view::decode_item_move_result_for(&payload, MOVE).map_err(debug)
}

async fn send(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let wire = protocol::encode_client_command(
        1,
        &protocol::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    crate::gameplay_transport::tcp_tls::write_frame(client, &wire).await?;
    Ok(())
}

async fn result(client: &mut DuplexStream, command: u64) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let raw = item_look_fixtures::read_frame(client).await?;
        let frame = protocol::decode_wire_envelope(&raw)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = protocol::decode_command_result(frame.payload())?;
            if result.command_id == command {
                return Ok((result.status, result.payload.to_vec()));
            }
        }
    }
}

type CustodyRow = (Vec<u8>, Vec<u8>, i64);

async fn custody(harness: &Harness) -> TestResult<Vec<CustodyRow>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(item_instance_id), uuid_send(parent_item_instance_id), quantity
         FROM (
             SELECT 0 AS depth, item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_container_entries
             UNION ALL
             SELECT 1 AS depth, item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_nested_entries
         ) e JOIN game_item_instances i USING(item_instance_id)
         ORDER BY depth, e.placement_ordinal DESC",
    )
    .fetch_all(&harness.pool)
    .await?)
}

async fn receipt_count(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}

async fn capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u64, u64)> {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native weights")?;
    Ok(owner
        .root
        .read_inventory_capacity(
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("capacity fence")?,
            None,
            &NativeItemWeights(native),
        )
        .await?
        .ok_or("carried capacity")?)
}

async fn lost_reply(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::{
        item_move::{ItemMoveStep, item_move},
        item_view::SessionItemView,
        session_ingress::{CommandAction, SessionCommandStream},
    };
    let actor = admitted.runtime_actor.ok_or("original actor")?;
    let mut view = SessionItemView::resume(admitted.continuity.item_view);
    let carried = owner
        .observe_character_inventory(actor, admitted.game_session_id)
        .await
        .ok_or("carried inventory")?;
    let delta = view
        .inventory_committed(carried)
        .map_err(debug)?
        .ok_or("inventory projection")?;
    let visible = item_view::decode_character_inventory(&delta.payload).map_err(debug)?;
    let coin = visible
        .entries
        .iter()
        .find(|item| item.count.get() == 60)
        .ok_or("source stack")?
        .handle;
    let bag = visible
        .entries
        .iter()
        .find(|item| item.count.get() == 1)
        .ok_or("parent bag")?
        .handle;
    let wire = move_wire(coin, ItemMoveDestination::Container(bag, None), Some(10))?;
    let command_id = admitted.continuity.next_command_id;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command_id).map_err(debug)?,
    );
    let ingress = &owner.states.command_ingress;
    let mut reservation =
        SessionCommandStream::open(Some(ingress), &admitted).ok_or("command stream")?;
    assert!(matches!(
        reservation.begin(
            command_id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false
        ),
        Ok(CommandAction::Execute),
    ));
    ingress
        .bind_item_move(
            &admitted,
            protocol::ClientCommandView {
                command_id,
                command_type: item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &wire,
            },
        )
        .ok_or("retained counted move")?;
    let request = LoopMove {
        item: ItemKey::Instance(id(71)),
        count: Some(10),
        target: LoopTarget::Container(ItemKey::Instance(id(72))),
        slot: None,
    };
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: reference.command_id().get(),
        item_fence: admitted.item_fence,
    };
    let ItemMoveStep::Result(original, _) = Box::pin(item_move(
        owner, actor, command, &wire, MOVE, true, &mut view,
    ))
    .await
    else {
        return Err("the nested merge did not produce a terminal result".into());
    };
    assert_eq!(original, ItemMoveOutcome::Moved);
    let before_replay = custody(harness).await?;
    assert_eq!(
        before_replay.iter().map(|row| row.2).collect::<Vec<_>>(),
        [1, 50, 100, 1]
    );
    assert_eq!(receipt_count(harness).await?, 1);
    // Lose the transport after the owner commits and before the reservation publishes a reply.
    drop(reservation);
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, Duration::ZERO, None)
            .await,
        connection::ControlLossResult::Recorded
    );
    let (resumed, reply) = super::item_mutation_receipt::resume_replay_move(
        owner,
        admitted,
        reference,
        &wire,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        reply,
        item_view::encode_item_move_result_for(original, MOVE).map_err(debug)?
    );
    assert_ne!(resumed.item_fence, admitted.item_fence);

    // A new action from the old connection generation cannot write even though its actor,
    // source and destination all still exist.
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                UseCommand {
                    command_id: command.command_id + 1,
                    ..command
                },
                request
            )
            .await,
        LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
    );
    assert_eq!(custody(harness).await?, before_replay);
    assert_eq!(receipt_count(harness).await?, 1);
    Ok(())
}

async fn overweight_pickup(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("pickup actor")?;
    let move_stack = |command_id, target| {
        owner.move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            },
            LoopMove {
                item: ItemKey::Instance(id(71)),
                count: None,
                target,
                slot: None,
            },
        )
    };
    let (limit, carried) = capacity(owner, admitted).await?;
    assert!(
        carried > limit,
        "fixture stack must exceed available capacity on return"
    );
    assert_eq!(
        move_stack(
            1,
            LoopTarget::Ground(item_view::WorldTilePosition {
                x: 6,
                y: 0,
                floor: -7
            })
        )
        .await,
        LoopMoveResult::Committed
    );
    let before = capacity(owner, admitted).await?;
    assert!(
        before.1 < before.0,
        "the pickup starts within the weight limit"
    );
    let carried_tree = custody(harness).await?;
    let ground = ground_stack(harness).await?;
    assert_eq!(ground.1, 100);
    assert_eq!(
        move_stack(2, LoopTarget::Container(ItemKey::Instance(id(72)))).await,
        LoopMoveResult::Refused(LoopMoveRefusal::Overweight),
    );
    assert_eq!(capacity(owner, admitted).await?, before);
    assert_eq!(custody(harness).await?, carried_tree);
    assert_eq!(ground_stack(harness).await?, ground);
    assert_eq!(receipt_count(harness).await?, 1);
    Ok(())
}

async fn ground_stack(harness: &Harness) -> TestResult<(Vec<u8>, i64)> {
    Ok(sqlx::query_as(
        "SELECT spatial_position, quantity FROM game_item_ground_locations JOIN game_item_instances USING (item_instance_id)
         WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(71).as_slice()).fetch_one(&harness.pool).await?)
}
