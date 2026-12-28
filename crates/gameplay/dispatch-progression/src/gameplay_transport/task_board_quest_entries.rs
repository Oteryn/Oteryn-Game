//! Observe an accepted native programme or shop purchase after its receipt commits.
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner, UseCommand};
use oteryn_gameplay_quests::quest::authored_bindings::{Bindings, Trigger};
use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;
use std::collections::BTreeMap;

/// The authored steps that `action` settles for a player with the tracks `held`.
fn settled_keys(
    bindings: &Bindings,
    action: &TaskBoardAction,
    held: &BTreeMap<String, i64>,
    initial: impl Fn(&str) -> Option<i64>,
) -> Vec<String> {
    bindings
        .quests
        .iter()
        .flat_map(|quest| &quest.stages)
        .filter_map(|stage| match &stage.trigger {
            Trigger::TaskBoardUse { usage } if usage.programme.accepts(action) => Some(usage),
            _ => None,
        })
        .filter(|usage| {
            usage.storage.iter().all(|guard| {
                initial(&guard.track).is_some_and(|initial| {
                    let value = held.get(&guard.track).copied().unwrap_or(initial);
                    (guard.minimum..=guard.maximum).contains(&value)
                })
            })
        })
        .map(|usage| usage.key.clone())
        .collect()
}

pub async fn after_acceptance(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    actor: ExactActorRef,
    command: UseCommand,
    action: &TaskBoardAction,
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
        settled_keys(bindings, action, copy.tracks(), |key| {
            catalogue.track(key).map(|track| track.initial)
        })
    };
    if keys.is_empty() {
        return true;
    }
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
