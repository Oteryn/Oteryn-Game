//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::ExactActorRef;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;

pub(super) use after_inventory_change as after_move;
pub(super) use after_inventory_change as after_reward;

pub(super) async fn after_inventory_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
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
    super::quest_stage_events::commit_keys(owner, actor, command, keys).await
}
