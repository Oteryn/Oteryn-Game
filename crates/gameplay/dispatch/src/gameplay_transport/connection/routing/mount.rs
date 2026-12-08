use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority, UseCommand};
use super::Dispatch;
use oteryn_protocol_oteryn::{
    ClientCommandView, CommandStatus, refusal_detail::append_command_refusal_detail,
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let result = crate::gameplay_transport::appearance_change::dispatch_mount(
        authority,
        actor,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: command.command_id,
            item_fence: admitted.item_fence,
        },
        command.payload,
    )
    .await;
    let mut payload = Vec::new();
    let status = match result {
        Ok(()) => CommandStatus::Accepted,
        Err(detail) => {
            append_command_refusal_detail(
                &mut payload,
                admitted.continuity.selected_capabilities.as_slice(),
                detail,
            );
            CommandStatus::Rejected
        }
    };
    Dispatch::Reply(status, payload)
}
