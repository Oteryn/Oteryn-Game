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
#[ignore = "requires fresh node-boot captures"]
fn replays_live_m01_receipts() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("E2E_ALL_CAPTURE_DIR")?);
    let run = std::env::var("M01_CAPTURE_RUN")?;
    let batch = std::env::var("OTERYN_E2E_ROW_BATCH")?;
    let scenario = std::env::var("M01_REPLAY_SCENARIO")?;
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
