use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, house as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2)
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let save = match wire::decode_house_acl_editor_save(command.payload) {
        Ok(save) => save,
        Err(_) => return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new())),
    };
    match authority
        .save_house_acl_editor(*admitted, command.command_id, save)
        .await?
    {
        Ok(revision) => Some(Dispatch::Reply(
            CommandStatus::Accepted,
            wire::encode_house_acl_editor_save_result(revision).ok()?,
        )),
        Err(()) => Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new())),
    }
}
