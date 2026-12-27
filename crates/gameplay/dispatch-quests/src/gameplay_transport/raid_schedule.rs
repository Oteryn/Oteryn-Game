//! Part of `gameplay_transport::raid_schedule`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_protocol_oteryn::raid_schedule::encode_raid_schedule_state;

pub type Reply = Option<Result<Vec<u8>, ()>>;

pub async fn query(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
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
