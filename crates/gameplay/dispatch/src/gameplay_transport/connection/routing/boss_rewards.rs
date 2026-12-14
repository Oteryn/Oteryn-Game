use super::super::{AdmittedSession, FreshAdmissionAuthority, SessionItemView};
use super::Dispatch;
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::{ClientCommandView, boss_rewards as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: Option<&mut SessionItemView>,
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
                if matches!(
                    command.command_type,
                    wire::COMMAND_TYPE_BOSS_REWARD_TAKE
                        | wire::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL
                ) && let Some(view) = item_view
                    && wire::decode_collect_reply(&bytes).is_ok_and(|reply| reply.moved > 0)
                {
                    view.inventory_refresh_pending = true;
                }
                Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes)
            }
            GuildReply::Rejected => {
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
            }
            GuildReply::Unavailable => return None,
        },
    )
}
