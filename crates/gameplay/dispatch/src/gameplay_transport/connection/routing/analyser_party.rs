//! Party accounting is available only with both analyser and party capabilities.
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::analyser_party::{
    CAPABILITY_ANALYSER_PARTY_INTERVAL_V1, CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
    COMMAND_TYPE_ANALYSER_PARTY_QUERY, COMMAND_TYPE_ANALYSER_PARTY_VALUATION, HuntRequest,
};
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_command_refusal_detail};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    view: &mut crate::gameplay_transport::party_command::SessionPartyView,
) -> Dispatch {
    if ![10, 42]
        .iter()
        .all(|cap| admitted.continuity.selected_capabilities.contains(*cap))
    {
        return Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new());
    }
    let required = match command.command_type {
        COMMAND_TYPE_ANALYSER_PARTY_QUERY => 10,
        COMMAND_TYPE_ANALYSER_PARTY_VALUATION => CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
        _ => CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
    };
    if !admitted.continuity.selected_capabilities.contains(required) {
        return Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new());
    }
    let Ok(request) = HuntRequest::decode(command.command_type, command.payload) else {
        return refuse(admitted, RefusalDetail::InvalidRequest);
    };
    match authority
        .analyser_party_query(
            *admitted,
            command.command_id,
            command.command_type,
            request,
            view,
        )
        .await
    {
        Ok(payload) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload),
        Err(reason) => {
            let write = crate::gameplay_transport::current_write();
            if write.has_issued_write() {
                Dispatch::Interrupted(write)
            } else {
                refuse(admitted, reason)
            }
        }
    }
}

fn refuse(admitted: &AdmittedSession, reason: RefusalDetail) -> Dispatch {
    let mut payload = Vec::new();
    append_command_refusal_detail(
        &mut payload,
        admitted.continuity.selected_capabilities.as_slice(),
        reason,
    );
    Dispatch::Reply(crate::foundation::CommandStatus::Rejected, payload)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "analyser_party/tests.rs"]
mod tests;
