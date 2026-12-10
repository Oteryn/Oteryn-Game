use super::*;
use crate::gameplay_transport::connection::ConnectionEnd;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payloads: &[Vec<u8>],
) -> TestResult<(Vec<UseDisposition>, AdmittedSession)> {
    exchange_with(
        &WireOwner {
            owner,
            ledger: false,
            lost_ack: false,
        },
        admitted,
        admitted.continuity.next_command_id,
        payloads,
    )
    .await
}

pub(super) async fn exchange_with(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    first_command: u64,
    payloads: &[Vec<u8>],
) -> TestResult<(Vec<UseDisposition>, AdmittedSession)> {
    let (results, end) = exchange_to_end(owner, admitted, first_command, payloads).await?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(retained) => Ok((results, retained)),
        other => Err(format!("{other:?}").into()),
    }
}

pub(super) async fn exchange_to_end(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    first_command: u64,
    payloads: &[Vec<u8>],
) -> TestResult<(Vec<UseDisposition>, ConnectionEnd)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    for (command_id, payload) in (first_command..).zip(payloads) {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: 2,
                payload,
            },
        )?;
        client
            .write_all(&u32::try_from(frame.len())?.to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
    }
    client.shutdown().await?;
    let end = crate::gameplay_transport::connection::serve_admitted(
        &mut server,
        admitted,
        owner,
        crate::gameplay_transport::connection::IDLE_LIVENESS,
    )
    .await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = 0;
    let mut results = Vec::new();
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let frame =
            crate::foundation::decode_wire_envelope(&output[cursor + 4..cursor + 4 + length])?;
        if frame.message_type() == crate::foundation::MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
            if result.command_id < admitted.continuity.next_command_id {
                assert_eq!(
                    result.status,
                    oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
                );
            }
            results.push(
                oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                    .map_err(debug)?,
            );
        }
        cursor += 4 + length;
    }
    Ok((results, end))
}
