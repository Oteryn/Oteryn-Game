//! Server-owned scheduled announcement; the player can observe, never activate it.

use crate::durability::character_progression::CharacterProgressionError;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::EVENT_SOURCES;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::stall_commit;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;

/// None is an unknown/unavailable commit: disconnect without a terminal result.
pub type Reply = Option<Result<Vec<u8>, ()>>;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_QUERY_COMMIT: std::cell::Cell<bool>;
}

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
    let query = owner.root.query_world_event(
        owner.character,
        owner.holder,
        fence,
        command.command_id,
        owner.reset_epoch,
    );
    #[cfg(any(test, feature = "test-support"))]
    let query = stall_commit(&STALL_QUERY_COMMIT, query);
    match query.await {
        Ok(bytes) => Some(Ok(bytes)),
        Err(CharacterProgressionError::Unavailable(_)) => None,
        Err(_) => Some(Err(())),
    }
}

pub fn memorial_feedback(names: &[String]) -> String {
    if names.is_empty() {
        return EVENT_SOURCES.empty.into();
    }
    let mut line = format!(
        "Golden Outfit commissioners: {}",
        names[..names.len().min(20)].join(", ")
    );
    if names.len() > 20 {
        line.push_str(", and others");
    }
    line.push('.');
    line
}
