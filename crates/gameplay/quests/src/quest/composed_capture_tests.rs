//! Compares the composed Quest registry of two commits on the same content; no fixture is
//! committed, so a new Quest edits nothing here.
//!
//! With `OTERYN_QUEST_CAPTURE` set to a directory the test writes `quest_composed.txt` there: for
//! every Quest the active definition hash before and after the published mapping, then the keys of
//! the composed World and reward rows in their real order.

use super::loader::load_embedded_quest_state;
use std::path::Path;

fn hex(hash: [u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn composed_registry_captures_every_definition_hash_and_row_order() -> Result<(), String> {
    let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let runtime = catalogue
        .authored_bindings
        .as_ref()
        .ok_or("the shipped bindings are not composed")?;
    let mut lines = Vec::new();
    for (quest, hash) in &catalogue.hashes {
        let published = catalogue.definition_hash(quest).ok_or("definition hash")?;
        lines.push(format!(
            "definition {quest} {} {}",
            hex(*hash),
            hex(published)
        ));
    }
    for row in &runtime.world {
        lines.push(format!("world {}", row.key));
    }
    for row in &runtime.rewards {
        lines.push(format!("reward {}", row.key));
    }
    for quest in &runtime.source.quests {
        assert!(
            catalogue.hashes.contains_key(&quest.quest),
            "{} has no definition hash",
            quest.quest
        );
    }
    lines.push(String::new());
    if let Some(directory) = std::env::var_os("OTERYN_QUEST_CAPTURE") {
        std::fs::write(
            Path::new(&directory).join("quest_composed.txt"),
            lines.join("\n"),
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}
