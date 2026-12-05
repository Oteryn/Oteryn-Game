//! Guild command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some({
        match authority
            .guild_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
        {
            transport::guild_intent::GuildReply::Payload(bytes) => {
                // Validate this family's egress contract before retaining an accepted reply.
                if transport::guild_war::owns(command.command_type)
                    && match command.command_type {
                        oteryn_protocol_oteryn::guild_war::COMMAND_TYPE_GUILD_WAR_LIST => {
                            oteryn_protocol_oteryn::guild_war::decode_guild_war_list(&bytes).is_err()
                        }
                        _ => oteryn_protocol_oteryn::guild_war::decode_guild_war_result(&bytes)
                            .is_err(),
                    }
                {
                    return None;
                }
                Dispatch::Guild(bytes)
            }
            transport::guild_intent::GuildReply::Rejected => Dispatch::Unregistered,
            transport::guild_intent::GuildReply::Unavailable
                if matches!(command.command_type,
                    oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_QUERY
                    | oteryn_protocol_oteryn::guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY
                    | oteryn_protocol_oteryn::guild_war::COMMAND_TYPE_GUILD_WAR_LIST) =>
            {
                // A read has no uncertain command effect to reconcile. Refuse this query
                // explicitly and keep gameplay alive while the root's holder is busy.
                Dispatch::Unregistered
            }
            transport::guild_intent::GuildReply::Unavailable => return None,
        }
    })
}
