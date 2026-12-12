use super::TestResult;

use super::fixture::debug;

use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecoveryPoint {
    BeforeNames,
    BeforeWriteWithLoss,
    AfterWrite,
    AfterWriteWithLoss,
    Handoff,
    BusyUntilExpiry,
}

/// Cancel the actual family writer while the original ingress owns its command.
/// No substitute command, synthetic durable receipt or connected native tick is
/// needed to recover the same occurrence and replay its ordinary wire result.
pub(super) async fn recover_source_use(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    command_id: u64,
    intent: &UseIntent,
    point: RecoveryPoint,
    expected: UseDisposition,
) -> TestResult<Vec<u8>> {
    use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    let actor = admitted.runtime_actor.ok_or("source recovery actor")?;
    let session = admitted.game_session_id;
    let reference = CommandRef::new(session, CommandId::new(command_id).map_err(debug)?);
    let command = UseCommand {
        game_session_id: session,
        command_id,
        item_fence: admitted.item_fence,
    };
    let sequence = admitted.continuity.server_sequence;
    let generation = admitted.continuity.connection_generation;
    let commands = &owner.states.command_ingress;
    assert_eq!(admitted.continuity.next_command_id, command_id);
    let mut stream = SessionCommandStream::open(Some(commands), admitted)
        .ok_or("original source ingress stream")?;
    // Emulate ingress for the direct writer calls used to reach the fault hooks.
    let wire = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).map_err(debug)?;
    let command_view = oteryn_protocol_oteryn::ClientCommandView {
        command_id,
        command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        payload: &wire,
    };
    assert!(matches!(
        stream.begin_command(command_view, admitted, sequence, false),
        Ok(CommandAction::Execute)
    ));
    commands.remember_use_wire(reference, &wire).ok_or("bind original source wire")?;
    owner.root.await_ready().await?;
    if point == RecoveryPoint::BusyUntilExpiry {
        use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, PendingCommand, WriteState,
            detect_parked_command, with_command_identity, with_command_write};
        use std::sync::Arc;
        use tokio::sync::Notify;
        let identity = PendingCommand::from_wire(session, command_view).ok_or("source command identity")?;
        let barrier = Arc::new((Notify::new(), Notify::new()));
        let attempt = owner.with_issued_soul_war_source_for_test(reference, Arc::clone(&barrier),
            with_command_identity(identity, with_command_write(WriteState::not_issued(),
                detect_parked_command(owner.dispatch_soul_war_source_use(actor, command, intent, None, None)),
            )),
        );
        let contention = async {
            barrier.0.notified().await;
            let held = owner.root.issue_ready_semantic_pass().await?;
            barrier.1.notify_one();
            tokio::time::sleep(COMMAND_HOLDER_WINDOW).await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await
        };
        let ((result, write), returned) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(
                attempt,
                crate::durability::DurabilityRoot::with_holder_owner(contention),
            )
        }).await?;
        returned?;
        assert!(result.is_err(), "the issued source must encounter the held holder");
        assert_eq!(write, WriteState::IssuedUnknown(identity));
    } else if point == RecoveryPoint::Handoff {
        owner.refuse_soul_war_handoff_once_for_test(reference);
        assert!(
            owner
                .dispatch_soul_war_source_use(actor, command, intent, None, None)
                .await
                .is_err(),
            "a failed ingress handoff retains the completed source occurrence"
        );
    } else {
        let reached = match point {
            RecoveryPoint::BeforeNames => owner.pause_soul_war_before_names_for_test(reference),
            RecoveryPoint::BeforeWriteWithLoss => {
                owner.pause_soul_war_before_write_for_test(reference)
            }
            RecoveryPoint::AfterWrite | RecoveryPoint::AfterWriteWithLoss => {
                owner.pause_soul_war_after_write_for_test(reference)
            }
            RecoveryPoint::Handoff | RecoveryPoint::BusyUntilExpiry => unreachable!(),
        };
        let pending = owner.dispatch_soul_war_source_use(actor, command, intent, None, None);
        tokio::pin!(pending);
        tokio::select! {
            _ = reached.notified() => {}
            _ = &mut pending => return Err("source USE missed its exact cancellation point".into()),
        }
        // Dropping this future releases its lane/SQL cursor, never its source
        // occurrence or its unresolved original ingress reservation.
    }
    drop(stream);
    assert!(commands.pending_reconciliation(reference));
    assert!(!commands.original_terminalized(reference));
    assert!(!commands.resumable(admitted));
    let _ = commands.recover_trade_continuity(admitted);
    assert!(commands.pending_reconciliation(reference));
    assert!(!commands.resumable(admitted));
    assert_eq!(admitted.continuity.next_command_id, command_id);
    assert_eq!(admitted.continuity.server_sequence, sequence);
    let lost = matches!(
        point,
        RecoveryPoint::BeforeWriteWithLoss | RecoveryPoint::AfterWriteWithLoss
    );
    if lost {
        let mut runtime = owner.runtime.lock().await;
        assert!(!runtime.actor_spell_reserved(actor));
        runtime
            .record_control_loss(
                actor,
                session,
                crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: 100,
                },
            )
            .map_err(debug)?;
    }
    if point == RecoveryPoint::BeforeNames {
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("source recovery lane")?;
        owner
            .drain_retained_soul_war_uses(&permit)
            .await
            .map_err(|_| "native drain must include the all-none preparation phase")?;
    } else {
        assert!(
            owner
                .recover_pending_soul_war_source_use(actor, session)
                .await,
            "the lifecycle hook must recover the last disconnected actor without a native tick"
        );
    }
    assert!(commands.original_terminalized(reference));
    assert!(!commands.pending_reconciliation(reference));
    commands
        .recover_trade_continuity(admitted)
        .ok_or("known source result must complete the original ingress reservation")?;
    assert_eq!(admitted.continuity.next_command_id, command_id + 1);
    assert_eq!(admitted.continuity.server_sequence, sequence + 1);
    assert!(commands.resumable(admitted));
    let mut resumed = SessionCommandStream::open(Some(commands), admitted)
        .ok_or("reopen after retained source recovery")?;
    let CommandAction::Replay(frame, _) = resumed
        .begin_command(command_view, admitted, sequence + 1, false)
        .map_err(debug)?
    else {
        return Err("the original source command must replay instead of executing again".into());
    };
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    assert_eq!(envelope.message_type(), MessageType::CommandResult);
    assert_eq!(envelope.connection_generation(), generation);
    assert_eq!(envelope.server_sequence(), sequence + 2);
    let result =
        oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.command_id, command_id);
    assert_eq!(
        result.status,
        oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
    );
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(result.payload).map_err(debug)?,
        expected
    );
    let payload = result.payload.to_vec();
    admitted.continuity.server_sequence = sequence + 2;
    drop(resumed);
    assert!(
        owner
            .recover_pending_soul_war_source_use(actor, session)
            .await
    );
    commands
        .recover_trade_continuity(admitted)
        .ok_or("idempotent source recovery")?;
    assert_eq!(admitted.continuity.next_command_id, command_id + 1);
    assert_eq!(admitted.continuity.server_sequence, sequence + 2);
    assert!(commands.resumable(admitted));
    if lost {
        owner
            .runtime
            .lock()
            .await
            .restore_control(actor, session, 1)
            .map_err(debug)?;
    }
    Ok(payload)
}

pub(super) async fn assert_rejected_source_use_connection(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
) -> TestResult {
    use crate::gameplay_transport::connection::ConnectionEnd;
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        super::quest_world_callbacks_fixtures::boxed_quest_connection(&mut server, admitted, owner).await
    };
    let receiving = async move {
        let mut replies = Vec::new();
        'commands: for command_id in [1, 2] {
            let frame = encode_client_command(admitted.continuity.connection_generation, &ClientCommandValue {
                command_id, command_type: COMMAND_TYPE_USE_INTENT, payload,
            }).map_err(debug)?;
            client.write_all(&u32::try_from(frame.len())?.to_be_bytes()).await?;
            client.write_all(&frame).await?;
            loop {
                let mut prefix = [0; 4];
                if client.read(&mut prefix[..1]).await? == 0 {
                    break 'commands;
                }
                client.read_exact(&mut prefix[1..]).await?;
                let mut frame = vec![0; u32::from_be_bytes(prefix) as usize];
                client.read_exact(&mut frame).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    replies.push((result.command_id, result.status, decode_use_result(result.payload).map_err(debug)?));
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(replies)
    };
    let (end, replies) = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        super::fixture::join_two(serving, receiving),
    ).await?;
    assert_eq!(
        replies?,
        [(1, CommandStatus::Rejected, UseDisposition::Rejected),
         (2, CommandStatus::Rejected, UseDisposition::Rejected)],
        "both refusals must reply on the original socket",
    );
    let ConnectionEnd::AdmittedThenDisconnected(final_session) = end else {
        return Err(format!("client shutdown must end the connection: {end:?}").into());
    };
    assert_eq!(final_session.continuity.next_command_id, 3);
    Ok(())
}
