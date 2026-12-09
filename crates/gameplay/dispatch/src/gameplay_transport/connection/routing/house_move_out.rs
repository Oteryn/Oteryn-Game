//! House move out command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, refusal_detail::append_command_refusal_detail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if command.command_type == oteryn_protocol_oteryn::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT {
        super::receipt::remember_house_guild_command(authority, admitted, command)?;
    }
    Some({
        match authority
            .house_move_out_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
        {
            transport::house_move_out::HouseMoveOutReply::Payload(bytes) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            transport::house_move_out::HouseMoveOutReply::Rejected(reason) => {
                let mut bytes = Vec::new();
                append_command_refusal_detail(
                    &mut bytes,
                    admitted.continuity.selected_capabilities.as_slice(),
                    reason,
                );
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, bytes)
            }
            transport::house_move_out::HouseMoveOutReply::Unavailable => {
                return None;
            }
        }
    })
}
