use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerRefusal, decode_request, encode_snapshot};

/// A refused command carries its typed reason; an accepted command
/// answers with the refreshed tracker. An unencodable refresh is a server fault.
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    let Some(request) = decode_request(command.payload) else {
        return Some(refused(command, TrackerRefusal::Malformed));
    };
    match authority
        .cyclopedia_tracker(*admitted, command.command_type, request)
        .await
    {
        Ok(snapshot) => Some(Dispatch::Reply(
            CommandStatus::Accepted,
            encode_snapshot(&snapshot)?,
        )),
        Err(reason) => Some(refused(command, reason)),
    }
}

fn refused(command: ClientCommandView<'_>, reason: TrackerRefusal) -> Dispatch {
    crate::gameplay_transport::operator_event(&format!(
        "event=cyclopedia_tracker_refused command_type={} command_id={} reason={reason:?} source={}:{}",
        command.command_type,
        command.command_id,
        file!(),
        line!()
    ));
    Dispatch::Reply(CommandStatus::Rejected, vec![reason as u8])
}
