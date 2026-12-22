//! Replay the live walk receipt and exact spatial publications through native walk controls.
use oteryn_client_runtime::target_move::project;
use oteryn_client_ui::target_move::{
    ActorPosition, CommandStatus, WalkDisposition, WalkResponse, WalkState, apply, progress,
    request, view,
};
use oteryn_protocol_oteryn::target_move::CAPABILITY_TARGET_MOVE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityFields, decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_session::GatedCommandResult;

#[path = "../../qualification/e2e_all/m01_replay.rs"]
mod m01_replay;

#[test]
fn replays_live_m01_receipts() -> Result<(), Box<dyn std::error::Error>> {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return replays_synthetic_m01_receipts();
    };
    let root = std::path::PathBuf::from(root);
    let run = std::env::var("M01_CAPTURE_RUN")?;
    let batch = std::env::var("OTERYN_E2E_ROW_BATCH")?;
    // The node-boot replay runner replays only client rows.
    let scenario = std::env::var("M01_REPLAY_SCENARIO").unwrap_or_else(|_| "M01.client".into());
    let prefix = m01_replay::capture_prefix(&scenario)?;
    let header = std::fs::read_to_string(root.join(format!("{prefix}-run")))?;
    let [_, _, _, session] = header.split_ascii_whitespace().collect::<Vec<_>>()[..] else {
        return Err("malformed M01 capture identity".into());
    };
    m01_replay::replay(&root, &run, &batch, session, &scenario)?;

    let selected = std::fs::read_to_string(root.join(format!("{prefix}-capabilities")))?
        .split_ascii_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<u32>, _>>()?;
    let fields = EntityFields::selected(&selected);
    let mut state = WalkState {
        selected: selected.contains(&CAPABILITY_TARGET_MOVE_V1),
        ..WalkState::default()
    };
    let goal = ActorPosition {
        x: 32369,
        y: 32232,
        floor: 7,
    };
    assert_eq!(request(&mut state, goal), Some(goal));
    assert_eq!(view::feedback(&state), Some("Walk request pending"));
    let (_, receipt) = m01_replay::read_result(
        &std::fs::read(root.join(format!("{prefix}-autowalk")))?,
        session,
    )?;
    apply(&mut state, project(&receipt)?);
    assert!(!state.pending);
    assert_eq!(view::feedback(&state), Some("Walk request accepted"));

    let (_, next_receipt) = m01_replay::read_result(
        &std::fs::read(root.join(format!("{prefix}-return-walk")))?,
        session,
    )?;
    let mut previous_sequence = receipt.server_sequence;
    for (name, y) in m01_replay::LANDINGS
        .into_iter()
        .zip([32235, 32234, 32233, 32232])
    {
        let bytes = std::fs::read(root.join(format!("{prefix}-{name}")))?;
        let split = bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or("M01 landing header absent")?;
        let (owner, sequence) = std::str::from_utf8(&bytes[..split])?
            .split_once(' ')
            .ok_or("M01 malformed landing header")?;
        let sequence: u64 = sequence.parse()?;
        assert_eq!(owner, session);
        assert!(sequence > previous_sequence && sequence < next_receipt.server_sequence);
        let (delta, _, _) =
            decode_world_spatial_entities_delta_with_sidecar(&bytes[split + 1..], fields)
                .map_err(|error| format!("M01 landing payload: {error:?}"))?;
        let expected = ActorPosition { y, ..goal };
        assert_eq!(delta.actor_position, expected);
        progress(
            &mut state,
            delta.actor_position,
            None,
            std::time::Duration::from_millis(400),
            std::time::Instant::now(),
        );
        assert_eq!(state.last_position, Some(expected));
        assert_eq!(state.goal, (expected != goal).then_some(goal));
        previous_sequence = sequence;
    }
    assert_eq!(state.retries, 0);
    Ok(())
}

/// Without a live capture the walk controls replay synthetic accepted receipts.
fn replays_synthetic_m01_receipts() -> Result<(), Box<dyn std::error::Error>> {
    for command_id in 1..=4 {
        let response = project(&GatedCommandResult {
            command_id,
            status: CommandStatus::Accepted,
            server_sequence: command_id,
            payload: vec![8, 1],
        })?;
        assert_eq!(
            response,
            WalkResponse {
                status: CommandStatus::Accepted,
                disposition: Some(WalkDisposition::Accepted)
            }
        );
    }
    assert!(
        project(&GatedCommandResult {
            command_id: 5,
            status: CommandStatus::Accepted,
            server_sequence: 5,
            payload: vec![8, 3],
        })
        .is_err()
    );
    Ok(())
}
