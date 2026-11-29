use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use oteryn_protocol_oteryn::raid_schedule::encode_raid_schedule_state;

pub(super) type Reply = Option<Result<Vec<u8>, ()>>;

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
