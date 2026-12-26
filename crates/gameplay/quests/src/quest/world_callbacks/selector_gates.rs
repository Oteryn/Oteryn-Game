//! Shared stations remain unambiguous only with disjoint gates in the same quest.
use super::Callback;

pub(super) fn disjoint(left: &Callback, right: &Callback) -> bool {
    left.quest == right.quest
        && left.storage.iter().any(|a| {
            right
                .storage
                .iter()
                .any(|b| a.track == b.track && (a.maximum < b.minimum || b.maximum < a.minimum))
        })
}

#[cfg(test)]
#[path = "selector_gates_tests.rs"]
mod tests;
