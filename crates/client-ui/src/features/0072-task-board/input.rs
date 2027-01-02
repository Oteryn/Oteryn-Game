use super::TaskBoardPanel;
use std::collections::BTreeSet;

/// Use server-provided race identities behind native creature choices.
#[must_use]
pub fn creature_choices(panel: &TaskBoardPanel) -> Vec<String> {
    let mut keys = BTreeSet::new();
    keys.insert("");
    if let Some(reply) = &panel.weekly {
        for task in &reply.weekly.kills {
            keys.insert(task.race.as_str());
        }
        for offer in &reply.bounty.offers {
            keys.insert(offer.race.as_str());
        }
        if let Some(active) = &reply.bounty.active {
            keys.insert(active.race.as_str());
        }
        for slot in &reply.bounty.lists {
            keys.insert(slot.preferred.as_str());
            keys.insert(slot.unwanted.as_str());
        }
    }
    keys.into_iter().map(str::to_owned).collect()
}

#[must_use]
pub fn creature_name(key: &str) -> String {
    key.strip_prefix("oteryn:creature.")
        .unwrap_or(key)
        .replace('_', " ")
}

#[must_use]
pub fn open_key(events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0072-task-board-open", events)
}
