use super::TestResult;
use super::autowalk_fixtures::{read, send};
use super::fixture::{Harness, debug};
use crate::gameplay_transport::composed_admission::HolderCheckoutProbe;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::logout::{
    COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result, encode_logout_intent,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_item_intent,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

pub(super) async fn use_watch_then_logout(
    harness: &Harness,
    client: &mut DuplexStream,
    command: u64,
    handle: ItemHandle,
    probe: &HolderCheckoutProbe,
) -> TestResult {
    send(
        client,
        command,
        COMMAND_TYPE_USE_INTENT,
        &encode_use_item_intent(handle),
    )
    .await?;
    let payload = tokio::select! {
        biased;
        contention = probe.contend_until_waiting(&harness.root) => {
            contention?;
            accepted_reply(client, command).await?
        }
        reply = accepted_reply(client, command) => {
            let disposition = decode_use_result(&reply?).map_err(debug)?;
            return Err(format!("Watch USE reached {disposition:?} before holder contention").into());
        }
    };
    assert_eq!(
        decode_use_result(&payload).map_err(debug)?,
        UseDisposition::Committed
    );
    // The direct wire fixture has no node maintenance task to replenish the holder.
    harness.root.maintain_ready_once().await?;

    send(
        client,
        command + 1,
        COMMAND_TYPE_LOGOUT_INTENT,
        &encode_logout_intent(),
    )
    .await?;
    let payload = accepted_reply(client, command + 1).await?;
    assert_eq!(
        decode_logout_result(&payload).map_err(debug)?,
        LogoutResult::Accepted
    );
    client.shutdown().await?;
    Ok(())
}

pub(super) async fn accepted_reply(client: &mut DuplexStream, command: u64) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command);
            assert_eq!(result.status, CommandStatus::Accepted);
            return Ok(result.payload.to_vec());
        }
    }
}
