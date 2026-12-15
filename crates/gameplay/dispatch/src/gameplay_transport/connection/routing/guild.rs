//! Guild command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, refusal_detail::append_command_refusal_detail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if transport::guild_war::owns(command.command_type)
        || command.command_type == oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP
    {
        super::receipt::remember_house_guild_command(authority, admitted, command)?;
    }
    let reply = if command.command_type
        == oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP
    {
        match authority
            .guild_leadership_command(*admitted, command.command_id, command.payload)
            .await
        {
            Ok(reply) => reply,
            Err(reason) => {
                let mut bytes = Vec::new();
                append_command_refusal_detail(
                    &mut bytes,
                    admitted.continuity.selected_capabilities.as_slice(),
                    reason,
                );
                return Some(Dispatch::Reply(
                    crate::foundation::CommandStatus::Rejected,
                    bytes,
                ));
            }
        }
    } else {
        authority
            .guild_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
    };
    Some({
        match reply {
            transport::guild_intent::GuildReply::Payload(bytes) => {
                // Validate this family's egress contract before retaining an accepted reply.
                if transport::guild_war::owns(command.command_type)
                    && oteryn_protocol_oteryn::guild_war::decode_guild_war_result(&bytes).is_err()
                {
                    return None;
                }
                if command.command_type
                    == oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_TEXT_INTENT
                    && oteryn_protocol_oteryn::guild::decode_guild_intent_result(&bytes).is_err()
                {
                    return None;
                }
                Dispatch::Guild(bytes)
            }
            transport::guild_intent::GuildReply::Rejected => Dispatch::Unregistered,
            transport::guild_intent::GuildReply::Unavailable
                if matches!(
                    command.command_type,
                    oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_QUERY
                        | oteryn_protocol_oteryn::guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY
                ) =>
            {
                // A read has no uncertain command effect to reconcile. Refuse this query
                // explicitly and keep gameplay alive while the root's holder is busy.
                Dispatch::Unregistered
            }
            transport::guild_intent::GuildReply::Unavailable => return None,
        }
    })
}
