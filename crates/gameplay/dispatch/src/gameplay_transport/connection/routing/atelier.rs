use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::atelier::AtelierWireReply;
use oteryn_protocol_oteryn::{ClientCommandView, refusal_detail::append_command_refusal_detail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .atelier_command(*admitted, command.command_type, command.payload)
            .await
        {
            AtelierWireReply::Payload(bytes) | AtelierWireReply::RefusedPayload(bytes, _) => {
                Dispatch::Reply(CommandStatus::Accepted, bytes)
            }
            AtelierWireReply::RecordedRefusal(reply) => {
                Dispatch::Reply(CommandStatus::Accepted, reply.legacy)
            }
            AtelierWireReply::Rejected => Dispatch::Unregistered,
            AtelierWireReply::RejectedWithDetail(reason) => {
                let mut payload = Vec::new();
                append_command_refusal_detail(
                    &mut payload,
                    &admitted.continuity.selected_capabilities.to_vec(),
                    reason,
                );
                Dispatch::Reply(CommandStatus::Rejected, payload)
            }
            AtelierWireReply::Unavailable | AtelierWireReply::StoredUnread => return None,
        },
    )
}
