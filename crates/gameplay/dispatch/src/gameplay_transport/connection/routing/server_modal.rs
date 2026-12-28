use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::{DecidedRoute as _, Dispatch};
use oteryn_protocol_oteryn::server_modal::input::{
    CAPABILITY_SERVER_MODAL_INPUT_V1, decode_answer_selected,
};
use oteryn_protocol_oteryn::server_modal::{
    self as wire, CAPABILITY_SERVER_MODAL_V1, COMMAND_TYPE_HIRELING_STORE_SELECTION,
    COMMAND_TYPE_SERVER_MODAL_ANSWER, COMMAND_TYPE_SERVER_MODAL_QUERY,
};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Dispatch {
    let valid = match command.command_type {
        COMMAND_TYPE_SERVER_MODAL_QUERY => {
            wire::decode_query(command.payload).is_ok()
                || (admitted.continuity.selected_capabilities.contains(wire::CAPABILITY_BED_RECEIPT_V1)
                    && wire::decode_bed_receipt_query(command.payload).is_some())
        }
        COMMAND_TYPE_SERVER_MODAL_ANSWER => decode_answer_selected(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_SERVER_MODAL_INPUT_V1),
            command.payload,
        )
        .is_ok(),
        COMMAND_TYPE_HIRELING_STORE_SELECTION => {
            oteryn_protocol_oteryn::store::decode_purchase_request_with_hireling(command.payload)
                .is_ok()
        }
        _ => false,
    };
    if !valid
        || !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SERVER_MODAL_V1)
    {
        return Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new());
    }
    match authority
        .server_modal_execute(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload,
        )
        .await
    {
        Some(crate::gameplay_transport::server_modal::ServerModalOutcome::Reply(reply)) => {
            Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply)
        }
        Some(crate::gameplay_transport::server_modal::ServerModalOutcome::Receipt(outcome)) => {
            outcome
                .map(|(status, payload)| Dispatch::Reply(status, payload))
                .route_if_not_issued(&mut crate::gameplay_transport::WriteState::not_issued())
                .unwrap_or(Dispatch::Reply(
                    crate::foundation::CommandStatus::Rejected,
                    Vec::new(),
                ))
        }
        Some(outcome) => Dispatch::ServerModal(outcome),
        None => Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new()),
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "server_modal/tests.rs"]
mod tests;
