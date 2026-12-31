use super::TestResult;
use super::b1t_house_destroy_fixtures::Case;
use super::fixture::{Harness, debug, id};
use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand,
    serve_admitted,
};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result, encode_item_use_intent};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk, encode_client_command, item_view, world_map};
use std::future::{Future, poll_fn};
use std::task::Poll;
use tokio::io::AsyncWriteExt;

pub(super) async fn exchange(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
    target_instance: [u8; 16],
) -> TestResult {
    let command_id = admitted.continuity.next_command_id;
    let last_sequence = admitted.continuity.server_sequence;
    let active = owner.active_generation.ok_or("active House generation")?;
    let index = active.native_gameplay().and_then(|native| native.item_index()).ok_or("native House item index")?;
    let weapon = index.definition_ref("Item", "oteryn:item.tibia.i3280", "definition-r1").ok_or("destroy weapon definition")?;
    let target_key = match case { Case::ResidentLostAck(2296) => "oteryn:item.tibia.i2296", Case::ResidentLostAck(4995) => "oteryn:item.tibia.i4995", _ => "oteryn:item.tibia.i2295" };
    let target = index.definition_ref("Item", target_key, "definition-r1").ok_or("destroy target definition")?;
    let lost_ack = matches!(case, Case::ResidentLostAck(_));
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let operation = observe_destroy_writer(
            owner,
            admitted,
            lost_ack,
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        );
        let result = if case == Case::OwnerBusy {
            with_busy_use_checkout(
                owner,
                &crate::gameplay_transport::house_destroy::HOUSE_DESTROY_ACL_CHECKOUT,
                operation,
            )
            .await
        } else {
            Ok(operation.await)
        };
        drop(server);
        result
    };
    let driving = async {
        let mut weapon_handle = None; let mut target_handle = None;
        loop {
            let frame = read_frame(&mut client).await?; let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = item_view::decode_character_inventory(domain.payload).map_err(debug)?;
                        weapon_handle = inventory.entries.into_iter().find(|entry| entry.item_definition_ref == weapon).map(|entry| entry.handle).or(weapon_handle);
                    } else if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map = world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        target_handle = map.tiles.into_iter().flat_map(|tile| tile.items).find_map(|item| match (item.definition, item.origin) { (world_map::MapDefinition::Item(definition), world_map::MapOrigin::Handle(handle)) if definition == target => Some(handle), _ => None }).or(target_handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit { break; }
        }
        let weapon_handle = weapon_handle.ok_or("snapshot destroy weapon")?;
        // A Channel-scoped view intentionally cannot project House interior furniture. Reusing a
        // real current handle drives the unchanged Channel validator/fall-through rejection while
        // the durable assertions prove the House item was not admitted for mutation.
        let map_target = if matches!(
            case,
            Case::Resident | Case::OwnerBusy | Case::ResidentLostAck(_) | Case::ResidentCommitRollback | Case::Guest
        ) {
            target_handle.ok_or("snapshot House furniture handle")?
        } else {
            assert!(
                target_handle.is_none(),
                "Channel snapshot projected House furniture"
            );
            weapon_handle
        };
        let intent = UseIntent { target: UseTarget::Item(weapon_handle), use_with: None, use_with_map_item: Some(MapUseTarget::Item(map_target)), use_with_position: None };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let command = encode_client_command(admitted.continuity.connection_generation, &ClientCommandValue { command_id, command_type: COMMAND_TYPE_USE_INTENT, payload: &payload }).map_err(debug)?;
        write_frame(&mut client, &command).await?;
        loop {
            let frame = match read_frame(&mut client).await {
                Ok(frame) => frame,
                Err(error) if lost_ack && error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok::<_, Box<dyn std::error::Error>>((payload, None));
                }
                Err(error) => return Err(error.into()),
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            if result.command_id == command_id {
                client.shutdown().await?;
                return Ok((
                    payload,
                    Some((
                        result.status,
                        // The spell save of this case never ends: the command waits its window out.
                        if case == Case::ChannelSpellReserved {
                            assert_eq!(result.payload, oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL);
                            UseDisposition::Rejected
                        } else {
                            decode_use_result(result.payload).map_err(debug)?
                        },
                    )),
                ));
            }
        }
    };
    let (served, driven) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    let (payload, terminal) = driven?;
    let (end, stalled) = served.map_err(|error| format!("{error}; terminal={terminal:?}"))?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("House destroy connection ended with {end:?}").into());
    };
    eprintln!("B1T_PG_ASSERTIONS {case:?}");
    if case == Case::ResidentCommitRollback {
        let reached: bool = sqlx::query_scalar("SELECT is_called FROM destroy_fault_hits")
            .fetch_one(&h.pool)
            .await?;
        assert!(reached, "the real destroy writer must reach COMMIT");
    }
    let expected = if matches!(case, Case::Resident | Case::OwnerBusy | Case::ResidentLostAck(_)) {
        UseDisposition::Committed
    } else {
        UseDisposition::Rejected
    };
    if !lost_ack {
        let (status, disposition) = terminal.ok_or("framed destroy result")?;
        assert_eq!(disposition, expected);
        assert_eq!(status, if expected == UseDisposition::Committed { CommandStatus::Accepted } else { CommandStatus::Rejected });
    } else {
        use crate::gameplay_transport::connection::ControlLossResult;
        let reference = CommandRef::new(lost.game_session_id, CommandId::new(command_id).map_err(debug)?);
        assert!(owner.states.command_ingress.pending_reconciliation(reference), "the committed command must still await transport reconciliation before control loss");
        assert!(
            stalled,
            "the writer must commit before its acknowledgement is withheld"
        );
        assert!(
            terminal.is_none(),
            "unknown COMMIT must close the original stream"
        );
        h.root.await_ready().await?;
        assert_eq!(owner.lose_control(lost, std::time::Duration::ZERO, None).await, ControlLossResult::Recorded);
        let (successor, replay) = super::item_mutation_receipt::resume_replay_command(owner, lost, reference, COMMAND_TYPE_USE_INTENT, &payload, last_sequence).await?;
        assert_eq!(decode_use_result(&replay).map_err(debug)?, UseDisposition::Committed);
        let actor = successor.runtime_actor.ok_or("replayed House destroy actor")?;
        let original = UseCommand {
            game_session_id: successor.game_session_id,
            command_id,
            item_fence: successor.item_fence,
        };
        let candidate = owner
            .observe_house_destroy_impl(actor, original, id(71), target_instance)
            .await
            .ok_or("recorded House destroy candidate")?;
        let fence = successor.item_fence.ok_or("replayed House destroy fence")?;
        let recorded = owner
            .root
            .destroy_house_furniture(owner.holder, fence, candidate.command.clone())
            .await?;
        assert_eq!(
            recorded,
            crate::durability::house_furniture_destroy::HouseDestroyOutcome::Committed
        );
        let mut second = candidate.command;
        second.command = successor.continuity.next_command_id;
        let refused = owner
            .root
            .destroy_house_furniture(owner.holder, fence, second)
            .await?;
        // The owner keeps access; the destroyed target is no longer a live House item.
        assert_eq!(
            refused,
            crate::durability::house_furniture_destroy::HouseDestroyOutcome::Stale
        );
    }
    let durable = durable_state(h, target_instance).await?;
    if expected == UseDisposition::Committed {
        assert_eq!(durable, Some((1, 2, 0, 0)));
    } else {
        assert_eq!(durable, Some((0, 1, 1, 1)));
        assert!(
            owner
                .states
                .command_ingress
                .pending_use_receipt(lost.game_session_id, lost.item_fence)
                .is_some_and(|pending| pending.is_none())
        );
    }
    if case == Case::Guest {
        assert_guest_destroy_gate(owner, lost, target_instance).await?;
        assert_eq!(durable_state(h, target_instance).await?, Some((0, 1, 1, 1)));
    }
    Ok(())
}

/// Force a real checkout refusal, then require the wire command to park.
pub(super) fn with_busy_use_checkout<T: std::fmt::Debug>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at_checkout: &'static tokio::task::LocalKey<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>,
    operation: impl Future<Output = T>,
) -> impl Future<Output = TestResult<T>> {
    let waits = crate::gameplay_transport::RopeHolderRegistration::Command;
    with_refused_use_checkout(owner, at_checkout, waits, operation)
}

/// Force a real checkout refusal, then require the wait for the holder that `waits` names:
/// a parked command, or a retry inside the command.
pub(super) async fn with_refused_use_checkout<T: std::fmt::Debug>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at_checkout: &'static tokio::task::LocalKey<
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    >,
    waits: crate::gameplay_transport::RopeHolderRegistration,
    operation: impl Future<Output = T>,
) -> TestResult<T> {
    use crate::gameplay_transport::ROPE_HOLDER_REGISTRATIONS;
    use std::sync::Arc;
    use tokio::sync::{Notify, mpsc};

    let barrier = Arc::new((Notify::new(), Notify::new()));
    let (send, mut registrations) = mpsc::unbounded_channel();
    let mut operation = std::pin::pin!(at_checkout.scope(
        Arc::clone(&barrier),
        ROPE_HOLDER_REGISTRATIONS.scope(send, operation),
    ));
    tokio::select! {
        () = barrier.0.notified() => {}
        result = &mut operation => return Err(format!("USE_WITH ended before the checkout: {result:?}").into()),
    }
    let holder = owner.root.issue_ready_semantic_pass().await?;
    // Only a wait after this checkout proves the targeted retry.
    while registrations.try_recv().is_ok() {}
    barrier.1.notify_one();
    let (finished, refused) = crate::durability::observe_checkout_refusal(poll_fn(|cx| {
        Poll::Ready(match operation.as_mut().poll(cx) {
            Poll::Ready(result) => Some(result),
            Poll::Pending => None,
        })
    }))
    .await;
    assert!(refused.is_some(), "USE_WITH did not reach the busy checkout");
    if let Some(result) = finished {
        return Err(format!("USE_WITH ended before waiting at the busy checkout: {result:?}").into());
    }
    loop {
        tokio::select! {
            biased;
            result = &mut operation => return Err(format!("USE_WITH ended before waiting at the busy checkout: {result:?}").into()),
            registration = registrations.recv() => {
                if registration.as_ref() == Some(&waits) {
                    break;
                }
            }
        }
    }
    // The holder stays busy until the command waits as `waits` names: a read that takes its turn
    // at the holder first (up to 250 ms) would otherwise get it and finish without that wait.
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    eprintln!("USE_WITH_PG_WAITED {waits:?}");
    barrier.1.notify_one();
    // A later attempt may give way at another checkout and come back here: let it through.
    loop {
        tokio::select! {
            biased;
            result = &mut operation => return Ok(result),
            () = barrier.0.notified() => barrier.1.notify_one(),
        }
    }
}

async fn observe_destroy_writer<F: Future>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    lose_ack: bool,
    operation: F,
) -> (F::Output, bool) {
    if !lose_ack {
        return (operation.await, false);
    }
    let mut operation = std::pin::pin!(operation);
    // Observe snapshot, receipt probing and ACL reads normally. Arm only after
    // the real destroy owner has bound the command and begun its SQL pass.
    let finished = poll_fn(|cx| match operation.as_mut().poll(cx) {
        Poll::Ready(result) => Poll::Ready(Some(result)),
        Poll::Pending
            if owner
                .states
                .command_ingress
                .targeted_item_use_pending(admitted.game_session_id) =>
        {
            Poll::Ready(None)
        }
        Poll::Pending => Poll::Pending,
    })
    .await;
    if let Some(result) = finished {
        (result, false)
    } else {
        crate::durability::with_stalled_commit_response(operation).await
    }
}

fn owner_intent(
    admitted: AdmittedSession,
    target_instance: [u8; 16],
) -> TestResult<(SessionItemView, UseIntent)> {
    let source = ItemKey::Instance(id(71));
    let target = ItemKey::Instance(target_instance);
    let mut view = SessionItemView::resume(admitted.continuity.item_view).with_map_view();
    let (source_handle, target_handle) = view
        .map_view(&[source, target], |table| {
            Ok((table.handle(&source), table.handle(&target)))
        })
        .map_err(debug)?;
    let intent = UseIntent {
        target: UseTarget::Item(source_handle.ok_or("fixture weapon handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            target_handle.ok_or("fixture furniture handle")?,
        )),
        use_with_position: None,
    };
    Ok((view, intent))
}

async fn assert_guest_destroy_gate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target_instance: [u8; 16],
) -> TestResult {
    // The full framed exchange above checks rejection at ingress. Exercise the
    // destroy owner separately so earlier USE handlers cannot mask its ACL gate.
    let (view, intent) = owner_intent(admitted, target_instance)?;
    let payload = encode_item_use_intent(&intent).map_err(debug)?;
    let (_stream, reference) = super::item_mutation_receipt::reserve(owner, &admitted, &payload)?;
    let result = crate::gameplay_transport::house_destroy::dispatch_map_use(
        owner,
        admitted.runtime_actor.ok_or("House guest actor")?,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: reference.command_id().get(),
            item_fence: admitted.item_fence,
        },
        intent,
        Some(&view),
    )
    .await
    .transpose()?;
    eprintln!("B1T_PG_DESTROY_OWNER_ASSERTIONS Guest");
    assert_eq!(
        result.map(|outcome| outcome.disposition),
        Some(UseDisposition::Rejected)
    );
    assert!(
        !owner
            .states
            .command_ingress
            .targeted_item_use_pending(admitted.game_session_id),
        "guest rejection must precede binding the durable destroy owner"
    );
    Ok(())
}

async fn durable_state(
    h: &Harness,
    target_instance: [u8; 16],
) -> TestResult<Option<(i64, i16, i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_house_furniture_destroy_receipts), i.lifecycle, i.quantity,
                (SELECT count(*) FROM game_item_house_interior_locations WHERE item_instance_id=i.item_instance_id)
         FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid",
    ).bind(target_instance.as_slice()).fetch_optional(&h.pool).await?)
}
