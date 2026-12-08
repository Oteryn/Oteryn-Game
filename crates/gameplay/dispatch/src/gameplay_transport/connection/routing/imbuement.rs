//! Imbuement command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::gameplay_transport::{PendingCommand, WriteState};
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &Option<SessionItemView>,
) -> Option<Dispatch> {
    let ordinal = crate::foundation::CommandId::new(command.command_id).ok()?;
    authority.session_commands()?.remember_use_wire(
        crate::foundation::CommandRef::new(admitted.game_session_id, ordinal),
        command.payload,
    )?;
    Some({
        match authority
            .imbuement_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
                item_view.as_ref(),
            )
            .await
        {
            transport::imbuement::ImbuementReply::Payload(bytes) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            transport::imbuement::ImbuementReply::Rejected => Dispatch::Unregistered,
            transport::imbuement::ImbuementReply::Unavailable => {
                let reference = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    ordinal,
                );
                let retained = authority
                    .session_commands()?
                    .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
                    .flatten()
                    .is_some_and(|(pending, _, _)| pending == reference);
                if retained {
                    let pending = PendingCommand::from_wire(admitted.game_session_id, command)?;
                    Dispatch::Interrupted(WriteState::IssuedUnknown(pending))
                } else {
                    Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
                }
            }
        }
    })
}
