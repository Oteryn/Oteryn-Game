//! The NPCs of the Quests that moved to per-entry files keep their exact conversation lines.
//!
//! The expected text is a capture of the commit before the move, never edited by hand. With
//! `OTERYN_QUEST_CAPTURE` set to a directory the test writes `npc_entry_pilot.txt` there instead.

use oteryn_gameplay_content::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use oteryn_gameplay_entities::speech::ChatPosition;
use oteryn_gameplay_npc::npc_talk::{NpcTalkBook, TalkNpc, talk};
use std::path::Path;

const NPCS: [&str; 2] = ["oteryn:npc.neris_vale", "oteryn:npc.onfroi_day"];

#[test]
fn moved_quest_contacts_equal_the_capture_before_the_move() -> Result<(), String> {
    let catalogue = NpcDataCatalogue::load(
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let model = catalogue
        .service_model_for_project()
        .map_err(|error| format!("{error:?}"))?;
    // The boot passes every reward NPC as a native speaker.
    let book = NpcTalkBook::from_model_with_native_quests(&model, &NPCS);
    let position = ChatPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let mut lines = Vec::new();
    for key in NPCS {
        let entry = book.get(key).ok_or(key)?;
        let npcs = [TalkNpc {
            id: key,
            position,
            entry,
        }];
        let mut engaged = None;
        let greeting = talk(position, "hi", &npcs, &mut engaged).ok_or("greeting")?;
        for line in greeting.into_lines() {
            lines.push(format!(
                "{key} greet {:?}",
                entry.render_source_text(&line, "Capture")
            ));
        }
        for (name, line) in [
            ("farewell", entry.farewell()),
            ("walkaway", entry.walkaway()),
        ] {
            lines.push(format!(
                "{key} {name} {:?}",
                entry.render_source_text(line, "Capture")
            ));
        }
    }
    lines.push(String::new());
    let actual = lines.join("\n");
    if let Some(directory) = std::env::var_os("OTERYN_QUEST_CAPTURE") {
        return std::fs::write(Path::new(&directory).join("npc_entry_pilot.txt"), actual)
            .map_err(|error| error.to_string());
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/npc_entry_pilot.txt"
    );
    let expected = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    assert_eq!(actual, expected);
    Ok(())
}
