//! Replay the GeneralStats panel using the live pre-death, post-death and relog replies.

use super::*;
use oteryn_client_runtime::{
    CommandStatus, cyclopedia_character::CharacterTab, raw_feature::GatedCommandResult,
};

#[test]
fn e2e_c20a_replays_death_experience_payloads() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20a capture required")?;
    let path = std::path::Path::new(&directory).join("c20a-general-stats.json");
    type Capture = (bool, (u32, u32, Vec<u8>), Vec<u8>);
    let captures: [Capture; 3] = serde_json::from_reader(std::fs::File::open(path)?)?;
    let mut prior = (0, 0);
    for (index, ((vocation, command, frame), (xp, level))) in captures
        .into_iter()
        .zip([(9300, 10), (8370, 9), (8370, 9)])
        .enumerate()
    {
        use oteryn_protocol_oteryn::{
            Direction, MessageType, decode_command_result, decode_wire_envelope,
        };
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ServerToClient, true)?;
        assert_eq!(envelope.message_type(), MessageType::CommandResult);
        let result = decode_command_result(envelope.payload())?;
        let server_sequence = envelope.server_sequence();
        assert!(result.command_id > 0 && server_sequence > 0);
        if index == 1 {
            assert!(result.command_id > prior.0 && server_sequence > prior.1);
        }
        prior = (result.command_id, server_sequence);
        assert_eq!(result.status, CommandStatus::Accepted);
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            limit: 1,
            extensions: TabExtensions {
                vocation,
                death_details: false,
            },
            ..Default::default()
        };
        let request = request(&mut panel, Intent::SelectTab(CharacterTab::GeneralStats))
            .ok_or("GeneralStats request missing")?;
        assert_eq!((request.capability, request.kind, request.payload), command);
        let reply = GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence,
            payload: result.payload.to_vec(),
        };
        assert!(apply_result(&mut panel, &reply));
        let cards = overview_cards(&panel);
        for (label, expected) in [("Experience", xp), ("Level", level)] {
            let values: Vec<_> = cards.iter().filter(|(name, _)| *name == label).collect();
            assert_eq!(values.len(), 1, "expected exactly one {label} card");
            assert_eq!(values[0].1, expected.to_string());
        }
    }
    Ok(())
}
