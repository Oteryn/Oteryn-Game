//! S04c captures exact TLS application bytes and replays them through the native chat panel.

use super::*;
use full_row_s04c::{
    Action, ChatAssertions, FIRST, RELOG,
    rate::{GateCapture, RateOracle, replay_timestamp},
    speaker_name,
};
use oteryn_client_ui::chat_public_channels::{self as ui, ChatPanel};
use oteryn_dev_client::{ChatDisposition, ChatLine, WireCapture, native_session as native};
use std::path::PathBuf;

fn capture_root() -> TestResult<PathBuf> {
    Ok(std::env::var_os("S04C_CAPTURE_DIR")
        .ok_or("S04C_CAPTURE_DIR is required")?
        .into())
}

pub(super) async fn save(
    first: (WireCapture, GateCapture),
    relog: (WireCapture, GateCapture),
    row: &str,
    character: [u8; 16],
) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let root = capture_root()?.join(row);
    std::fs::create_dir(&root)?;
    let mut manifest = String::new();
    let mut write = |name: &str, bytes: &[u8]| -> TestResult {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?
            .write_all(bytes)?;
        use std::fmt::Write as _;
        for byte in Sha256::digest(bytes) {
            write!(manifest, "{byte:02x}")?;
        }
        writeln!(manifest, "  {name}")?;
        Ok(())
    };
    for (name, (capture, gates)) in [("first", first), ("relog", relog)] {
        let (server, client) = capture.finish().await?;
        write(&format!("{name}.server"), &server)?;
        write(&format!("{name}.client"), &client)?;
        write(&format!("{name}.times"), gates.bytes())?;
    }
    write("character", &character)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("SHA256SUMS"))?
        .write_all(manifest.as_bytes())?;
    evidence(&format!(
        "S04C_CAPTURE row={row} directory={}",
        root.display()
    ));
    Ok(())
}

pub(super) async fn run(clients: &SeamClients<'_>, row: &str) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(90),
        verdict::observe(full_row_s04c::journey(clients, row)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(&format!("e2e_capture scenario={row} status=CAPTURED")),
        Ok(Err(error)) => {
            evidence(&format!("S04C_GAP row={row} {error}"));
            evidence(&format!(
                "e2e_all scenario={row} status=FAIL evidence=live-chat"
            ));
        }
        Err(_) => evidence(&format!(
            "e2e_all scenario={row} status=FAIL evidence=timeout"
        )),
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    run(clients, "S04c.client").await;
}

#[test]
#[ignore = "requires a fresh S04c node-boot wire capture"]
fn e2e_s04c_public_channels_and_mute_replay() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let root = PathBuf::from(
                std::env::var_os("S04C_REPLAY_DIR").ok_or("S04C_REPLAY_DIR is required")?,
            );
            let character = std::fs::read(root.join("character"))?;
            let character = crate::foundation::CharacterId::decode(&character)?;
            let admission = native::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"offline replay bootstrap",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: native::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(2),
            };
            let mut rates = RateOracle::default();
            for (name, plan) in [("first", FIRST), ("relog", RELOG)] {
                let server = std::fs::read(root.join(format!("{name}.server")))?;
                let client = std::fs::read(root.join(format!("{name}.client")))?;
                let timestamps = std::fs::read_to_string(root.join(format!("{name}.times")))?;
                let mut timestamps = timestamps.lines();
                harness_support::replay_production_path(
                    &server,
                    &client,
                    admission,
                    async |session| {
                        let speaker = speaker_name(session.world_entities())?;
                        let mut assertion = ChatAssertions::default();
                        let mut panel = ChatPanel {
                            selected: session.selected_capabilities().contains(&259),
                            ..Default::default()
                        };
                        let mut lines = Vec::new();
                        for &action in plan {
                            if rates.skip(action) {
                                continue;
                            }
                            let control = match action {
                                Action::Open(room) => ui::Intent::Open(room),
                                Action::Close(room) => ui::Intent::Close(room),
                                Action::Speak(room, text, ..) => {
                                    panel.text = text.into();
                                    ui::Intent::Send(room)
                                }
                                Action::Burst(text) => {
                                    panel.text = text.into();
                                    ui::Intent::Send(native::ChatRoom::World)
                                }
                            };
                            let intent = ui::request(&mut panel, control)
                                .ok_or("native chat control emitted no command")?;
                            if intent != action.intent() {
                                return Err("native chat control emitted the wrong command".into());
                            }
                            let reply = session.chat(&intent).await?;
                            evidence(&format!("S04C_REPLAY_REPLY intent={intent:?} {reply:?}"));
                            let now = if action.speaks() {
                                Some(replay_timestamp(
                                    timestamps.next(),
                                    session.join_snapshot().game_session_id,
                                    reply.command_id,
                                )?)
                            } else {
                                None
                            };
                            let action = action.validate(&reply, now, &mut rates)?;
                            ui::apply_result(&mut panel, &reply);
                            assertion.expect(action, &speaker)?;
                            assertion.settle(session).await?;
                            let log = session.chat_log().ok_or("CHAT log absent in replay")?;
                            ui::replace_state(
                                &mut panel,
                                log.rooms(),
                                log.lines().cloned().collect(),
                            );
                            let rendered = ui::panel_text(&panel);
                            let expected = match action {
                                Action::Open(room) => format!("{room:?}: open"),
                                Action::Close(room) => format!("{room:?}: closed"),
                                Action::Speak(room, text, ChatDisposition::Ok, _) => {
                                    lines.push(ChatLine::Room {
                                        room,
                                        speaker_name: speaker.clone(),
                                        text: text.into(),
                                    });
                                    format!("[{room:?}] {speaker}: {text}")
                                }
                                Action::Speak(_, _, ChatDisposition::RoomNotOpen, _) => {
                                    "Open the room before speaking".into()
                                }
                                Action::Burst(_) => {
                                    return Err("burst reply was not validated".into());
                                }
                                Action::Speak(_, _, _, wait) => {
                                    format!("Wait {wait} seconds before speaking")
                                }
                            };
                            if panel.pending
                                || panel.lines != lines
                                || !rendered.lines().any(|line| line == expected)
                            {
                                return Err(format!(
                                    "native panel did not render {expected:?}: {rendered:?}"
                                )
                                .into());
                            }
                        }
                        if timestamps.next().is_some() {
                            return Err("unused captured gate timestamps".into());
                        }
                        let outcome = session.logout().await?;
                        assertion.inspect(session.take_events())?;
                        session.drain_through_logout(outcome).await?;
                        Ok(())
                    },
                )
                .await?;
            }
            Ok(())
        })
}
