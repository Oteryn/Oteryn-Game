//! Party command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, party::COMMAND_TYPE_PARTY_QUERY};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    party_view: &mut transport::party_command::SessionPartyView,
) -> Dispatch {
    let reply = authority
        .party_command(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload,
            party_view,
        )
        .await;
    // The owner answers a refused holder request with `Unavailable`. The request repeats under
    // its own deadline; a mutation only when it never had the holder.
    if reply
        .as_deref()
        .is_some_and(transport::party_command::is_unavailable)
        && !transport::current_write().has_issued_write()
        && let Some(busy) = crate::durability::checkout_refusal_ended_attempt(
            command.command_type == COMMAND_TYPE_PARTY_QUERY,
        )
    {
        return Dispatch::Retry(busy);
    }
    match reply {
        Some(payload) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload),
        None => Dispatch::Unregistered,
    }
}
