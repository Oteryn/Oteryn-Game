//! Replays C15 GeneralStats payloads through the owning client UI seam.
//!
//! The payload consumer is `protocol::apply_result` / `protocol::decode_tab` in
//! `crates/client-ui/src/features/0199-cyclopedia-character/protocol.rs`; the
//! visible state is `CyclopediaCharacterPanel::result` in `state.rs`. Searches
//! also covered `crates/client-runtime/src/features/0199-cyclopedia-character/`
//! (request/codec only) and the dev-client/session snapshot and delta reducers
//! used by `tools/dev-client/src/lib.rs` (no GeneralStats payload consumer).

use super::general_stats_selection as selection;

use super::{CyclopediaCharacterPanel, Intent, apply_result, request};
use oteryn_client_runtime::{
    CommandStatus, cyclopedia_character::CharacterTab, raw_feature::GatedCommandResult,
};

#[test]
#[ignore = "requires fresh C15 node captures"]
fn e2e_c15_replays_hunt_and_offline_recovery_payloads() -> Result<(), Box<dyn std::error::Error>> {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C15 capture directory required")?;
    let path = std::path::Path::new(&directory);
    let expected = std::fs::read_to_string(path.join("c15-expected.txt"))?;
    let captures = ["c15-before.bin", "c15-after.bin", "c15-recovered.bin"];
    let expected = expected
        .lines()
        .map(|line| {
            line.split_whitespace()
                .map(str::parse::<u64>)
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    if expected.len() != 3 || expected.iter().any(|row| row.len() != 3) {
        return Err("invalid C15 expected capture".into());
    }

    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    for (name, values) in captures.into_iter().zip(expected) {
        let selected = selection::read(path, name)?;
        let result = std::fs::read_to_string(path.join(format!("{name}.result")))?;
        let mut metadata = result.split_whitespace();
        let command_id = metadata.next().ok_or("missing command ID")?.parse()?;
        let server_sequence = metadata.next().ok_or("missing server sequence")?.parse()?;
        if command_id == 0
            || server_sequence == 0
            || metadata.next() != Some("Accepted")
            || metadata.next().is_some()
        {
            return Err("invalid C15 command-result metadata".into());
        }
        let reply = GatedCommandResult {
            command_id,
            status: CommandStatus::Accepted,
            server_sequence,
            payload: std::fs::read(path.join(name))?,
        };
        panel.extensions = selected.extensions;
        if request(&mut panel, Intent::SelectTab(CharacterTab::GeneralStats)).is_none()
            || !apply_result(&mut panel, &reply)
        {
            return Err("C15 payload was not applied".into());
        }
        selection::check(&panel, selected);
        let visible = panel.result.as_deref().ok_or("missing C15 visible state")?;
        for expected in [
            format!("Experience: {}", values[0]),
            format!("Level: {}", values[1]),
            format!(
                "Stamina: {}:{:02} (hours:minutes)",
                values[2] / 60,
                values[2] % 60
            ),
        ] {
            assert!(
                visible.lines().any(|line| line == expected),
                "{expected:?} missing: {visible}"
            );
        }
    }
    Ok(())
}
