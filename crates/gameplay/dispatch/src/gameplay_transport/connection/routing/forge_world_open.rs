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
    if !selected(&admitted.continuity.selected_capabilities) {
        reply(Status::Unavailable)
    } else if Request::decode(payload).is_some() {
        reply(Status::Busy)
    } else {
        Dispatch::Unregistered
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
