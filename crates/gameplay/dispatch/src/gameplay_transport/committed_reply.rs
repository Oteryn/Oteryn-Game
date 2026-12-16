//! Map each storage owner's committed outcome through its live reply encoder.
use super::capabilities::SelectedCapabilities;
use crate::durability::command_replay::CommittedCommandReply;

pub(super) fn committed_reply_payload(
    selected: SelectedCapabilities,
    reply: &CommittedCommandReply,
) -> Option<(bool, Vec<u8>)> {
    match reply {
        CommittedCommandReply::Market(reply) => {
            super::market::encode_mutation_reply(selected, reply).map(|payload| (false, payload))
        }
        CommittedCommandReply::WorldEvent(payload) => Some((false, payload.clone())),
        CommittedCommandReply::TeamFinder(accepted) => Some((!*accepted, Vec::new())),
    }
}
