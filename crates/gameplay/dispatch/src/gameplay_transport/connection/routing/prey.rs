use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::{ClientCommandView, refusal_detail::append_command_refusal_detail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .prey_command_detailed(*admitted, command.command_id, command.payload)
            .await
        {
            Ok(transport::guild_intent::GuildReply::Payload(bytes)) => Dispatch::Guild(bytes),
            Ok(transport::guild_intent::GuildReply::Rejected) => Dispatch::Unregistered,
            Ok(transport::guild_intent::GuildReply::Unavailable) => return None,
            Err(reason) => {
                let mut payload = Vec::new();
                append_command_refusal_detail(
                    &mut payload,
                    admitted.continuity.selected_capabilities.as_slice(),
                    reason,
                );
                if payload.is_empty() {
                    Dispatch::Unregistered
                } else {
                    Dispatch::Reply(CommandStatus::Rejected, payload)
                }
            }
        },
    )
}
