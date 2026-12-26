//! Observe an accepted native programme after its receipt commits.
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner, UseCommand};
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;

pub async fn after_acceptance(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return true;
    };
    let Some(bindings) = catalogue.authored_bindings() else {
        return true;
    };
    let keys = {
        let Ok(sessions) = owner.host.quest_sessions().lock() else {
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
                let Trigger::TaskBoardUse { usage } = &stage.trigger else {
                    return None;
                };
                usage
                    .storage
                    .iter()
                    .all(|guard| {
                        catalogue.track(&guard.track).is_some_and(|track| {
                            let value = copy
                                .tracks()
                                .get(&guard.track)
                                .copied()
                                .unwrap_or(track.initial);
                            (guard.minimum..=guard.maximum).contains(&value)
                        })
                    })
                    .then(|| usage.key.clone())
            })
            .collect()
    };
    // Root independently verifies this exact command's immutable native receipt.
    owner
        .host
        .commit_quest_keys(actor, command, keys, true)
        .await
}

pub fn recovery_can_complete(quest_entry_committed: bool) -> bool {
    quest_entry_committed
}

#[cfg(test)]
#[path = "g2_task_board_quest_entries_tests.rs"]
mod tests;
