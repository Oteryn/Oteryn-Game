//! Core part of `gameplay_transport::stash`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod commit_fault;

use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::stash::*;
use oteryn_protocol_oteryn::world_interaction::WorldInteractionWireError;

pub fn rejected_reply(page: u32) -> StashReply {
    StashReply {
        outcome: StashOutcome::Rejected,
        stowed_quantity: 0,
        transaction: None,
        page,
        has_more: false,
        rows: Vec::new(),
    }
}

/// Encode the same typed result for world and House connections.
pub fn encode_command_reply(
    reply: &StashReply,
) -> Result<(CommandStatus, Vec<u8>), WorldInteractionWireError> {
    let payload = encode_stash_reply(reply)?;
    if decode_stash_reply(&payload)? != *reply {
        return Err(WorldInteractionWireError::Malformed);
    }
    let status = if reply.outcome == StashOutcome::Rejected && reply.transaction.is_none() {
        CommandStatus::Rejected
    } else {
        CommandStatus::Accepted
    };
    Ok((status, payload))
}
