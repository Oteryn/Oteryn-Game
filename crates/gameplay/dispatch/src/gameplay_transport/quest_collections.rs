//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::ExactActorRef;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;

pub(super) use after_inventory_change as after_move;
pub(super) use after_inventory_change as after_reward;

pub(super) async fn after_move_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) {
    complete_collections(owner, actor, command, true).await;
}

pub(super) async fn after_inventory_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) {
    complete_collections(owner, actor, command, false).await;
}

async fn complete_collections(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    replay: bool,
) {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return;
    };
    let Some(bindings) = catalogue.authored_bindings() else {
        return;
    };
    let keys: Vec<_> = {
        let Ok(sessions) = owner.states.quest_sessions.lock() else {
            return;
        };
        let Some(copy) = sessions
            .get(&command.game_session_id)
            .and_then(|state| state.copy.as_ref())
        else {
            return;
        };
        bindings
            .quests
            .iter()
            .flat_map(|quest| &quest.stages)
            .filter_map(|stage| {
                let Trigger::Collect { collection } = &stage.trigger else {
                    return None;
                };
                if replay
                    && collection
                        .items
                        .iter()
                        .all(|item| item.map_source.is_none())
                {
                    return None;
                }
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
    super::quest_stage_events::commit_keys(owner, actor, command, keys).await;
}
