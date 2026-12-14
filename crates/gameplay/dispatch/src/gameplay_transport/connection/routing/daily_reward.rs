//! One-click v2 commands 354/355; connection dispatch enforces capability 182.
//! Payload validation and server-owned reward resolution stay with the daily owner.

use super::super::super as transport;
use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority, UseCommand};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let payload = transport::daily_reward::dispatch(
        authority,
        actor,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: command.command_id,
            item_fence: admitted.item_fence,
        },
        command.command_type,
        command.payload,
        admitted.continuity.selected_capabilities.as_slice(),
    )
    .await;
    let (status, payload) = transport::daily_reward::result(command.command_type, payload);
    Dispatch::Reply(status, payload)
}
