//! The Quests that moved from hand-listed documents to per-entry files keep their exact
//! World rows, NPC rows, tracks, definition hashes and journals.
//!
//! The expected text is a capture of the commit before the move, never edited by hand. With
//! `OTERYN_QUEST_CAPTURE` set to a directory the test writes `quest_entry_pilot.txt` and the
//! whole registry (`quest_registry.txt`) there instead, so two commits can be compared.

use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log, reward_callbacks,
    world_callbacks,
};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

const MOVED: [&str; 2] = [
    "oteryn:quest.authored.quarry_survey",
    "oteryn:quest.authored.windward_survey",
];

fn row(value: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_value(value)
        .map(|value| value.to_string())
        .map_err(|error| error.to_string())
}

fn capture(admits: impl Fn(&str) -> bool) -> Result<String, String> {
    let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let mut lines = Vec::new();
    for callback in world_callbacks::load()? {
        if admits(&callback.quest) {
            lines.push(format!("world {}", row(&callback)?));
        }
    }
    let mut rewards = reward_callbacks::load()?;
    // Entries follow the hand lists, so only rows that did not move keep a comparable order.
    for callback in &rewards {
        if admits(&callback.quest) && !MOVED.contains(&callback.quest.as_str()) {
            lines.push(format!("reward order {}", callback.key));
        }
    }
    rewards.sort_by(|left, right| left.key.cmp(&right.key));
    for callback in &rewards {
        if admits(&callback.quest) {
            lines.push(format!("reward {}", row(callback)?));
        }
    }
    let mut quests = BTreeSet::new();
    for track in catalogue.declared_tracks() {
        if admits(&track.quest) {
            quests.insert(track.quest.clone());
            lines.push(format!("track {track:?}"));
        }
    }
    for quest in quests {
        let hash = catalogue.definition_hash(&quest).ok_or("definition")?;
        let mut hex = String::new();
        for byte in hash {
            write!(hex, "{byte:02x}").map_err(|error| error.to_string())?;
        }
        lines.push(format!("definition {quest} {hex}"));
    }
    for journal in load_embedded_quest_log(&state)?.content.active().quests() {
        if admits(&journal.key) {
            lines.push(format!("journal {journal:?}"));
        }
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

#[test]
fn moved_quests_equal_the_capture_before_the_move() -> Result<(), String> {
    let moved = capture(|quest| MOVED.contains(&quest))?;
    if let Some(directory) = std::env::var_os("OTERYN_QUEST_CAPTURE") {
        let directory = Path::new(&directory);
        for (name, text) in [
            ("quest_entry_pilot.txt", moved),
            ("quest_registry.txt", capture(|_| true)?),
        ] {
            std::fs::write(directory.join(name), text).map_err(|error| error.to_string())?;
        }
        return Ok(());
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/quest_entry_pilot.txt"
    );
    let expected = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    assert_eq!(moved, expected);
    Ok(())
}
