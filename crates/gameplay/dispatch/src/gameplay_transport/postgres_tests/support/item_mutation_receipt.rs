//! Keep a real command reservation across a lost commit acknowledgement.
use super::{TestResult, fixture::debug};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    session_ingress::{CommandAction, SessionCommandStream},
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_wire_envelope};

pub(super) fn reserve(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    wire: &[u8],
) -> TestResult<(SessionCommandStream, CommandRef)> {
    let ingress = &owner.states.command_ingress;
    let id = admitted.continuity.next_command_id;
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(id).map_err(debug)?);
    let mut stream = SessionCommandStream::open(Some(ingress), admitted).ok_or("open ingress")?;
    assert!(matches!(
        stream.begin(
            id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false
        ),
        Ok(CommandAction::Execute)
    ));
    ingress
        .remember_use_wire(reference, wire)
        .ok_or("retained original wire")?;
    Ok((stream, reference))
}

/// Fault the PostgreSQL read boundary while an original mutation is still pending. A House move
/// asks two receipt owners, and the second read finds it when only the first one is lost, so
/// every read of this recovery is lost.
pub(super) async fn fail_recovery_read(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: &AdmittedSession,
    reference: CommandRef,
) -> TestResult {
    use std::future::Future;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

    let mut lost_reads = 0;
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    let armed = Arc::new(AtomicBool::new(true));
    let mut recovery = Box::pin(crate::durability::with_commit_transport_loss(
        Arc::clone(&armed),
        owner.recover_pending_use_receipt(lost),
    ));
    let recovered = std::future::poll_fn(|cx| {
        let answer = recovery.as_mut().poll(cx);
        lost_reads += usize::from(!armed.swap(true, Ordering::AcqRel));
        answer
    })
    .await;
    drop(recovery);
    assert_eq!(recovered, None);
    assert!(lost_reads > 0, "the actual recovery read must reach its transaction boundary");
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    Ok(())
}

pub(super) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut lost: AdmittedSession,
    reference: CommandRef,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    super::maintain_ready(owner.root).await?;
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    owner
        .recover_pending_use_receipt(&lost)
        .await
        .ok_or("recover receipt")?;
    ingress
        .recover_trade_continuity(&mut lost)
        .ok_or("recover continuity")?;
    assert!(
        ingress.resumable(&lost),
        "the receipt settles the original reservation"
    );
    {
        let mut stream = SessionCommandStream::open(Some(ingress), &lost).ok_or("resume stream")?;
        let id = reference.command_id().get();
        let sequence = lost.continuity.server_sequence;
        let Ok(CommandAction::Replay(frame, _)) =
            stream.begin(id, lost.continuity.connection_generation, sequence, false)
        else {
            return Err("the original command must replay before opening any live view".into());
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        let result = decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.status, CommandStatus::DuplicateReplay);
        assert_eq!(result.command_id, id);
        lost.continuity.server_sequence = envelope.server_sequence();
        Ok((lost, result.payload.to_vec()))
    }
}

/// Resume the owner on a replacement transport and resend the original Command 9 bytes.
pub(super) async fn resume_replay_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    wire: &[u8],
    last_applied_server_sequence: u64,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    resume_replay_command(
        owner, lost, reference,
        oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        wire, last_applied_server_sequence,
    ).await
}

pub(super) async fn resume_replay_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    command_type: u32,
    wire: &[u8],
    last_applied_server_sequence: u64,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let (resumed, replay, _) = resume_replay_command_with_snapshot(
        owner,
        lost,
        reference,
        command_type,
        wire,
        last_applied_server_sequence,
    )
    .await?;
    Ok((resumed, replay))
}

/// Resume through the production connection and retain the snapshot chunks which the
/// replacement client actually received before replaying the command.
pub(super) async fn resume_replay_command_with_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    command_type: u32,
    wire: &[u8],
    last_applied_server_sequence: u64,
) -> TestResult<(AdmittedSession, Vec<u8>, Vec<Vec<u8>>)> {
    resume_replay_command_with_pending_state(
        owner, lost, reference, command_type, wire, last_applied_server_sequence, true,
    ).await
}

pub(super) async fn resume_replay_settled_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    command_type: u32,
    wire: &[u8],
    last_applied_server_sequence: u64,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let (resumed, replay, _) = resume_replay_command_with_pending_state(
        owner, lost, reference, command_type, wire, last_applied_server_sequence, false,
    ).await?;
    Ok((resumed, replay))
}

async fn resume_replay_command_with_pending_state(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    command_type: u32,
    wire: &[u8],
    last_applied_server_sequence: u64,
    pending_on_entry: bool,
) -> TestResult<(AdmittedSession, Vec<u8>, Vec<Vec<u8>>)> {
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
    use crate::gameplay_transport::{
        connection::{
            ConnectionEnd, ConnectionIdentifiers, IDLE_LIVENESS, admit_frame, serve_admitted,
        },
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, encode_client_command,
        recovery::{ClientResumeValue, encode_client_resume},
    };
    use tokio::io::AsyncWriteExt;

    struct Replacement(AuthenticatedTransportRefV1);
    impl ConnectionIdentifiers for Replacement {
        fn game_session_id(&self) -> Option<GameSessionId> {
            None
        }

        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            Some(self.0)
        }
    }

    super::maintain_ready(owner.root).await?;
    assert_eq!(lost.game_session_id, reference.game_session_id());
    assert!(last_applied_server_sequence <= lost.continuity.server_sequence);
    assert_eq!(
        owner.states.command_ingress.pending_reconciliation(reference),
        pending_on_entry,
    );
    let encode_resume = |material| {
        encode_client_resume(&ClientResumeValue {
            game_session_id: lost.game_session_id,
            reconnect_material: material,
            last_applied_server_sequence,
            schema_revision: 1,
            client_build_id: "item-mutation-receipt",
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)
    };
    let invalid = super::house_transfer_fixtures::RecoverySource::token(72)?;
    let (claims, signature) = invalid.rsplit_once('.').ok_or("recovery token signature")?;
    let replacement = if signature.starts_with('A') { 'B' } else { 'A' };
    let invalid = format!("{claims}.{replacement}{}", &signature[1..]);
    let invalid_transport =
        Replacement(AuthenticatedTransportRefV1::decode(&[72; 16]).map_err(debug)?);
    let (mut rejected, _peer) = tokio::io::duplex(1 << 20);
    assert!(matches!(
        admit_frame(
            &mut rejected,
            &encode_resume(invalid.as_bytes())?,
            owner,
            &invalid_transport,
        )
        .await,
        Err(ConnectionEnd::ResumeUnavailable)
    ));
    assert_eq!(
        owner.states.command_ingress.pending_reconciliation(reference),
        pending_on_entry,
        "invalid recovery credentials must preserve the original command's pending state",
    );

    super::maintain_ready(owner.root).await?;
    let nonce = u8::try_from(lost.continuity.connection_generation)
        .ok()
        .and_then(|generation| generation.checked_add(80))
        .ok_or("replacement transport nonce")?;
    let token = super::house_transfer_fixtures::RecoverySource::token(nonce)?;
    let new_transport = Replacement(
        AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
    );
    let resume = encode_resume(token.as_bytes())?;
    let original_id = reference.command_id().get();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let frame = read_frame(&mut server).await?;
        let resumed = admit_frame(&mut server, &frame, owner, &new_transport)
            .await
            .map_err(|error| format!("replacement transport admission: {error:?}"))?;
        assert_eq!(resumed.game_session_id, lost.game_session_id);
        assert_eq!(resumed.runtime_actor, lost.runtime_actor);
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        assert_eq!(
            resumed.continuity.selected_capabilities,
            lost.continuity.selected_capabilities
        );
        assert_eq!(resumed.continuity.next_command_id, original_id + 1);
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
            return Err(format!("replacement command connection ended with {end:?}").into());
        };
        assert_eq!(current.continuity.next_command_id, original_id + 1);
        Ok::<_, Box<dyn std::error::Error>>(current)
    };
    let driving = async {
        write_frame(&mut client, &resume).await?;
        let accepted = read_frame(&mut client).await?;
        assert_eq!(
            decode_wire_envelope(&accepted)
                .map_err(debug)?
                .message_type(),
            MessageType::ServerResumeAccepted
        );
        let mut snapshot_chunks = Vec::new();
        let generation = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                snapshot_chunks.push(envelope.payload().to_vec());
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break envelope.connection_generation();
            }
        };
        assert_eq!(generation, lost.continuity.connection_generation + 1);
        let duplicate = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: original_id,
                command_type,
                payload: wire,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &duplicate).await?;
        let reply = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                assert_eq!(envelope.connection_generation(), generation);
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, original_id);
                assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                break reply.payload.to_vec();
            }
        };
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((reply, snapshot_chunks))
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await?
    .map(|(resumed, (reply, snapshot_chunks))| (resumed, reply, snapshot_chunks))
}
