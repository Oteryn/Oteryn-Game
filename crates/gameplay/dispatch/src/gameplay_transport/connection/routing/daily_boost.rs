use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::daily_boost::DailyBoostReply;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .daily_boost_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
        {
            DailyBoostReply::Payload(bytes) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            DailyBoostReply::Busy => Dispatch::Reply(
                crate::foundation::CommandStatus::Rejected,
                oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
            ),
            DailyBoostReply::MalformedQuery => Dispatch::Reply(
                crate::foundation::CommandStatus::Rejected,
                oteryn_protocol_oteryn::daily_boost::DailyBoostRefusal::MalformedQuery.encode().to_vec(),
            ),
            DailyBoostReply::Rejected => Dispatch::Unregistered,
            DailyBoostReply::Unavailable => return None,
        },
    )
}
