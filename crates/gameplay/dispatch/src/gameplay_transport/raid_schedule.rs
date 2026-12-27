use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::raid_schedule::{
    COMMAND_TYPE_RAID_NOTICE_ACK, COMMAND_TYPE_RAID_SCHEDULE_QUERY, COMMAND_TYPE_RAID_SUBSCRIBE,
    decode_raid_notice_ack, decode_raid_schedule_query, decode_raid_subscribe,
    encode_raid_schedule_state,
};
pub(super) type Reply = Option<Result<Vec<u8>, ()>>;
pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: ClientCommandView<'_>,
) -> Reply {
    let result = match command.command_type {
        COMMAND_TYPE_RAID_SCHEDULE_QUERY => {
            if decode_raid_schedule_query(command.payload).is_err() {
                return Some(Err(()));
            }
            return authority
                .raid_schedule(UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                })
                .await;
        }
        COMMAND_TYPE_RAID_SUBSCRIBE => decode_raid_subscribe(command.payload)
            .ok()
            .and_then(|subscribed| authority.set_raid_subscription(admitted, subscribed)),
        COMMAND_TYPE_RAID_NOTICE_ACK => decode_raid_notice_ack(command.payload)
            .ok()
            .and_then(|revision| authority.acknowledge_delivered_raid_notice(admitted, revision)),
        _ => None,
    };
    Some(result.map(|value| vec![u8::from(value)]).ok_or(()))
}
pub(super) async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Reply {
    let Some(fence) = command.item_fence else {
        return Some(Err(()));
    };
    if fence.game_session_id != command.game_session_id
        || fence.runtime_scope
            != crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id)
    {
        return Some(Err(()));
    }
    match owner.root.query_raid_schedule(owner.channel_id).await {
        Ok(state) => encode_raid_schedule_state(&state).ok().map(Ok),
        Err(_) => None,
    }
}
