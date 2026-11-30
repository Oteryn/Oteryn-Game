use super::super::{AdmittedSession, CommandFailure, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Result<Dispatch, CommandFailure> {
    if matches!(
        command.command_type,
        oteryn_protocol_oteryn::boss_encounter::COMMAND_TYPE_BOSS_LEVER
            | oteryn_protocol_oteryn::boss_encounter::COMMAND_TYPE_BOSS_DEFEATED
            | oteryn_protocol_oteryn::boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT
    ) {
        return authority
            .boss_activity_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
            .map(|(status, payload)| Dispatch::Reply(status, payload));
    }
    Ok(
        match authority
            .boss_cooldowns_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
        {
            GuildReply::Payload(bytes) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            GuildReply::Rejected => Dispatch::Unregistered,
            GuildReply::Unavailable => return Err(CommandFailure::new("boss_cooldowns", "OwnerOutcomeUnavailable")),
        },
    )
}
