use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::daily_boost::DailyBoostReply;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    reply(
        authority
            .daily_boost_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await,
    )
}

fn reply(result: DailyBoostReply) -> Dispatch {
    match result {
        DailyBoostReply::Payload(bytes) => {
            Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
        }
        DailyBoostReply::Busy => Dispatch::Reply(
            crate::foundation::CommandStatus::Rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        ),
        DailyBoostReply::Rejected => Dispatch::Unregistered,
        DailyBoostReply::Unavailable => {
            Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
        }
    }
}

#[test]
fn daily_boost_query_failure_keeps_the_command_stream_open() {
    use crate::foundation::CommandStatus;
    assert!(
        matches!(reply(DailyBoostReply::Unavailable), Dispatch::Reply(CommandStatus::Rejected, payload) if payload.is_empty())
    );
    assert!(
        matches!(reply(DailyBoostReply::Busy), Dispatch::Reply(CommandStatus::Rejected, payload) if payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL)
    );
}
