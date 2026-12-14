//! Wire-frame selection shared by the timed Inspect PostgreSQL proofs.

use crate::foundation::{CommandStatus, MessageType, decode_wire_envelope};

pub(super) struct OwnedCommandResult {
    pub(super) status: CommandStatus,
    pub(super) payload: Vec<u8>,
}

pub(super) fn command_result_by_id(
    bytes: &[u8],
    expected_command_id: u64,
) -> Result<OwnedCommandResult, Box<dyn std::error::Error>> {
    let mut remaining = bytes;
    while !remaining.is_empty() {
        let length = u32::from_be_bytes(
            remaining
                .get(..4)
                .ok_or("wire result length")?
                .try_into()?,
        ) as usize;
        let frame = remaining.get(4..4 + length).ok_or("wire result frame")?;
        remaining = remaining.get(4 + length..).ok_or("wire result tail")?;
        let envelope = decode_wire_envelope(frame)?;
        if envelope.message_type() != MessageType::CommandResult {
            continue;
        }
        let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
        if result.command_id == expected_command_id {
            return Ok(OwnedCommandResult {
                status: result.status,
                payload: result.payload.to_vec(),
            });
        }
    }
    Err(format!("missing CommandResult for command {expected_command_id}").into())
}
