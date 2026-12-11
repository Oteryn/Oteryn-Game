use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::{ClientCommandView, weapon_proficiency_receipt::Request};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let Some(request) = Request::decode(command.payload) else {
        return Dispatch::Reply(CommandStatus::Rejected, Vec::new());
    };
    match authority
        .weapon_proficiency_receipt_query(*admitted, request)
        .await
    {
        Some(payload) => Dispatch::Reply(CommandStatus::Accepted, payload),
        None => Dispatch::Reply(CommandStatus::Rejected, Vec::new()),
    }
}
