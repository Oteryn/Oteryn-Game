use super::*;
use oteryn_gameplay_dispatch_core::{
    ExactActorRef, GameSessionId,
    connection::{FirstEntryOutcome, SessionContinuity},
};
use oteryn_gameplay_entities::{ChannelId, WorldId};
use std::error::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct TestTransport;
impl ConnectionTransport for TestTransport {
    async fn refuse_observer_bootstrap<S: AsyncWrite + Unpin>(
        _stream: &mut S,
        _frame: &[u8],
    ) -> Result<(), ConnectionEnd> {
        Ok(())
    }

    fn report_admission_refusal(_refusal: AdmissionRefusal) {}

    fn operator_event(_line: &str) {}

    async fn write_frame<S: AsyncWrite + Unpin>(
        stream: &mut S,
        frame: &[u8],
    ) -> std::io::Result<()> {
        crate::framing::write_frame(stream, frame).await
    }
}

const SESSION: [u8; 16] = uuid_v7(0x22);
const WORLD: [u8; 16] = uuid_v7(0x33);
const CHANNEL: [u8; 16] = uuid_v7(0x44);

const fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

fn positioned() -> Result<AdmittedSession, Box<dyn Error>> {
    let world_id = WorldId::decode(&WORLD)?;
    let channel_id = ChannelId::decode(&CHANNEL)?;
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&SESSION)?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    })
}

fn split_frames(output: &[u8]) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let mut frames = Vec::new();
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        frames.push(output[cursor + 4..cursor + 4 + length].to_vec());
        cursor += 4 + length;
    }
    Ok(frames)
}

#[tokio::test]
async fn malformed_frame_yields_protocol_error_then_close() -> Result<(), Box<dyn Error>> {
    let (mut client, mut server) = tokio::io::duplex(256);
    let admitted = positioned()?;
    let task =
        tokio::spawn(async move { hold_admitted::<TestTransport, _>(&mut server, admitted).await });

    // A zero body length is forbidden by FND-02 framing.
    client.write_all(&0_u32.to_be_bytes()).await?;
    client.shutdown().await?;
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let frames = split_frames(&output)?;
    assert_eq!(frames.len(), 1);
    let envelope = decode_wire_envelope(&frames[0])?;
    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
    assert_eq!(
        oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())?.error_code,
        FoundationProtocolError::MalformedFrame.code()
    );
    assert!(matches!(
        task.await?,
        ConnectionEnd::AdmittedThenClosed(_, FoundationProtocolError::MalformedFrame)
    ));
    Ok(())
}
