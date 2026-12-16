//! World event command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if oteryn_protocol_oteryn::world_event::decode_world_event_query(command.payload).is_ok()
        && let (Some(commands), Some(fence), Ok(id)) = (
            authority.session_commands(),
            admitted.item_fence,
            crate::foundation::CommandId::new(command.command_id),
        )
    {
        use crate::durability::command_replay::{CommittedCommandFamily, CommittedCommandKey};
        commands.retain_committed_receipt(admitted, CommittedCommandKey {
            command: crate::foundation::CommandRef::new(admitted.game_session_id, id),
            fence,
            family: CommittedCommandFamily::WorldEvent,
        });
    }
    Some({
        match transport::world_event::dispatch(
            authority,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command.command_id,
                item_fence: admitted.item_fence,
            },
            command.payload,
        )
        .await
        {
            Some(Ok(bytes)) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes),
            Some(Err(())) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
            }
            None => return None,
        }
    })
}
