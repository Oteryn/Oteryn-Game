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
        let Ok(CommandAction::Replay(frame)) =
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
