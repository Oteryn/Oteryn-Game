use super::e2e_eqp_wire::{self as peer, Replay};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, tcp_tls};
use crate::map::boot::{BootPins, boot, native_item_definition};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncWriteExt, DuplexStream},
    sync::Notify,
};
use wire::browse_field::{
    BrowseFieldIntent, CAPABILITY_BROWSE_FIELD_V1, COMMAND_TYPE_BROWSE_FIELD_INTENT,
    encode_browse_field_intent,
};
use wire::container_tree::{
    self as containers, ContainerViewIntent, ContainerViewOutcome, ContainerViews,
};
use wire::item_view::{
    CAPABILITY_ITEM_STACK_COUNT_V1, COMMAND_TYPE_ITEM_MOVE_INTENT, ItemHandle, ItemMoveDestination,
    ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
    decode_item_move_result_with_equip_drop, encode_item_move_intent_for,
};

const BAG: &str = "oteryn:item.tibia.i2854";
const COIN: &str = "oteryn:item.tibia.i3031";
const STACK: u8 = 7;
const PARTIAL: u8 = 3;
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: 7,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Stale,
    Full,
    Counted,
    LostReply,
    Generation,
    PartialParity,
}

#[test]
fn closed_browse_page_handle_refuses_pickup_without_consuming_ground_stack() -> TestResult {
    run_case(
        stringify!(closed_browse_page_handle_refuses_pickup_without_consuming_ground_stack),
        Case::Stale,
    )
}

#[test]
fn full_backpack_refuses_browse_pickup_without_consuming_ground_stack() -> TestResult {
    run_case(
        stringify!(full_backpack_refuses_browse_pickup_without_consuming_ground_stack),
        Case::Full,
    )
}

#[test]
fn partial_ground_pickup_returns_not_supported_and_preserves_original_stack() -> TestResult {
    run_case(
        stringify!(partial_ground_pickup_returns_not_supported_and_preserves_original_stack),
        Case::Counted,
    )
}

#[test]
fn lost_browse_pickup_reply_replays_on_real_resume_without_a_second_move() -> TestResult {
    run_case(
        stringify!(lost_browse_pickup_reply_replays_on_real_resume_without_a_second_move),
        Case::LostReply,
    )
}

#[test]
fn successor_generation_fences_a_browse_pickup_blocked_after_ground_read() -> TestResult {
    run_case(
        stringify!(successor_generation_fences_a_browse_pickup_blocked_after_ground_read),
        Case::Generation,
    )
}

#[test]
fn partial_pickup_keeps_identical_neighbour_and_page_order() -> TestResult {
    run_case(
        stringify!(partial_pickup_keeps_identical_neighbour_and_page_order),
        Case::PartialParity,
    )
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_i18b_browse_pickup", true, false).await?;
        super::reset();
        if case == Case::LostReply {
            super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
        } else {
            prepare_current_session(&harness).await?;
        }
        let recovery = if case == Case::LostReply {
            Some(RecoverySource::start(&harness).await?)
        } else {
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
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        deps.room = pin.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BAG, reference(BAG).ok_or("bag ref")?.get() - 1),
            (COIN, reference(COIN).ok_or("coin ref")?.get() - 1),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let sector = bundle.sectors.first_mut().ok_or("sector")?;
        let tile = sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 7)
            .ok_or("field")?;
        tile.items.truncate(1);
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| native_item_definition(Some(native), key),
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let combat_room = deps
            .room
            .bundle_view(
                cells.clone(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("browse combat room")?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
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
        if let Some(recovery) = recovery.as_ref() {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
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
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let mut entries = vec![(COIN, i64::from(STACK))];
        if case == Case::Full {
            entries.extend(std::iter::repeat_n(
                (BAG, 1),
                containers::MAX_CONTAINER_VIEW_ENTRIES,
            ));
        }
        if case == Case::PartialParity {
            entries.push((COIN, i64::from(STACK)));
        }
        item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                12,
                14,
                18,
                CAPABILITY_BROWSE_FIELD_V1,
                CAPABILITY_ITEM_STACK_COUNT_V1,
            ],
        )
        .ok_or("browse capability selectable")?;
        let result = exercise(&owner, admitted, &harness, case).await;
        drop(owner);
        drop(recovery);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
}

const PICKUP: u64 = 3;

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    harness: &Harness,
    case: Case,
) -> TestResult {
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let arm_fence = Notify::new();
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = match case {
            Case::LostReply => {
                tcp_tls::FAIL_FRAME_WRITE
                    .scope(is_pickup_result, serve)
                    .await
            }
            Case::Generation => {
                let mut serve = std::pin::pin!(serve);
                tokio::select! {
                    biased;
                    () = arm_fence.notified() => {
                        crate::gameplay_transport::loop_move::GROUND_MOVE_READ
                            .scope((Arc::clone(&barrier), Default::default()), &mut serve)
                            .await
                    }
                    end = &mut serve => end,
                }
            }
            _ => serve.await,
        };
        drop(server);
        peer::disconnected(end, "browse field pickup")
    };
    let driving = async {
        let inventory = peer::read_inventory_snapshot(&mut client, generation).await?;
        let coins: Vec<_> = inventory
            .entries
            .iter()
            .filter(|item| item.count.get() == u32::from(STACK))
            .map(|item| item.handle)
            .collect();
        let first = *coins.first().ok_or("carried coin stack")?;
        move_item(
            &mut client,
            generation,
            1,
            &move_payload(first, ItemMoveDestination::Ground(FIELD), None)?,
            ItemMoveOutcome::Moved,
        )
        .await?;
        let browse_command = if case == Case::PartialParity {
            let second = *coins.get(1).ok_or("second identical coin stack")?;
            move_item(
                &mut client,
                generation,
                2,
                &move_payload(second, ItemMoveDestination::Ground(FIELD), None)?,
                ItemMoveOutcome::Moved,
            )
            .await?;
            3
        } else {
            2
        };
        let open = encode_browse_field_intent(&BrowseFieldIntent::Open { position: FIELD })
            .map_err(debug)?;
        peer::send_command(
            &mut client,
            generation,
            browse_command,
            COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &open,
        )
        .await?;
        let reply = peer::read_result(
            &mut client,
            generation,
            browse_command,
            CommandStatus::Accepted,
        )
        .await?;
        assert_eq!(
            containers::decode_container_view_result(&reply).map_err(debug)?,
            ContainerViewOutcome::Opened
        );
        let opened = views(&mut client).await?;
        let [field] = opened.views.as_slice() else {
            return Err("expected exactly one browse field".into());
        };
        let page = field.browse.ok_or("browse page metadata")?;
        assert_eq!((page.position, page.index), (FIELD, 0));
        let expected_count = if case == Case::PartialParity { 2 } else { 1 };
        assert_eq!(field.entries.len(), expected_count);
        assert_eq!(usize::from(page.total), expected_count);
        assert!(
            field
                .entries
                .iter()
                .all(|item| item.count.get() == u32::from(STACK))
        );
        let source = field.entries[expected_count - 1].handle;
        let before = custody(harness).await?;
        assert_eq!(before.0.len(), expected_count);
        assert!(before.0.iter().all(|(_, count)| *count == i64::from(STACK)));
        assert!(before.1.is_empty());
        assert_eq!(before.2, i64::try_from(expected_count)?);

        let mut ordinal = browse_command + 1;
        if case == Case::Stale {
            let close = containers::encode_container_view_intent(&ContainerViewIntent::Close {
                view_id: field.view_id,
            })
            .map_err(debug)?;
            peer::send_command(
                &mut client,
                generation,
                ordinal,
                containers::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                &close,
            )
            .await?;
            let reply =
                peer::read_result(&mut client, generation, ordinal, CommandStatus::Accepted)
                    .await?;
            assert_eq!(
                containers::decode_container_view_result(&reply).map_err(debug)?,
                ContainerViewOutcome::Closed
            );
            assert!(views(&mut client).await?.views.is_empty());
            ordinal += 1;
        }

        let count = matches!(case, Case::Counted | Case::PartialParity).then_some(PARTIAL);
        let payload = move_payload(source, ItemMoveDestination::MainBackpack, count)?;
        match case {
            Case::LostReply => {
                assert_eq!(ordinal, PICKUP);
                peer::send_command(
                    &mut client,
                    generation,
                    ordinal,
                    COMMAND_TYPE_ITEM_MOVE_INTENT,
                    &payload,
                )
                .await?;
                peer::assert_no_result(&mut client, ordinal).await?;
                return Ok(Some(payload));
            }
            Case::Generation => {
                arm_fence.notify_one();
                peer::send_command(
                    &mut client,
                    generation,
                    ordinal,
                    COMMAND_TYPE_ITEM_MOVE_INTENT,
                    &payload,
                )
                .await?;
                barrier.0.notified().await;
                let successor = super::antidup::relogin(harness, admitted).await?;
                assert_ne!(successor, admitted.game_session_id);
                barrier.1.notify_one();
                assert_move_result(&mut client, generation, ordinal, ItemMoveOutcome::Stale)
                    .await?;
            }
            Case::PartialParity => {
                // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:3817-3826
                // forwards the source stack position and count. See also TibiaWiki's
                // https://tibia.fandom.com/wiki/Controls#Moving_Items
                move_item(
                    &mut client,
                    generation,
                    ordinal,
                    &payload,
                    ItemMoveOutcome::Moved,
                )
                .await?;
                let updated = views(&mut client).await?;
                let [updated] = updated.views.as_slice() else {
                    return Err("expected a refreshed field".into());
                };
                assert_eq!(updated.browse, field.browse);
                assert_eq!(
                    updated
                        .entries
                        .iter()
                        .map(|item| (item.handle, item.count.get()))
                        .collect::<Vec<_>>(),
                    [
                        (field.entries[0].handle, u32::from(STACK)),
                        (source, u32::from(STACK - PARTIAL))
                    ]
                );
                let after = custody(harness).await?;
                assert_eq!(
                    after.0,
                    [
                        (before.0[0].0.clone(), i64::from(STACK)),
                        (before.0[1].0.clone(), i64::from(STACK - PARTIAL))
                    ]
                );
                assert_eq!(
                    after.1.iter().map(|item| item.1).collect::<Vec<_>>(),
                    [i64::from(PARTIAL)]
                );
                assert_eq!(after.2, before.2 + 1);
                client.shutdown().await?;
                return Ok(None);
            }
            Case::Stale | Case::Full | Case::Counted => {
                let expected = match case {
                    Case::Stale => ItemMoveOutcome::Stale,
                    Case::Full => ItemMoveOutcome::NoRoom,
                    _ => ItemMoveOutcome::NotSupported,
                };
                move_item(&mut client, generation, ordinal, &payload, expected).await?;
            }
        }
        assert_eq!(
            custody(harness).await?,
            before,
            "refused pickup changed custody, quantity, or receipts"
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(None)
    };

    let (lost, pickup) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::try_join!(Box::pin(serving), driving)
    })
    .await??;
    if let Some(payload) = pickup {
        let committed = custody(harness).await?;
        assert!(committed.0.is_empty());
        assert_eq!(committed.1, [(id(71).to_vec(), i64::from(STACK))]);
        assert_eq!(committed.2, 2);
        peer::publish_loss(owner, lost).await?;
        let token = RecoverySource::token(81)?;
        let original = Replay {
            ordinal: PICKUP,
            kind: COMMAND_TYPE_ITEM_MOVE_INTENT,
            payload: &payload,
            target: None,
        };
        let (_, inventory, reply) =
            peer::signed_successor(&harness.pool, owner, lost, (81, &token), &original).await?;
        assert_eq!(
            decode_item_move_result_with_equip_drop(&reply, true).map_err(debug)?,
            ItemMoveOutcome::Moved
        );
        assert_eq!(
            inventory
                .entries
                .iter()
                .map(|entry| entry.count.get())
                .collect::<Vec<_>>(),
            [u32::from(STACK)]
        );
        assert_eq!(custody(harness).await?, committed);
    }
    Ok(())
}

fn is_pickup_result(frame: &[u8]) -> bool {
    wire::decode_wire_envelope(frame).is_ok_and(|envelope| {
        envelope.message_type() == MessageType::CommandResult
            && wire::decode_command_result(envelope.payload())
                .is_ok_and(|reply| reply.command_id == PICKUP)
    })
}

fn move_payload(
    source: ItemHandle,
    destination: ItemMoveDestination,
    count: Option<u8>,
) -> TestResult<Vec<u8>> {
    let mut payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination,
        },
        ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            ..Default::default()
        },
    )
    .map_err(debug)?;
    if let Some(count) = count {
        payload.extend([0x30, count]);
    }
    Ok(payload)
}

async fn move_item(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    payload: &[u8],
    expected: ItemMoveOutcome,
) -> TestResult {
    peer::send_command(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload,
    )
    .await?;
    assert_move_result(client, generation, ordinal, expected).await
}

async fn assert_move_result(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    expected: ItemMoveOutcome,
) -> TestResult {
    let reply = peer::read_result(client, generation, ordinal, CommandStatus::Accepted).await?;
    assert_eq!(
        decode_item_move_result_with_equip_drop(&reply, true).map_err(debug)?,
        expected,
        "item move {ordinal}"
    );
    Ok(())
}

async fn views(client: &mut DuplexStream) -> TestResult<ContainerViews> {
    loop {
        let frame = tcp_tls::read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(envelope.payload())?;
            if delta.domain_id == containers::STATE_DOMAIN_CONTAINER_VIEWS {
                return containers::decode_container_views_for(delta.payload, true).map_err(debug);
            }
        }
    }
}

type Stack = (Vec<u8>, i64);

async fn custody(harness: &Harness) -> TestResult<(Vec<Stack>, Vec<Stack>, i64)> {
    let ground = sqlx::query_as("SELECT uuid_send(item_instance_id), quantity FROM game_item_ground_locations JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1 AND lifecycle=1 ORDER BY stack_ordinal DESC")
        .bind(COIN).fetch_all(&harness.pool).await?;
    let backpack = sqlx::query_as("SELECT uuid_send(item_instance_id), quantity FROM game_item_container_entries JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1 AND lifecycle=1 ORDER BY placement_ordinal")
        .bind(COIN).fetch_all(&harness.pool).await?;
    let receipts = sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
        .fetch_one(&harness.pool)
        .await?;
    Ok((ground, backpack, receipts))
}
