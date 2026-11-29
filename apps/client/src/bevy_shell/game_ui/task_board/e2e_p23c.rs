//! Replay only the live frames captured for this qualification run.
use super::{
    Kind, Tab,
    tests::{extra_click, extra_fixture},
};
use crate::combat_input::PlayCommand;
use bevy::prelude::Text;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::task_board::{TaskBoardPanel, task_board};
use oteryn_protocol_oteryn::{Direction, MessageType, decode_command_result, decode_wire_envelope};
use sha2::{Digest, Sha256};

#[test]
#[ignore = "requires the current node-boot capture"]
fn e2e_p23c_replays_hunting_task_query_and_select() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(
        std::env::var_os("OTERYN_P23C_CAPTURE_DIR")
            .ok_or("missing live Task Board capture directory")?,
    );
    let body = std::fs::read(root.join("p23c.json"))?;
    let digest: String = Sha256::digest(&body)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, std::env::var("OTERYN_P23C_CAPTURE_SHA256")?);
    let capture: serde_json::Value = serde_json::from_slice(&body)?;
    assert_eq!(
        capture["run"].as_str(),
        root.file_name().and_then(|name| name.to_str())
    );
    let session = capture["session"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("missing capture session")?;
    let commands = capture["commands"]
        .as_array()
        .ok_or("capture commands missing")?;
    assert_eq!(commands.len(), 4);
    let (mut app, mut sent, outbox) = extra_fixture(TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    })?;
    let mut previous_command = None;
    let mut previous_sequence = None;
    let mut generation = None;
    let mut views = Vec::new();
    for (index, frame) in commands.iter().enumerate() {
        match index {
            1 => extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?,
            2 => extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))?,
            _ => {}
        }
        extra_click(&mut app, |kind| {
            matches!(
                (index, kind),
                (0, Kind::Refresh)
                    | (1, Kind::Start(0))
                    | (2, Kind::OpenBounty)
                    | (3, Kind::Select(0))
            )
        })?;
        let PlayCommand::Feature(request) = sent.try_recv()? else {
            return Err("native Task Board control queued a different command".into());
        };
        assert!(
            sent.try_recv().is_err(),
            "native Task Board control queued an extra command"
        );
        let captured_request: Vec<u8> = serde_json::from_value(frame["request"].clone())?;
        assert_eq!(request.payload, captured_request);
        assert_eq!(
            frame["capability"].as_u64(),
            Some(u64::from(request.capability))
        );
        assert_eq!(frame["kind"].as_u64(), Some(u64::from(request.kind)));
        assert_eq!(request.capability, task_board::CAPABILITY_TASK_BOARD_V1);
        assert_eq!(request.kind, task_board::COMMAND_TYPE_TASK_BOARD);
        let next_command = frame["command"].as_u64().ok_or("missing command ID")?;
        let next_sequence = frame["sequence"]
            .as_u64()
            .ok_or("missing server sequence")?;
        assert_eq!(frame["session"].as_str(), Some(session));
        if let Some(previous) = previous_command {
            assert_eq!(next_command, previous + 1);
        }
        previous_command = Some(next_command);
        let mut sequence = frame["before"]
            .as_u64()
            .ok_or("missing predecessor sequence")?;
        if let Some(previous) = previous_sequence {
            assert_eq!(sequence, previous);
        }
        let frames: Vec<Vec<u8>> = serde_json::from_value(frame["frames"].clone())?;
        let (wire_request, frames) = frames.split_first().ok_or("missing wire request")?;
        let envelope = decode_wire_envelope(wire_request)?;
        envelope.validate(Direction::ClientToServer, true)?;
        assert_eq!(
            *generation.get_or_insert(envelope.connection_generation()),
            envelope.connection_generation()
        );
        if let Some(id) = envelope.client_command_session_id()? {
            let bound: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
            assert_eq!(bound, session.replace('-', ""));
        }
        let wire_request = envelope.client_command(envelope.connection_generation())?;
        assert_eq!(wire_request.command_id, next_command);
        assert_eq!(wire_request.command_type, request.kind);
        assert_eq!(wire_request.payload, request.payload);
        let (result_bytes, deltas) = frames.split_last().ok_or("empty live command capture")?;
        for (index, bytes) in frames.iter().enumerate() {
            let envelope = decode_wire_envelope(bytes)?;
            envelope.validate(Direction::ServerToClient, true)?;
            assert_eq!(
                *generation.get_or_insert(envelope.connection_generation()),
                envelope.connection_generation()
            );
            sequence += 1;
            assert_eq!(envelope.server_sequence(), sequence);
            let expected_type = if index < deltas.len() {
                MessageType::StateDelta
            } else {
                MessageType::CommandResult
            };
            assert_eq!(envelope.message_type(), expected_type);
        }
        assert_eq!(sequence, next_sequence);
        previous_sequence = Some(sequence);
        let envelope = decode_wire_envelope(result_bytes)?;
        let result = decode_command_result(envelope.payload())?;
        assert_eq!(result.command_id, next_command);
        assert_eq!(result.status, CommandStatus::Accepted);
        let expected =
            task_board::full::decode_reply(result.payload).map_err(|error| format!("{error:?}"))?;
        outbox.bevy_task_board_full_result(&GatedCommandResult {
            command_id: result.command_id,
            server_sequence: sequence,
            status: result.status,
            payload: result.payload.to_vec(),
        });
        app.update();
        assert_eq!(expected.refusal, 0);
        views.push(expected);
    }
    let [query, weekly, opened, selected] = views.as_slice() else {
        return Err("missing replay views".into());
    };
    assert!(query.bounty.active.is_none());
    assert!(!query.weekly.started);
    assert!(weekly.weekly.started);
    assert_eq!(weekly.weekly.difficulty, 0);
    assert!(!weekly.weekly.kills.is_empty());
    assert_eq!(weekly.weekly.pending_points, 0);
    assert_eq!(weekly.points, query.points);
    assert!(opened.bounty.active.is_none());
    assert_eq!(weekly.bounty.state, 0);
    assert!(weekly.bounty.offers.is_empty());
    assert_eq!(opened.bounty.state, 1);
    let offer = opened
        .bounty
        .offers
        .first()
        .ok_or("server offered no bounty")?;
    assert_eq!(selected.bounty.state, 2);
    assert_eq!(selected.bounty.selected, 1);
    assert_eq!(selected.bounty.current, 0);
    assert_eq!(selected.bounty.active.as_ref(), Some(offer));
    let expected_label = format!(
        "Active: {}: 0/{} | {} | Active",
        offer
            .race
            .strip_prefix("oteryn:creature.")
            .ok_or("unexpected race namespace")?
            .replace('_', " "),
        offer.required,
        ["Ordinary", "Silver", "Gold", "Platinum"][usize::from(offer.grade)],
    );
    let mut visible = app.world_mut().query::<&Text>();
    assert_eq!(
        visible
            .iter(app.world())
            .filter(|text| text.0 == expected_label)
            .count(),
        1
    );
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Talisman)))?;
    let expected_balance = format!("Bounty points: {}", query.bounty_points);
    assert_eq!(
        visible
            .iter(app.world())
            .filter(|text| text.0 == expected_balance)
            .count(),
        1
    );
    assert!(sent.try_recv().is_err());
    assert_eq!(selected.weekly, weekly.weekly);
    assert_eq!(
        (selected.points, selected.bounty_points),
        (query.points, query.bounty_points)
    );
    println!(
        "P23C_REPLAY verified run={}",
        root.file_name()
            .and_then(|name| name.to_str())
            .ok_or("invalid capture directory")?
    );
    Ok(())
}
