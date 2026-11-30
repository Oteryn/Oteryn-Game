//! Replay the recorded S07 modal exchange through the production panel reducer.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_protocol_oteryn::{
    Direction, MessageType, decode_command_result, decode_wire_envelope, world_object,
};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn read<const N: usize>(input: &mut &[u8]) -> TestResult<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn capture(
    path: &Path,
    expected_count: usize,
    digest: &str,
) -> TestResult<([u8; 16], Vec<GatedCommandResult>)> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(8 * 1024 * 1024 + 54)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 8 * 1024 * 1024 + 53 {
        return Err("oversize S07 recording".into());
    }
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(actual, digest);
    let mut input = bytes.as_slice();
    assert_eq!(&read::<5>(&mut input)?, b"S07F1");
    let session = read::<16>(&mut input)?;
    assert_ne!(session, [0; 16]);
    let mut sequence = u64::from_le_bytes(read(&mut input)?);
    let mut command = u64::from_le_bytes(read(&mut input)?);
    let final_command = u64::from_le_bytes(read(&mut input)?);
    let final_sequence = u64::from_le_bytes(read(&mut input)?);
    let mut generation = None;
    let mut replies = Vec::new();

    while !input.is_empty() {
        let size = usize::try_from(u32::from_le_bytes(read(&mut input)?))?;
        let (frame, rest) = input.split_at_checked(size).ok_or("truncated S07 frame")?;
        input = rest;
        let wire = decode_wire_envelope(frame).map_err(|error| format!("{error:?}"))?;
        wire.validate(Direction::ServerToClient, true)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            *generation.get_or_insert(wire.connection_generation()),
            wire.connection_generation()
        );
        if wire.message_type() == MessageType::LivenessProbe {
            continue;
        }
        sequence = sequence.checked_add(1).ok_or("S07 sequence overflow")?;
        assert_eq!(wire.server_sequence(), sequence);
        match wire.message_type() {
            MessageType::StateDelta => {}
            MessageType::CommandResult => {
                let reply =
                    decode_command_result(wire.payload()).map_err(|error| format!("{error:?}"))?;
                assert_eq!(reply.command_id, command);
                assert_eq!(reply.status, CommandStatus::Accepted);
                replies.push(GatedCommandResult {
                    command_id: command,
                    status: reply.status,
                    server_sequence: sequence,
                    payload: reply.payload.to_vec(),
                });
                command = command.checked_add(1).ok_or("S07 command overflow")?;
            }
            kind => return Err(format!("unexpected S07 frame {kind:?}").into()),
        }
    }
    assert_eq!(sequence, final_sequence);
    assert_eq!(command.checked_sub(1), Some(final_command));
    assert_eq!(replies.len(), expected_count);
    Ok((session, replies))
}

fn use_outcome(result: &GatedCommandResult) -> TestResult<world_object::UseDisposition> {
    world_object::decode_use_result_with_gate(&result.payload)
        .map(|(disposition, _)| disposition)
        .map_err(|error| format!("invalid S07 Use reply: {error:?}").into())
}

#[test]
#[ignore = "requires original frames from the live S07 row"]
fn e2e_s07_replays_fixed_pillow_modal() -> TestResult {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing S07 capture directory")?;
    let root = Path::new(&root).join("s07");
    let sleep_sha = std::env::var("S07_SLEEP_CAPTURE_SHA")?;
    let (owner, sleep) = capture(&root.join("s07-pillow-sleep.frames"), 4, &sleep_sha)?;
    let occupied_sha = std::env::var("S07_OCCUPIED_CAPTURE_SHA")?;
    let (peer, occupied) = capture(&root.join("s07-pillow-occupied.frames"), 2, &occupied_sha)?;
    assert_ne!(owner, peer);
    assert_eq!(
        use_outcome(&sleep[1])?,
        world_object::UseDisposition::BedChooseSkill
    );
    assert_eq!(
        use_outcome(&occupied[1])?,
        world_object::UseDisposition::BedOccupied
    );

    let mut panel = Panel {
        selected: true,
        defaults: true,
        ..Panel::default()
    };
    query(&mut panel).ok_or("S07 modal opt-in")?;
    assert!(apply_result(&mut panel, &sleep[0]));
    assert!(panel.active.is_none());
    query(&mut panel).ok_or("S07 modal query")?;
    assert!(apply_result(&mut panel, &sleep[2]));
    assert_eq!(
        panel_text(&panel),
        "Choose a Skill\r\nPlease choose a skill for offline training:\r\n"
    );
    let dialog = panel.active.as_ref().ok_or("missing S07 modal")?;
    assert!(
        dialog
            .choices
            .iter()
            .map(|(id, _)| *id)
            .eq([4, 2, 5, 1, 6, 3])
    );
    assert_eq!(dialog.choices[4].1, "Magic Level and Shielding");
    let selected = Answer {
        dialog_id: dialog.id,
        button_id: keyboard_button(&panel, false).ok_or("missing S07 default button")?,
        choice_id: Some(6),
    };
    assert_eq!(selected.button_id, 1);
    answer(&mut panel, selected).ok_or("S07 modal answer")?;
    assert!(apply_result(&mut panel, &sleep[3]));
    assert!(panel.logged_out);
    assert!(panel.active.is_none());

    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    query(&mut panel).ok_or("S07 peer modal opt-in")?;
    assert!(apply_result(&mut panel, &occupied[0]));
    assert!(panel.active.is_none());
    assert!(!panel.logged_out);
    Ok(())
}
