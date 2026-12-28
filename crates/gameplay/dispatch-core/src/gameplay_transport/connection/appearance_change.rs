//! Core part of `gameplay_transport::connection::appearance_change`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_protocol_oteryn::appearance as wire;

pub fn result(result: wire::ChangeResult) -> Option<(CommandStatus, Vec<u8>)> {
    Some((
        if matches!(result, wire::ChangeResult::Committed(_)) {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        result.encode().ok()?,
    ))
}
