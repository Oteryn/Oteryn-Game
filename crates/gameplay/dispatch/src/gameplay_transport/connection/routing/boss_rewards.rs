use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .boss_rewards_command(
                *admitted,
                command.command_id,
                command.command_type,
                command.payload,
            )
            .await
        {
            GuildReply::Payload(bytes) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            GuildReply::Rejected => {
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
            }
            GuildReply::Unavailable => return None,
        },
    )
}

/// A decoded collection reply identifies the inventory mutation to publish.
pub(in super::super) fn collect_committed(command_type: u32, payload: &[u8]) -> bool {
    use oteryn_protocol_oteryn::boss_rewards::*;
    matches!(
        command_type,
        COMMAND_TYPE_BOSS_REWARD_TAKE | COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL
    ) && decode_collect_reply(payload)
        .is_ok_and(|reply| reply.status == BossRewardStatus::Ok && reply.moved > 0)
}
