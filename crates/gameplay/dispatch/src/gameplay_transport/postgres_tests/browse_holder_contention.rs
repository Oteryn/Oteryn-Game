use super::autowalk_fixtures::{COIN, DOOR, at, bundle, pos, read, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::browse_field::FENCE_READ_BARRIER;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, FreshAdmissionStore, item_fence_of};
use crate::map::boot::{BootPins, boot, native_item_definition};
use oteryn_protocol_oteryn as wire;
use std::{cell::Cell, future::Future, sync::Arc, time::Duration};
use tokio::{io::AsyncWriteExt, sync::Notify};

#[test]
fn browse_holder_contention_initial_distant_fence_retries() -> TestResult {
    scenario(Some(1))
}

#[test]
fn browse_holder_contention_arrival_first_fence_retries() -> TestResult {
    scenario(Some(2))
}

#[test]
fn browse_holder_contention_arrival_final_fence_retries() -> TestResult {
    scenario(Some(3))
}

#[test]
fn browse_holder_contention_after_sort_preserves_accepted_result() -> TestResult {
    scenario(None)
}

fn scenario(browse_command_fence: Option<usize>) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "browse-holder-contention",
        64 << 20,
        move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, "browse_holder", true, false)
                    .await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut deps = Dependencies::new()?;
                let mut admitted = deps.admitted;
                let (controller, pin) =
                    super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        admitted.world_id,
                        "content-1",
                    )?;
                deps.room = pin.qualified_room().clone();
                let generation = controller.active().ok_or("active generation")?;
                let native = generation.native_gameplay().ok_or("native gameplay")?;
                let index = native.item_index().ok_or("item index")?;
                let item_id = |key| {
                    index
                        .definition_ref("Item", key, "definition-r1")
                        .map(|reference| reference.get() - 1)
                        .ok_or("fixture item reference")
                };
                let start = at(1, 3);
                let (bytes, pins) = bundle(item_id(DOOR)?, item_id(COIN)?)?;
                let base = crate::map::load(&bytes, &pins).map_err(debug)?;
                let world = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&base),
                        bundle: pins,
                        start: pos(start.x.try_into()?, start.y.try_into()?),
                    },
                    admitted.world_id,
                    admitted.channel_id,
                    |key| native_item_definition(Some(native), key),
                )
                .map_err(debug)?;
                let cells = world
                    .movement_cells(deps.room.movement_cells())
                    .map_err(debug)?;
                let frame = pin.frame_binding().digest();
                deps.combat_room = Some(
                    deps.room
                        .bundle_view(
                            cells.clone(),
                            frame,
                            world.map_revision_digest(),
                            crate::content::NativeEntryStart {
                                x: start.x,
                                y: start.y,
                                floor: start.floor,
                            },
                        )
                        .ok_or("browse combat room")?,
                );
                let content = ChannelContentPin::from_activation(
                    admitted.world_id,
                    1,
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    frame,
                    world.map_revision_digest(),
                    (start.x, start.y, start.floor),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    admitted.world_id,
                    admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    2,
                    content,
                )
                .map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(deps.actor, start)
                    .map_err(debug)?;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                deps.initialize(&owner).await;

                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
                deps.runtime
                    .lock()
                    .await
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
                admitted.runtime_actor = Some(deps.actor);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.item_fence = Some(item_fence_of(current).ok_or("item fence")?);
                let mut capabilities = vec![
                    4,
                    6,
                    12,
                    14,
                    18,
                    wire::browse_field::CAPABILITY_BROWSE_FIELD_V1,
                ];
                if browse_command_fence.is_none() {
                    capabilities.push(wire::container_sort::CAPABILITY_CONTAINER_SORT_V1);
                }
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
                        .ok_or("browse capability selectable")?;
                sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                    .bind(id(41).as_slice()).execute(&h.pool).await?;
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(generation.identity().server_artifact_digest().as_slice())
                    .bind(generation.identity().client_artifact_digest().as_slice())
                    .bind(frame.as_slice()).execute(&h.pool).await?;

                let result = if let Some(fence_read) = browse_command_fence {
                    exercise(&owner, admitted, fence_read).await
                } else {
                    item_look_fixtures::seed_main_backpack(
                        &h,
                        &[(COIN, 3), ("oteryn:item.tibia.i3577", 7)],
                    )
                    .await?;
                    sort_with_busy_browse_refresh(&h.pool, &owner, admitted).await
                };
                drop(owner);
                drop(authority);
                drop(seal);
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
                if let Some(fence_read) = browse_command_fence {
                    eprintln!("BROWSE_HOLDER_POSTGRES_CASE_COMPLETED fence_read={fence_read}");
                } else {
                    eprintln!("BROWSE_HOLDER_POSTGRES_CASE_COMPLETED sort_refresh");
                }
                Ok(())
            })
        },
    )
}

async fn sort_with_busy_browse_refresh(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use wire::browse_field::{
        BrowseFieldIntent, COMMAND_TYPE_BROWSE_FIELD_INTENT, encode_browse_field_intent,
    };
    use wire::container_sort::{COMMAND_TYPE_CONTAINER_SORT, Request, SortKey};
    use wire::container_tree::{
        COMMAND_TYPE_CONTAINER_VIEW_INTENT, ContainerViewIntent, ContainerViewOutcome,
        decode_container_view_result, encode_container_view_intent,
    };
    use wire::item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory};
    use wire::{CommandStatus, MessageType, decode_snapshot_chunk, decode_wire_envelope};

    let order = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT i.quantity FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.parent_item_instance_id = encode($1,'hex')::uuid
             ORDER BY e.placement_ordinal DESC",
        )
        .bind(id(70).as_slice())
        .fetch_all(pool)
        .await
    };
    assert_eq!(order().await?, [7, 3]);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = &Arc::new((Notify::new(), Notify::new()));
    let parked = &Notify::new();
    let contention_armed = &Cell::new(false);
    let serving = DurabilityRoot::with_holder_owner(async {
        let serving = FENCE_READ_BARRIER.scope(
            // The distant open reads once before walking and twice on arrival.
            (4, Cell::new(0), Arc::clone(barrier)),
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        );
        tokio::pin!(serving);
        std::future::poll_fn(|cx| {
            let result = serving.as_mut().poll(cx);
            if contention_armed.get() && owner.root.has_holder_waiter() {
                parked.notify_one();
            }
            result
        })
        .await
    });
    let client_task = async move {
        let mut bag = None;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                    for domain in domains {
                        if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                            bag = decode_character_inventory(domain.payload)
                                .map_err(debug)?
                                .main_backpack
                                .map(|item| item.handle);
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let open_bag = encode_container_view_intent(&ContainerViewIntent::Open {
            handle: bag.ok_or("main backpack handle")?,
            replace_view: None,
        })
        .map_err(debug)?;
        send(
            &mut client,
            1,
            COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &open_bag,
        )
        .await?;
        let (status, payload) = command_result(&mut client, 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_container_view_result(&payload).map_err(debug)?,
            ContainerViewOutcome::Opened
        );

        let browse = encode_browse_field_intent(&BrowseFieldIntent::Open {
            position: wire::item_view::WorldTilePosition {
                x: 1,
                y: 5,
                floor: 7,
            },
        })
        .map_err(debug)?;
        send(&mut client, 2, COMMAND_TYPE_BROWSE_FIELD_INTENT, &browse).await?;
        let (status, payload) = command_result(&mut client, 2).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_container_view_result(&payload).map_err(debug)?,
            ContainerViewOutcome::Opened
        );

        let sort = Request {
            view: 0,
            key: SortKey::StackSize,
            descending: false,
            containers_first: true,
            recursive: false,
        };
        send(
            &mut client,
            3,
            COMMAND_TYPE_CONTAINER_SORT,
            &sort.encode().ok_or("valid sort request")?,
        )
        .await?;
        {
            let result = command_result(&mut client, 3);
            tokio::pin!(result);
            tokio::select! {
                () = barrier.0.notified() => {}
                premature = &mut result => {
                    return Err(format!("sort replied before its browse refresh: {:?}", premature?).into());
                }
            }
            assert_eq!(
                order().await?,
                [3, 7],
                "sort committed before browse refresh"
            );
            let holder = owner.root.issue_ready_semantic_pass().await?;
            contention_armed.set(true);
            barrier.1.notify_one();
            let reply = tokio::select! {
                biased;
                () = parked.notified() => {
                    return Err("committed sort parked behind its browse refresh".into());
                }
                reply = &mut result => reply?,
            };
            contention_armed.set(false);
            drop(holder);
            assert_eq!(
                reply,
                (CommandStatus::Accepted, vec![1]),
                "committed sort result while the browse fence is busy"
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(20), join_two(serving, client_task)).await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn command_result(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
) -> TestResult<(wire::CommandStatus, Vec<u8>)> {
    loop {
        let frame = read(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == wire::MessageType::CommandResult {
            let result = wire::decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command_id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    fence_read: usize,
) -> TestResult {
    use wire::browse_field::{
        BrowseFieldIntent, COMMAND_TYPE_BROWSE_FIELD_INTENT, encode_browse_field_intent,
    };
    use wire::container_tree::{
        ContainerViewOutcome, STATE_DOMAIN_CONTAINER_VIEWS, decode_container_view_result,
        decode_container_views_for,
    };
    use wire::{
        CommandStatus, MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
    };

    let position = wire::item_view::WorldTilePosition {
        x: 1,
        y: 5,
        floor: 7,
    };
    let payload =
        encode_browse_field_intent(&BrowseFieldIntent::Open { position }).map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = &Arc::new((Notify::new(), Notify::new()));
    let parked = &Notify::new();
    let contention_armed = &Cell::new(false);
    let serving = DurabilityRoot::with_holder_owner(async {
        let serving =
            FENCE_READ_BARRIER.scope((fence_read, Cell::new(0), Arc::clone(barrier)), async {
                let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
                let reads = FENCE_READ_BARRIER.with(|(_, reads, _)| reads.get());
                (end, reads)
            });
        tokio::pin!(serving);
        std::future::poll_fn(|cx| {
            let result = serving.as_mut().poll(cx);
            if contention_armed.get() && owner.root.has_holder_waiter() {
                parked.notify_one();
            }
            result
        })
        .await
    });
    let client_task = async move {
        send(&mut client, 1, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload).await?;
        let (status, outcome) = {
            let result = async {
                loop {
                    let frame = read(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let result = decode_command_result(envelope.payload())?;
                        assert_eq!(result.command_id, 1);
                        return Ok::<_, Box<dyn std::error::Error>>((
                            result.status,
                            decode_container_view_result(result.payload).map_err(debug)?,
                        ));
                    }
                }
            };
            tokio::pin!(result);
            tokio::select! {
                () = barrier.0.notified() => {}
                premature = &mut result => {
                    return Err(format!("fence read {fence_read} was not reached: {:?}", premature?).into());
                }
            }
            let holder = owner.root.issue_ready_semantic_pass().await?;
            contention_armed.set(true);
            barrier.1.notify_one();
            tokio::select! {
                biased;
                () = parked.notified() => {
                    contention_armed.set(false);
                    drop(holder);
                    result.await?
                }
                premature = &mut result => {
                    return Err(format!("fence read {fence_read}: expected holder retry, got {:?}", premature?).into());
                }
            }
        };
        assert_eq!(
            (status, outcome),
            (CommandStatus::Accepted, ContainerViewOutcome::Opened)
        );
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == STATE_DOMAIN_CONTAINER_VIEWS {
                let views = decode_container_views_for(delta.payload, true).map_err(debug)?;
                let view = views.views.first().ok_or("browse view")?;
                let page = view.browse.ok_or("browse metadata")?;
                assert_eq!(page.position, position);
                assert_eq!(page.total, 1);
                assert_eq!(view.entries.len(), 1);
                break;
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((end, reads), result) =
        tokio::time::timeout(Duration::from_secs(20), join_two(serving, client_task)).await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    // The retry starts at the first fence, including after a final-fence refusal.
    assert_eq!(reads, if fence_read == 3 { 5 } else { 4 });
    Ok(())
}
