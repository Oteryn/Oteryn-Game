use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::forge_world_open::selected;
use oteryn_protocol_oteryn::{
    CommandStatus,
    forge_world_open::{Request, Status},
};

pub(in super::super) fn reply(status: Status) -> Dispatch {
    Dispatch::Reply(CommandStatus::Accepted, status.encode().to_vec())
}

pub(in super::super) fn refusal(admitted: AdmittedSession, payload: &[u8]) -> Dispatch {
    refusal_status(admitted, payload).map_or(Dispatch::Unregistered, reply)
}

pub(in super::super) fn refusal_status(admitted: AdmittedSession, payload: &[u8]) -> Option<Status> {
    if !selected(&admitted.continuity.selected_capabilities) {
        Some(Status::Unavailable)
    } else {
        Request::decode(payload).map(|_| Status::Busy)
    }
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    payload: &[u8],
) -> Dispatch {
    let Some(request) = Request::decode(payload) else {
        return Dispatch::Unregistered;
    };
    authority
        .forge_world_open(admitted, request)
        .await
        .map_or(Dispatch::Unregistered, reply)
}
