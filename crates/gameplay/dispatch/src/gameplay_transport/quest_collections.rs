//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1};
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;

pub(super) async fn after_reward(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    after_inventory_change(owner, actor, command, false).await
}

pub(super) async fn after_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    // Named Houses use an Instance fence, but retain the original Channel actor.
    // Their durable item receipts cannot drive the non-House quest writer.
    // The matching resident and lease remain available during receipt recovery.
    if let Some(fence) = command.item_fence
        && fence.game_session_id == command.game_session_id
        && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
        && owner
            .runtime
            .lock()
            .await
            .house_actor_state(actor, command.game_session_id)
            .is_ok_and(|state| {
                state.scope == fence.runtime_scope
                    && state.generation == fence.scope_ownership_generation
                    && state.lease.generation() == fence.character_lease_generation
                    && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            })
    {
        return true;
    }
    // The inventory receipt is already committed. Do not park the command between that write
    // and its fenced quest consequences; a refused transition is owed to the refresh worker.
    after_inventory_change(owner, actor, command, false).await
}

async fn after_inventory_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    park_on_busy: bool,
) -> bool {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return true;
    };
    let Some(bindings) = catalogue.authored_bindings() else {
        return true;
    };
    let keys: Vec<_> = {
        let Ok(sessions) = owner.states.quest_sessions.lock() else {
            return false;
        };
        let Some(copy) = sessions
            .get(&command.game_session_id)
            .and_then(|state| state.copy.as_ref())
        else {
            return false;
        };
        bindings
            .quests
            .iter()
            .flat_map(|quest| &quest.stages)
            .filter_map(|stage| {
                let Trigger::Collect { collection } = &stage.trigger else {
                    return None;
                };
                let active = collection.storage.iter().all(|guard| {
                    catalogue.track(&guard.track).is_some_and(|track| {
                        let value = copy
                            .tracks()
                            .get(&guard.track)
                            .copied()
                            .unwrap_or(track.initial);
                        (guard.minimum..=guard.maximum).contains(&value)
                    })
                });
                if active {
                    Some(collection.key.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    super::quest_stage_events::commit_keys(owner, actor, command, keys, park_on_busy).await
}
