use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::raid_schedule::{
    COMMAND_TYPE_RAID_NOTICE_ACK, COMMAND_TYPE_RAID_SCHEDULE_QUERY, COMMAND_TYPE_RAID_SUBSCRIBE,
    decode_raid_notice_ack, decode_raid_schedule_subscription,
};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if command.command_type == COMMAND_TYPE_RAID_SUBSCRIBE {
        let Ok(subscription) = decode_raid_schedule_subscription(command.payload) else {
            return Some(Dispatch::Reply(
                crate::foundation::CommandStatus::Rejected,
                Vec::new(),
            ));
        };
        let accepted = if subscription.enabled {
            authority.server_messages_joined(*admitted)
        } else {
            authority.server_messages_left(*admitted);
            true
        };
        return Some(Dispatch::Reply(
            if accepted {
                crate::foundation::CommandStatus::Accepted
            } else {
                crate::foundation::CommandStatus::Rejected
            },
            Vec::new(),
        ));
    }
    if command.command_type == COMMAND_TYPE_RAID_NOTICE_ACK {
        let Ok(ack) = decode_raid_notice_ack(command.payload) else {
            return Some(Dispatch::Reply(
                crate::foundation::CommandStatus::Rejected,
                Vec::new(),
            ));
        };
        return Some(Dispatch::Reply(
            if ack.revision <= admitted.continuity.server_message_revision {
                crate::foundation::CommandStatus::Accepted
            } else {
                crate::foundation::CommandStatus::Rejected
            },
            Vec::new(),
        ));
    }
    if command.command_type != COMMAND_TYPE_RAID_SCHEDULE_QUERY {
        return None;
    }
    Some(
        match transport::raid_schedule::dispatch(
            authority,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command.command_id,
                item_fence: admitted.item_fence,
            },
            command.payload,
        )
        .await
        {
            Some(Ok(bytes)) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes),
            Some(Err(())) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
            }
            None => return None,
        },
    )
}
