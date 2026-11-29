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
        Ok(state) => {
            #[cfg(feature = "qualification-cast-evidence")]
            if state.raid_key == "raid:badger" {
                super::operator_event(&format!(
                    "event=raid_commit_snapshot session={:032x} command_id={} running={} committed_steps={} active_creatures={}",
                    u128::from_be_bytes(*command.game_session_id.as_bytes()),
                    command.command_id,
                    state.running,
                    state.committed_steps,
                    state.active_creatures,
                ));
            }
            encode_raid_schedule_state(&state).ok().map(Ok)
        }
        Err(_) => None,
    }
}
