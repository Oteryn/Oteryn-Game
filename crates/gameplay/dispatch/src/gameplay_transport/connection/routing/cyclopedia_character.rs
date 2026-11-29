use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::cyclopedia_character::CyclopediaRefusal;
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_REFUSAL_V1, CharacterInfoRefusal,
};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    match authority
        .cyclopedia_character_command(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload,
        )
        .await
    {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(CyclopediaRefusal::AuthorizationDenied)
            if admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHARACTER_INFO_REFUSAL_V1) =>
        {
            Dispatch::Reply(
                CommandStatus::Rejected,
                vec![CharacterInfoRefusal::AuthorizationDenied as u8],
            )
        }
        Err(_) => Dispatch::Reply(CommandStatus::Rejected, Vec::new()),
    }
}
