//! Replay the live Paladin's first-admission inventory and quiver in the shipped panel.
use super::*;
use oteryn_dev_client::{
    CLIENT_SUPPORTED_CAPABILITIES,
    client_ui::equipment,
    native_session::{Admission, CharacterId},
};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveDestination};
use std::io::Write;

fn capture_directory() -> TestResult<std::path::PathBuf> {
    let directory = std::path::PathBuf::from(required("NODE_BOOT_C19B_CAPTURE_DIR")?);
    if !directory.symlink_metadata()?.file_type().is_dir() {
        return Err("C19b capture path must be a directory".into());
    }
    Ok(directory)
}

pub(super) fn write_capture(
    character: &[u8; 16],
    game_session: &[u8; 16],
    capture: (Vec<u8>, Vec<u8>),
    [frames, sequence]: [u64; 2],
) -> TestResult {
    let directory = capture_directory()?;
    if directory.read_dir()?.next().is_some() {
        return Err("C19b capture directory was already used".into());
    }
    let (server, commands) = capture;
    if server.is_empty() || commands.is_empty() {
        return Err("C19b missing live wire evidence".into());
    }
    let run_id = required("NODE_BOOT_C19B_RUN_ID")?;
    let boundary = format!("{run_id}\n{} {frames} {sequence}", uuid_text(game_session));
    for (name, bytes) in [
        ("character.bin", character.as_slice()),
        ("server.bin", server.as_slice()),
        ("commands.bin", commands.as_slice()),
        ("open-boundary.txt", boundary.as_bytes()),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(name))?
            .write_all(bytes)?;
    }
    evidence(&format!(
        "C19B_CAPTURE server_bytes={} command_bytes={} directory={}",
        server.len(),
        commands.len(),
        directory.display()
    ));
    Ok(())
}

#[test]
#[ignore = "requires a fresh C19b Node Boot wire capture"]
fn e2e_c19b_native_starter_replay() -> TestResult {
    let run_id = required("NODE_BOOT_C19B_RUN_ID")?;
    let directory = capture_directory()?;
    let boundary = std::fs::read_to_string(directory.join("open-boundary.txt"))?;
    let boundary = capture_boundary(&boundary, &run_id)?;
    let server = std::fs::read(directory.join("server.bin"))?;
    let commands = std::fs::read(directory.join("commands.bin"))?;
    let character = CharacterId::decode(&std::fs::read(directory.join("character.bin"))?)?;
    let (game_session, boundary) = boundary
        .split_once(' ')
        .ok_or("C19b missing capture session")?;
    let (frames, sequence) = boundary
        .split_once(' ')
        .ok_or("C19b missing open boundary")?;
    let frames: u64 = frames.parse()?;
    let sequence: u64 = sequence.parse()?;
    let index = provisioning::item_index()?;
    let quiver = provisioning::item_reference(&index, 35562)?;
    let arrows = provisioning::item_reference(&index, 3447)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(harness_support::replay_production_path(
            &server,
            &commands,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"offline-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
            async |session| {
                if uuid_text(session.join_snapshot().game_session_id.as_bytes()) != game_session {
                    return Err("C19b replay admission belongs to a different session".into());
                }
                let snapshot_sequence = session.last_server_sequence();
                if frames == 0 || sequence <= snapshot_sequence {
                    return Err("C19b empty replay admission boundary".into());
                }
                for _ in 0..frames {
                    if !session.service_one_idle_frame(Duration::from_secs(5)).await? {
                        return Err("C19b replay ended before the quiver open boundary".into());
                    }
                    full_row_c19b::check_pre_open_events(session)?;
                }
                if session.last_server_sequence() != sequence {
                    return Err("C19b replay applied a different quiver open sequence".into());
                }
                evidence(&format!("C19B_ADMISSION_DRAIN snapshot_sequence={snapshot_sequence} applied_sequence={sequence} frames={frames}"));
                let slots =
                    equipment::protocol::project(session.inventory(), session.is_selected(12));
                let slot = slots
                    .iter()
                    .find(|slot| {
                        slot.destination == ItemMoveDestination::Equipment(EquipmentSlot::RightHand)
                    })
                    .ok_or("C19b missing right slot in equipment panel")?;
                let item = slot
                    .item
                    .ok_or("C19b empty right slot in equipment panel")?;
                if item.item_definition_ref != quiver
                    || item.count.get() != 1
                    || slot.text() != format!("Right: {quiver} ×1")
                    || item.appearance_id != 35562
                {
                    return Err(format!("C19b rendered right slot: {:?}", slot.text()).into());
                }
                full_row_c19b::assert_quiver(session, item.handle, arrows).await?;
                harness_support::asserted_replay_logout(session).await?;
                Ok(())
            },
        ))?;
    evidence(
        "C19B_CLIENT_REPLAY path=equipment-slot,container-control,native-session,container-panel",
    );
    Ok(())
}

fn capture_boundary<'a>(record: &'a str, expected_run_id: &str) -> TestResult<&'a str> {
    let (run_id, boundary) = record
        .split_once('\n')
        .ok_or("C19b missing capture run ID")?;
    if expected_run_id.len() != 64
        || !expected_run_id.bytes().all(|byte| byte.is_ascii_hexdigit())
        || run_id != expected_run_id
    {
        return Err("C19b capture was not written by this invocation".into());
    }
    Ok(boundary)
}

#[test]
fn capture_boundary_rejects_an_older_invocation() -> TestResult {
    let old_run = "a".repeat(64);
    let new_run = "b".repeat(64);
    let boundary = "01934f10-7c00-7000-8000-000000000001 1 1";
    let record = format!("{old_run}\n{boundary}");
    assert_eq!(capture_boundary(&record, &old_run)?, boundary);
    assert!(capture_boundary(&record, &new_run).is_err());
    assert!(capture_boundary(boundary, &old_run).is_err());
    Ok(())
}
