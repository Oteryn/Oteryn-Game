use super::*;
use crate::foundation::{ChannelId, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, SessionContinuity};
use oteryn_protocol_oteryn::{CommandStatus, encode_command_result};

#[test]
fn bound_unissued_move_cannot_be_rebuffered_as_a_guard() -> Result<(), Box<dyn std::error::Error>> {
    use crate::foundation::CommandRef;
    use oteryn_protocol_oteryn::{ClientCommandView, item_view::COMMAND_TYPE_ITEM_MOVE_INTENT};

    let owner = SessionCommands::default();
    let admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = ClientCommandView {
        command_id: 1,
        command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload: &[3, 7],
    };
    assert!(stream.buffer_guard(command));
    stream.mark_dispatch_entered(command.command_id);
    owner
        .bind_item_move(&admitted, command)
        .ok_or("bind move")?;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command.command_id)?,
    );
    owner.set_use_receipt(
        reference,
        Some(UseReceipt::ItemMutation(Arc::new(
            ItemMutationReceipt::UnissuedMove,
        ))),
    );

    assert!(!stream.buffer_guard(command));
    assert!(!stream.has_buffered_guard(command.command_id, command.command_type));
    drop(stream);
    assert!(owner.pending_reconciliation(reference));
    Ok(())
}

#[tokio::test]
async fn guard_refusal_keeps_an_issued_ordinal_pending() -> Result<(), Box<dyn std::error::Error>> {
    use crate::gameplay_transport::connection::serve::outbound::reject_parked_or_unavailable;
    for write in [
        WriteState::NotIssued,
        WriteState::IssuedUnknown,
        WriteState::Committed,
    ] {
        let owner = SessionCommands::default();
        let mut admitted = session()?;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        let original =
            crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        owner.record_write(original, write);
        let (mut socket, mut peer) = tokio::io::duplex(256);
        let result = reject_parked_or_unavailable(
            &mut socket,
            &mut admitted,
            &mut stream,
            1,
            &[],
            CommandStatus::Rejected,
        )
        .await;
        drop(socket);
        let mut wire = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut peer, &mut wire).await?;
        drop(stream);
        if write == WriteState::NotIssued {
            assert!(result.is_ok());
            assert!(!wire.is_empty());
            assert!(owner.resumable(&admitted));
        } else {
            assert!(result.is_err());
            assert!(
                wire.is_empty(),
                "a guard cannot settle a possibly committed write"
            );
            assert!(owner.pending_reconciliation(original));
            owner
                .complete_reconciled(original, false, &[1])
                .ok_or("settle original receipt")?;
            owner
                .recover_trade_continuity(&mut admitted)
                .ok_or("recover continuity")?;
            assert!(owner.resumable(&admitted));
        }
    }
    Ok(())
}

#[test]
fn activity_recovery_excludes_late_stream_open_and_releases_on_drop()
-> Result<(), Box<dyn std::error::Error>> {
    let owner = SessionCommands::default();
    let admitted = session()?;
    assert!(
        owner.reserve_activity_recovery(&admitted).is_none(),
        "absence is not unused-stream proof"
    );
    owner.admit(admitted.game_session_id);
    let held = owner
        .reserve_activity_recovery(&admitted)
        .ok_or("reserve")?;
    assert!(owner.reserve_activity_recovery(&admitted).is_none());
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    assert!(!owner.resumable(&admitted));
    drop(held);
    let stream =
        SessionCommandStream::open(Some(&owner), &admitted).ok_or("original stream preserved")?;
    assert_eq!(stream.next_command_id(), 1);
    assert!(
        owner.reserve_activity_recovery(&admitted).is_none(),
        "live socket keeps its claim"
    );
    drop(stream);
    assert!(owner.reserve_activity_recovery(&admitted).is_some());
    Ok(())
}

#[test]
fn activity_recovery_never_erases_command_or_result_truth() -> Result<(), Box<dyn std::error::Error>>
{
    let owner = SessionCommands::default();
    let mut admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let result = encode_command_result(1, 1, 1, CommandStatus::Accepted, &[9])?;
    stream.terminalize(1, &result).ok_or("terminal")?;
    drop(stream);
    assert!(
        owner.reserve_activity_recovery(&admitted).is_none(),
        "forged initial counter cannot erase a result"
    );
    admitted.continuity.next_command_id = 2;
    admitted.continuity.server_sequence = 1;
    assert!(owner.reserve_activity_recovery(&admitted).is_none());
    assert!(
        owner.resumable(&admitted),
        "ordinary reconnect remains available"
    );
    let mut resumed = SessionCommandStream::open(Some(&owner), &admitted).ok_or("resume")?;
    assert!(matches!(
        resumed.begin(1, 2, 1, false),
        Ok(CommandAction::Replay(..))
    ));
    Ok(())
}

#[test]
fn reconciled_local_dialogue_retains_the_chat_ack() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::chat::{ChatDisposition, decode_chat_intent_result};
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    for (npc, chat) in [
        (NpcIntentDisposition::Ok, ChatDisposition::Ok),
        (
            NpcIntentDisposition::Rejected,
            ChatDisposition::ChatUnavailable,
        ),
    ] {
        let owner = SessionCommands::default();
        let mut admitted = session()?;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        stream.mark_chat(1).ok_or("chat reservation")?;
        drop(stream);
        let command =
            crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        owner.complete_npc(command, npc).ok_or("reconcile")?;
        owner
            .recover_trade_continuity(&mut admitted)
            .ok_or("recover")?;
        assert!(owner.resumable(&admitted));
        let commands = owner.0.lock().map_err(|_| "commands")?;
        let state = commands
            .get(&admitted.game_session_id)
            .ok_or("session")?
            .lock()
            .map_err(|_| "stream")?;
        let frame =
            oteryn_protocol_oteryn::decode_wire_envelope(state.retained.as_deref().ok_or("ack")?)?;
        let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
        assert_eq!(result.command_id, 1);
        assert_eq!(result.status, CommandStatus::Accepted);
        assert_eq!(
            decode_chat_intent_result(result.payload)
                .map_err(|e| format!("{e:?}"))?
                .disposition,
            chat
        );
    }
    Ok(())
}

pub(super) fn session() -> Result<AdmittedSession, Box<dyn std::error::Error>> {
    fn id(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&id(1))?,
        world_id: WorldId::decode(&id(2))?,
        channel_id: ChannelId::decode(&id(3))?,
        runtime_actor: None,
        first_entry: FirstEntryOutcome::NotApplicable,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    })
}

#[test]
fn ambiguous_crystal_use_retains_command_and_wire_for_recovery()
-> Result<(), Box<dyn std::error::Error>> {
    let owner = SessionCommands::default();
    let admitted = session()?;
    let session = admitted.game_session_id;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = crate::foundation::CommandRef::new(session, CommandId::new(1)?);
    let wire = [3, 7];
    assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
    owner.set_use_receipt(command, Some(UseReceipt::CrystalPackage));
    assert!(owner.crystal_use_pending(session));
    drop(stream);
    assert!(
        matches!(owner.pending_use_receipt(session, admitted.item_fence),
        Some(Some((retained, payload, UseReceipt::CrystalPackage))) if retained == command && payload == wire)
    );
    Ok(())
}

#[test]
fn standalone_writers_bind_wire_and_receipt_owner_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let receipts = [
        UseReceipt::QuickLoot { command_type: 1 },
        UseReceipt::TaskBoard,
        UseReceipt::Imbuement { binding: [9; 32] },
    ];
    for (index, receipt) in receipts.into_iter().enumerate() {
        let owner = SessionCommands::default();
        let admitted = session()?;
        let session = admitted.game_session_id;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        let command = crate::foundation::CommandRef::new(session, CommandId::new(1)?);
        let wire = [3, u8::try_from(index)?];
        assert_eq!(owner.bind_use_receipt(command, &wire, receipt), Some(()));
        drop(stream);
        assert!(matches!(
            owner.pending_use_receipt(session, admitted.item_fence),
            Some(Some((retained, payload, _))) if retained == command && payload == wire
        ));
    }
    Ok(())
}

#[test]
fn settled_crystal_use_can_finish_or_resume_before_ingress_records_it()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let owner = SessionCommands::default();
    let admitted = session()?;
    let session = admitted.game_session_id;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = crate::foundation::CommandRef::new(session, CommandId::new(1)?);
    let wire = [3, 7];
    assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
    owner.set_use_receipt(command, Some(UseReceipt::CrystalPackage));
    owner.set_use_receipt(
        command,
        Some(UseReceipt::CrystalOutcome(UseDisposition::Committed)),
    );
    assert!(!owner.crystal_use_pending(session));
    drop(stream);
    assert!(
        matches!(owner.pending_use_receipt(session, admitted.item_fence),
        Some(Some((retained, payload, UseReceipt::CrystalOutcome(UseDisposition::Committed))))
            if retained == command && payload == wire)
    );
    Ok(())
}

#[test]
fn autowalk_use_redispatch_keeps_the_original_reservation() -> Result<(), Box<dyn std::error::Error>>
{
    let owner = SessionCommands::default();
    let admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
    let wire = [3, 7];
    assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
    owner.set_use_receipt(command, Some(UseReceipt::Terrain));
    assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
    assert_eq!(owner.remember_use_wire(command, &[3, 8]), None);
    drop(stream);
    assert!(matches!(
        owner.pending_use_receipt(admitted.game_session_id, admitted.item_fence),
        Some(Some((retained, payload, UseReceipt::Terrain))) if retained == command && payload == wire
    ));
    Ok(())
}

#[test]
fn session_ingress_reserves_terminalizes_evicts_and_recovers()
-> Result<(), Box<dyn std::error::Error>> {
    let owner = SessionCommands::default();
    let mut admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    // A failed second open must not release the first connection's ownership.
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    assert!(matches!(
        stream.begin(3, 1, 0, false),
        Err((FoundationProtocolError::CommandSequenceGap, 1))
    ));
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    assert_eq!(stream.next_command_id(), 2);
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Pending)
    ));
    assert!(matches!(
        stream.begin(1, 1, 0, true),
        Ok(CommandAction::Execute)
    ));
    let result = encode_command_result(1, 1, 1, CommandStatus::Accepted, &[7])?;
    stream.terminalize(1, &result).ok_or("terminalize")?;
    admitted.continuity.next_command_id = 2;
    admitted.continuity.server_sequence = 1;
    assert!(!owner.resumable(&admitted));
    drop(stream);
    assert!(owner.resumable(&admitted));
    let mut stale_sequence = admitted;
    stale_sequence.continuity.server_sequence = 0;
    assert!(!owner.resumable(&stale_sequence));
    assert!(SessionCommandStream::open(Some(&owner), &stale_sequence).is_none());
    admitted.continuity.connection_generation = 2;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("recover")?;
    assert!(matches!(
        stream.begin(1, 2, 9, false),
        Ok(CommandAction::Replay(..))
    ));
    assert!(matches!(
        stream.begin(2, 2, 10, false),
        Ok(CommandAction::Execute)
    ));
    let result = encode_command_result(2, 11, 2, CommandStatus::Rejected, &[])?;
    stream.terminalize(2, &result).ok_or("second terminal")?;
    assert!(matches!(
        stream.begin(1, 2, 11, false),
        Err((FoundationProtocolError::CommandOutcomeExpired, 0))
    ));
    assert!(matches!(
        stream.begin(2, 2, 11, false),
        Ok(CommandAction::Replay(..))
    ));
    drop(stream);
    admitted.continuity.next_command_id = 3;
    owner.forget(admitted.game_session_id);
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    assert!(!owner.resumable(&admitted));
    Ok(())
}

#[test]
fn session_ingress_unknown_pending_work_cannot_resume_or_reexecute()
-> Result<(), Box<dyn std::error::Error>> {
    let owner = SessionCommands::default();
    let mut admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    admitted.continuity.next_command_id = stream.next_command_id();
    drop(stream); // Cancellation or an unproven family result preserves the pending original.
    assert!(!owner.resumable(&admitted));
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    Ok(())
}

#[test]
fn pending_market_ordinal_replays_its_recorded_receipt_exactly_once()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::command_replay::{CommittedCommandProof, CommittedCommandReply};
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::durability::market::MarketMutation;
    use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use oteryn_protocol_oteryn::market::{
        CAPABILITY_MARKET_V1, COMMAND_TYPE_MARKET, MarketReply, MarketRequest,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandView, decode_command_result, decode_wire_envelope, depot::CAPABILITY_DEPOT_V1,
    };

    let owner = SessionCommands::default();
    let mut admitted = session()?;
    // The production Market reply needs MARKET_V1 and DEPOT_V1 (market::encode_mutation_reply).
    let negotiated = [CAPABILITY_DEPOT_V1, CAPABILITY_MARKET_V1];
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &negotiated.map(|id| OfferedCapability { id, requires: &[] }),
        &negotiated,
    )
    .ok_or("Market capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(COMMAND_TYPE_MARKET)
    );
    let fence = CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(*admitted.world_id.as_bytes())?,
        game_session_id: admitted.game_session_id,
        runtime_scope: RuntimeScopeRefV1::Channel {
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
        },
        connection_generation: ConnectionGeneration::new(
            admitted.continuity.connection_generation,
        )?,
        character_lease_generation: 1,
        scope_ownership_generation: ScopeOwnershipGeneration::new(1)?,
    };
    admitted.item_fence = Some(fence);
    let command = crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
    // Market offers are UUIDv7 (market::encode_request).
    let mut offer = [7; 16];
    offer[6] = 0x70;
    offer[8] = 0x80;
    let request = MarketRequest {
        action: 7,
        definition: 0,
        offer,
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    };
    let wire = oteryn_protocol_oteryn::market::encode_request(request)
        .map_err(|error| format!("{error:?}"))?;
    let original = ClientCommandView {
        command_id: 1,
        command_type: COMMAND_TYPE_MARKET,
        payload: &wire,
    };
    let key = MarketMutation {
        command,
        request,
        definition: None,
        town: 0,
    }
    .receipt_key(fence)?;
    let reply = MarketReply {
        action: 7,
        code: 1,
        offer,
        rows: Vec::new(),
    };
    let expected = oteryn_protocol_oteryn::market::encode_reply(&reply)
        .map_err(|error| format!("{error:?}"))?;
    let proof = Arc::new(CommittedCommandProof {
        key,
        reply: CommittedCommandReply::Market(reply),
    });
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin_command(original, &admitted, 0, false),
        Ok(CommandAction::Execute)
    ));
    owner.retain_committed_receipt(&admitted, key);
    admitted.continuity.next_command_id = stream.next_command_id();
    drop(stream);

    assert!(owner.committed_receipt_for_resume(&admitted) == Some(Some(key)));
    // The resume path encodes the stored reply for the lost session's negotiated capabilities.
    let (rejected, payload) = crate::gameplay_transport::committed_reply::committed_reply_payload(
        admitted.continuity.selected_capabilities,
        &proof.reply,
    )
    .ok_or("committed Market reply")?;
    owner
        .complete_committed_receipt(&admitted, Arc::clone(&proof), rejected, &payload)
        .ok_or("first reconciliation")?;
    owner
        .complete_committed_receipt(&admitted, Arc::clone(&proof), rejected, &payload)
        .ok_or("idempotent reconciliation")?;
    owner
        .recover_trade_continuity(&mut admitted)
        .ok_or("restore continuity")?;
    assert_eq!(admitted.continuity.next_command_id, 2);
    assert!(owner.resumable(&admitted));
    // The resumed stream answers a retry of the same ordinal from the retained result.
    let mut resumed = SessionCommandStream::open(Some(&owner), &admitted).ok_or("reopen")?;
    let sequence = admitted.continuity.server_sequence;
    let Ok(CommandAction::Replay(frame, retained)) =
        resumed.begin_command(original, &admitted, sequence, false)
    else {
        return Err("the settled Market ordinal must replay its recorded receipt".into());
    };
    drop(resumed);
    assert_eq!(retained.command.command_type, COMMAND_TYPE_MARKET);
    let envelope = decode_wire_envelope(&frame)?;
    assert_eq!(envelope.server_sequence(), sequence + 1);
    let result = decode_command_result(envelope.payload())?;
    assert_eq!(result.command_id, 1);
    assert_eq!(result.status, CommandStatus::DuplicateReplay);
    assert_eq!(result.payload, expected.as_slice());
    let commands = owner.0.lock().map_err(|_| "commands")?;
    let state = commands
        .get(&admitted.game_session_id)
        .ok_or("session")?
        .lock()
        .map_err(|_| "stream")?;
    assert_eq!(
        state.ingress.retained_count(),
        1,
        "one receipt settles the ordinal once"
    );
    Ok(())
}

#[test]
fn discarded_step_recovery_fences_generation_and_uses_the_current_egress_cursor()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, encode_step_intent,
        encode_step_result,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, decode_command_result, decode_wire_envelope, encode_client_command,
    };
    // The Channel copies the reservation's successor immediately; House copies it at reply.
    for copied_next in [1, 2] {
        let owner = SessionCommands::default();
        let mut admitted = session()?;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(StepDirection::East),
            },
        )?;
        let envelope = decode_wire_envelope(&frame)?;
        stream
            .buffer_step(envelope.client_command(1)?)
            .ok_or("buffer exact original")?;
        admitted.continuity.next_command_id = copied_next;
        assert!(owner.recover_trade_continuity(&mut admitted).is_none());
        assert!(!owner.resumable(&admitted), "active stream owns its result");
        drop(stream);

        // Existing periodic egress can advance after reservation while the step waits.
        admitted.continuity.server_sequence = 11;
        let mut stale = admitted;
        stale.continuity.connection_generation = 2;
        assert!(owner.recover_trade_continuity(&mut stale).is_none());
        let mut wrong_counter = admitted;
        wrong_counter.continuity.next_command_id = 3;
        assert!(owner.recover_trade_continuity(&mut wrong_counter).is_none());
        assert!(!owner.resumable(&admitted));
        owner
            .recover_trade_continuity(&mut admitted)
            .ok_or("settle original after current egress")?;
        assert_eq!(admitted.continuity.next_command_id, 2);
        assert_eq!(admitted.continuity.server_sequence, 12);
        assert!(owner.resumable(&admitted));
        {
            let commands = owner.0.lock().map_err(|_| "commands")?;
            let state = commands
                .get(&admitted.game_session_id)
                .ok_or("session")?
                .lock()
                .map_err(|_| "ingress")?;
            assert_eq!(state.ingress.outstanding(), 0);
            assert!(state.pending_delivery.is_none());
            let retained = decode_wire_envelope(state.retained.as_deref().ok_or("retained")?)?;
            let result = decode_command_result(retained.payload())?;
            assert_eq!(retained.connection_generation(), 1);
            assert_eq!(retained.server_sequence(), 12);
            assert_eq!(result.command_id, 1);
            assert_eq!(result.status, CommandStatus::Rejected);
            assert_eq!(
                result.payload,
                encode_step_result(StepDisposition::Rejected)
            );
        }
        owner
            .recover_trade_continuity(&mut admitted)
            .ok_or("idempotent recovery")?;
        assert_eq!(admitted.continuity.server_sequence, 12);
    }
    Ok(())
}

#[test]
fn buffered_step_that_reentered_execution_keeps_an_unknown_outcome_pending()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, encode_step_intent,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, decode_wire_envelope, encode_client_command};
    let owner = SessionCommands::default();
    let mut admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id: 1,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &encode_step_intent(StepDirection::East),
        },
    )?;
    let envelope = decode_wire_envelope(&frame)?;
    stream
        .buffer_step(envelope.client_command(1)?)
        .ok_or("buffer exact original")?;
    assert!(matches!(
        stream.begin(1, 1, 0, true),
        Ok(CommandAction::Execute)
    ));
    admitted.continuity.next_command_id = stream.next_command_id();
    drop(stream);
    owner
        .recover_trade_continuity(&mut admitted)
        .ok_or("unknown continuity stays unchanged")?;
    assert_eq!(admitted.continuity.next_command_id, 2);
    assert_eq!(admitted.continuity.server_sequence, 0);
    assert!(!owner.resumable(&admitted));
    assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
    Ok(())
}

#[test]
fn session_ingress_npc_recovery_requires_the_original_inactive_reservation()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, decode_npc_intent_result};
    for disposition in [NpcIntentDisposition::Ok, NpcIntentDisposition::Rejected] {
        let owner = SessionCommands::default();
        let mut admitted = session()?;
        let original =
            crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let other =
            crate::foundation::CommandRef::new(admitted.game_session_id, CommandId::new(2)?);
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        assert!(!owner.original_terminalized(original));
        assert!(!owner.reconcilable(original));
        assert!(
            owner.complete_npc(original, disposition).is_none(),
            "active stream owns its result"
        );
        admitted.continuity.next_command_id = stream.next_command_id();
        drop(stream);
        assert!(owner.reconcilable(original));
        assert!(!owner.reconcilable(other));
        assert!(
            owner.complete_npc(other, disposition).is_none(),
            "a new command cannot consume the original"
        );
        assert!(SessionCommandStream::open(Some(&owner), &admitted).is_none());
        owner
            .complete_npc(original, disposition)
            .ok_or("original terminal verdict")?;
        assert!(owner.original_terminalized(original));
        assert!(!owner.original_terminalized(other));
        assert!(
            owner.complete_npc(original, disposition).is_none(),
            "terminalize once"
        );
        owner
            .recover_trade_continuity(&mut admitted)
            .ok_or("recovered sequence")?;
        assert_eq!(admitted.continuity.server_sequence, 1);
        assert!(owner.resumable(&admitted));
        admitted.continuity.connection_generation = 2;
        let mut resumed =
            SessionCommandStream::open(Some(&owner), &admitted).ok_or("resumed stream")?;
        let CommandAction::Replay(frame, _) = resumed
            .begin(1, 2, 1, false)
            .map_err(|_| "original replay")?
        else {
            return Err("resolved NPC command must replay".into());
        };
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
        let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
        assert_eq!(result.status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_npc_intent_result(result.payload).map_err(|error| format!("{error:?}"))?,
            disposition
        );
    }
    Ok(())
}

#[test]
fn session_ingress_logout_can_terminalize_after_retirement()
-> Result<(), Box<dyn std::error::Error>> {
    let owner = SessionCommands::default();
    let admitted = session()?;
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    // The real logout releases durable authority and retires the Channel session before
    // dispatch can encode its final result. The active stream must retain that result.
    owner.forget(admitted.game_session_id);
    let result = encode_command_result(1, 1, 1, CommandStatus::Accepted, &[1])?;
    stream
        .terminalize(1, &result)
        .ok_or("logout result after retirement")?;
    assert!(!owner.resumable(&admitted));
    Ok(())
}

#[test]
fn consumable_issued_unknown_keeps_its_wire_and_replays_only_the_proven_result()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::gameplay_transport::item_use::{ConsumableReceipt, RetainedConsumable};
    use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};

    let owner = SessionCommands::default();
    let mut admitted = session()?;
    let session = admitted.game_session_id;
    let fence = crate::durability::item_transfer::CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(*admitted.world_id.as_bytes())?,
        game_session_id: session,
        runtime_scope: crate::foundation::RuntimeScopeRefV1::Channel {
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
        },
        connection_generation: crate::foundation::ConnectionGeneration::new(1)?,
        character_lease_generation: 1,
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1)?,
    };
    let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = crate::foundation::CommandRef::new(session, CommandId::new(1)?);
    let wire = [3, 7];
    owner
        .remember_use_wire(command, &wire)
        .ok_or("remember the exact bytes")?;
    owner.set_use_receipt(
        command,
        Some(UseReceipt::Consumable(std::sync::Arc::new(
            RetainedConsumable {
                fence,
                receipt: ConsumableReceipt::KooldownAid,
            },
        ))),
    );
    assert!(owner.awaiting_use_receipt(command));
    drop(stream);
    assert!(owner.pending_reconciliation(command));
    assert!(!owner.resumable(&admitted));
    let Some((retained, bytes, UseReceipt::Consumable(receipt))) = owner
        .pending_use_receipt(session, admitted.item_fence)
        .flatten()
    else {
        return Err("lost the original consumable receipt".into());
    };
    assert!(matches!(receipt.receipt, ConsumableReceipt::KooldownAid));
    assert_eq!(receipt.fence, fence);
    assert_eq!(retained, command);
    assert_eq!(bytes, wire);
    owner
        .complete_item_use(command, UseDisposition::Committed)
        .ok_or("prove commit")?;
    owner
        .recover_trade_continuity(&mut admitted)
        .ok_or("restore continuity")?;
    assert!(owner.resumable(&admitted));
    let mut resumed = SessionCommandStream::open(Some(&owner), &admitted).ok_or("resume")?;
    let sequence = admitted.continuity.server_sequence;
    let Ok(CommandAction::Replay(frame, _)) = resumed.begin(1, 2, sequence, false) else {
        return Err("did not replay the original ordinal".into());
    };
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
    assert_eq!(result.status, CommandStatus::DuplicateReplay);
    assert_eq!(
        decode_use_result(result.payload).map_err(|e| format!("{e:?}"))?,
        UseDisposition::Committed
    );
    Ok(())
}
