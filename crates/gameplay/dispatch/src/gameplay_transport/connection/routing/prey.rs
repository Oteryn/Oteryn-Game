use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .prey_command(*admitted, command.command_id, command.payload)
            .await
        {
            transport::guild_intent::GuildReply::Payload(bytes) => Dispatch::Guild(bytes),
            transport::guild_intent::GuildReply::Rejected => Dispatch::Unregistered,
            transport::guild_intent::GuildReply::Unavailable => Dispatch::Guild(
                oteryn_protocol_oteryn::prey::encode_reply(&oteryn_protocol_oteryn::prey::Reply {
                    status: oteryn_protocol_oteryn::prey::STATUS_UNAVAILABLE,
                    wildcard_balance: 0,
                    slots: Vec::new(),
                    list_size: 1,
                    expansion_owned: false,
                    offered_today: Vec::new(),
                    offered_next: String::new(),
                })
                .ok()?,
            ),
        },
    )
}
