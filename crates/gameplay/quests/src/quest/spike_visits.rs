//! Crystal keeps mushroom sites and undercover contacts in process-local Lua tables.
//! Persist a process marker in the ordinary fenced track so aborted interactions and
//! replayed commands retain the same atomicity as the associated progress counter.
use crate::quest::rule_bindings::WORLD;
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

const PREFIX: &str = WORLD.spike_prefix;
static RUN: LazyLock<i64> = LazyLock::new(|| {
    // Zero is the initial value and one is the historical boolean representation.
    let nonce = RandomState::new().hash_one("spike visits");
    ((nonce >> 1) as i64).max(2)
});

pub fn is_visit(track: &str) -> bool {
    track.strip_prefix(PREFIX).is_some_and(|suffix| {
        suffix.starts_with(WORLD.mushroom) || suffix.starts_with(WORLD.undercover)
    })
}

/// Identifies this process in the immutable receipt of a committed visit.
pub fn run_marker() -> i64 {
    *RUN
}

/// Value seen by the donor's boolean visit guard.
pub fn observed(track: &str, stored: i64) -> i64 {
    if is_visit(track) {
        i64::from(stored == *RUN)
    } else {
        stored
    }
}

pub(super) fn record(track: &str, value: i64) -> i64 {
    if value == 1 && is_visit(track) {
        *RUN
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_server_run_owns_a_visit() {
        for suffix in ["middle_mushroom/32163-32711-11", "undercover/a_wyrm"] {
            let track = format!("{PREFIX}{suffix}");
            let current = record(&track, 1);
            assert_eq!(observed(&track, current), 1);
            assert_eq!(observed(&track, current - 1), 0);
            assert_eq!(observed(&track, 1), 0);
            assert_eq!(observed(&track, 0), 0);
        }
    }
}
