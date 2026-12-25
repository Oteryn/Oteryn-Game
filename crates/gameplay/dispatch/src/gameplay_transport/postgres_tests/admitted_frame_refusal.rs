//! A framing failure after admission carries the existing protocol refusal.
use super::TestResult;
use super::full_world_support::world_scenario;
use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
use oteryn_protocol_oteryn::{
    FoundationProtocolError, MAX_WIRE_FRAME_BYTES, MessageType, decode_protocol_error,
    decode_wire_envelope,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn admitted_connection_refuses_an_invalid_frame_length_on_the_wire() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("admitted-frame-refusal", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "admitted_frame_refusal",
        |_h,
         _request,
         _seal,
         _authority,
         world_id,
         _native,
         _world,
         _cells,
         _room,
         _pin,
         _deps,
         actor,
         _session,
         owner,
         _fence,
         admitted| {
            let (mut server, mut client) = tokio::io::duplex(1 << 22);
            let prefix = MAX_WIRE_FRAME_BYTES
                .checked_add(1)
                .ok_or("invalid frame length")?;
            client.write_u32(prefix).await?;
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            assert!(matches!(
                end,
                ConnectionEnd::AdmittedThenClosed(_, FoundationProtocolError::FrameTooLarge)
            ));
            drop(server);
            let mut refused = None;
            loop {
                let len = match client.read_u32().await {
                    Ok(len) => len,
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error) => return Err(error.into()),
                };
                let mut bytes = vec![0; usize::try_from(len)?];
                client.read_exact(&mut bytes).await?;
                let env = decode_wire_envelope(&bytes).map_err(debug)?;
                if env.message_type() == MessageType::ProtocolError {
                    assert!(refused.is_none());
                    refused = Some(
                        decode_protocol_error(env.payload())
                            .map_err(debug)?
                            .error_code,
                    );
                }
            }
            assert_eq!(refused, Some(FoundationProtocolError::FrameTooLarge.code()));
            let _ = actor;
            Ok(())
        }
    )
}
