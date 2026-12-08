use super::autowalk_fixtures::{COIN, DOOR, at, bundle, pos, read, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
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
    scenario(1)
}

#[test]
fn browse_holder_contention_arrival_first_fence_retries() -> TestResult {
    scenario(2)
}

#[test]
fn browse_holder_contention_arrival_final_fence_retries() -> TestResult {
    scenario(3)
}

fn scenario(fence_read: usize) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "browse-holder-contention",
        256 << 20,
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
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[
                        4,
                        6,
                        12,
                        14,
                        18,
                        wire::browse_field::CAPABILITY_BROWSE_FIELD_V1,
                    ],
                )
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

                let result = exercise(&owner, admitted, fence_read).await;
                drop(owner);
                drop(authority);
                drop(seal);
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
                eprintln!("BROWSE_HOLDER_POSTGRES_CASE_COMPLETED fence_read={fence_read}");
                Ok(())
            })
        },
    )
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
