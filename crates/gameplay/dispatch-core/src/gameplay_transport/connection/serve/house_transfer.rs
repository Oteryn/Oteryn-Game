//! Core part of `gameplay_transport::connection::serve::house_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER;
use oteryn_protocol_oteryn::house_transfer::HouseTransferRefusal;

/// Fill rejections produced before the transfer owner runs, or by an authority
/// that still returns the original empty refusal.
pub fn refusal_payload(
    command_type: u32,
    selected: bool,
    status: CommandStatus,
    payload: &[u8],
) -> Option<[u8; 2]> {
    (command_type == COMMAND_TYPE_HOUSE_TRANSFER
        && status == CommandStatus::Rejected
        && payload.is_empty())
    .then(|| {
        if selected {
            HouseTransferRefusal::Unavailable
        } else {
            HouseTransferRefusal::CapabilityRequired
        }
        .encode()
    })
}
