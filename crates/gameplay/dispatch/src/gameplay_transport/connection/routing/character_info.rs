use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let operation = if command.command_type
        == oteryn_protocol_oteryn::character_info::COMMAND_TYPE_CHARACTER_INFO_PLACEMENT
    {
        oteryn_protocol_oteryn::character_info::decode_placement_look(command.payload)
            .map_err(|_| super::super::super::character_info::DecodeError)
    } else {
        super::super::super::character_info::decode(command.payload)
    };
    match operation {
        Ok(operation) if admitted.controller.is_some() => {
            Dispatch::CharacterInfo(authority.character_info(*admitted, operation).await)
        }
        _ => Dispatch::CharacterInfo(
            super::super::super::character_info::CharacterInfoReply::Rejected,
        ),
    }
}
