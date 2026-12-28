//! A durable action that runs `committed_actions::advance` persists quest
//! transitions and advances the character root revision. Every dispatch caller
//! must hold the revision slot across it and forget the cached cursor after it,
//! or the next queued writer fences on a stale revision.
#![allow(clippy::expect_used)]

#[path = "../../../../tools/architecture-check/src/dispatch_packages.rs"]
mod dispatch_packages;

use std::path::{Path, PathBuf};

/// The durable entry points that reach `committed_actions::advance`.
const ENTRY_POINTS: [&str; 3] = [
    "commit_daily_reward_claim",
    "hireling_stash_conversion",
    "stash_container",
];

fn sources(root: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).expect("source directory");
            pending.extend(entries.map(|entry| entry.expect("source entry").path()));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text = std::fs::read_to_string(&path).expect("source file");
            found.push((path, text.split_whitespace().collect()));
        }
    }
    found
}

#[test]
fn committed_action_callers_hold_and_reset_the_revision_slot() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let advances: usize = sources(&manifest.join("../durability/src"))
        .iter()
        .map(|(_, text)| text.matches("committed_actions::advance(").count())
        .sum();
    assert_eq!(
        advances, 3,
        "a new committed_actions::advance call site needs its entry point in ENTRY_POINTS"
    );
    // Test fixtures drive the durable owner directly; only runtime callers hold the slot.
    let dispatch: Vec<_> = dispatch_packages::dispatch_packages(&manifest.join(".."))
        .expect("dispatch packages")
        .iter()
        .flat_map(|package| sources(&package.join("src")))
        .filter(|(path, _)| {
            let path = path.to_string_lossy();
            !path.contains("postgres_tests")
                && !path.contains("lifted_tests")
                && !path.ends_with("_tests.rs")
        })
        .collect();
    for name in ENTRY_POINTS {
        let call = format!(".root.{name}(");
        let callers: Vec<_> = dispatch
            .iter()
            .filter(|(_, text)| text.contains(&call))
            .collect();
        assert!(!callers.is_empty(), "no dispatch caller of {name}");
        for (path, text) in callers {
            assert!(
                text.contains("revision_sequencer.acquire(")
                    && text.contains("slot.observe_committed_action();"),
                "{} calls {name} without resetting the revision slot",
                path.display()
            );
        }
    }
}
