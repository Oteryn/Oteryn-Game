//! Live first-mount replay through the native item context action and achievement panel.
use super::*;
use oteryn_dev_client::native_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, FrameCapture};
use std::fs::OpenOptions;
use std::path::PathBuf;

const CAPTURE_FILE: &str = "w19d-sparkion.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct Capture {
    character: [u8; 16],
    session: [u8; 16],
    incoming: Vec<(usize, Vec<u8>)>,
    outgoing: Vec<u8>,
}

/// Locate the first logout request in the captured client stream. Publication
/// after that boundary cannot establish the immediate USE inventory change.
fn logout_offset(outgoing: &[u8]) -> TestResult<usize> {
    use oteryn_protocol_oteryn::{FrameLength, MessageType, decode_wire_envelope, logout};
    let mut remaining = outgoing;
    let mut use_id = None;
    let mut logout_start = None;
    while !remaining.is_empty() {
        let start = outgoing.len() - remaining.len();
        let prefix = remaining
            .get(..4)
            .ok_or("truncated replay command length")?;
        let end = 4 + FrameLength::from_prefix(prefix)?.get() as usize;
        let body = remaining.get(4..end).ok_or("truncated replay command")?;
        remaining = &remaining[end..];
        let envelope = decode_wire_envelope(body)?;
        if envelope.message_type() == MessageType::LivenessAck {
            continue;
        }
        let command = envelope.client_command(envelope.connection_generation())?;
        match (use_id, logout_start, command.command_type) {
            (None, None, use_wire::COMMAND_TYPE_USE_INTENT) => use_id = Some(command.command_id),
            (Some(id), None, logout::COMMAND_TYPE_LOGOUT_INTENT)
                if id.checked_add(1) == Some(command.command_id) =>
            {
                logout_start = Some(start);
            }
            _ => return Err("W19d capture must contain one USE followed by one logout".into()),
        }
    }
    logout_start.ok_or_else(|| "W19d capture is missing logout".into())
}

fn immediate_inventory_sequence(capture: &Capture) -> TestResult<u64> {
    use oteryn_protocol_oteryn::{
        MessageType, decode_state_delta, decode_wire_envelope,
        item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
    };
    let logout_start = logout_offset(&capture.outgoing)?;
    let mut publication = None;
    for (offset, frame) in &capture.incoming {
        let body = frame.get(4..).ok_or("truncated replay frame")?;
        let envelope = decode_wire_envelope(body)?;
        if envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())?.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY
        {
            if *offset > logout_start || publication.replace(envelope.server_sequence()).is_some() {
                return Err("W19d captured a late or duplicate inventory publication".into());
            }
        }
    }
    publication.ok_or_else(|| "W19d capture is missing the USE inventory publication".into())
}

fn capture_path() -> TestResult<PathBuf> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W19d requires a fresh capture directory")?;
    Ok(PathBuf::from(path).join(CAPTURE_FILE))
}

pub(super) fn save_capture(
    character: [u8; 16],
    session: [u8; 16],
    frames: FrameCapture,
) -> TestResult {
    if frames.incoming.is_empty() || frames.outgoing.is_empty() {
        return Err("W19d captured no live Sparkion exchange".into());
    }
    let path = capture_path()?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(&Capture {
        character,
        session,
        incoming: frames.incoming,
        outgoing: frames.outgoing,
    })?;
    std::io::Write::write_all(&mut file, &bytes)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    evidence(&format!("W19D_CLIENT_CAPTURE sha256={digest}"));
    Ok(())
}

#[ignore = "requires the live node-boot capture"]
#[test]
fn e2e_w19d_replays_sparkion_use_and_achievement_panel() -> TestResult {
    // The node-boot wrapper supplies the exclusive live directory and selects this test by name.
    // Normal cargo test invocations do not exercise node-boot replays.
    let Some(_) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Err("W19d live replay requires E2E_ALL_CAPTURE_DIR".into());
    };
    let replay: Capture = serde_json::from_reader(std::fs::File::open(capture_path()?)?)?;
    let publication_sequence = immediate_inventory_sequence(&replay)?;
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, SPARKION_TOKEN)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            use oteryn_dev_client::SessionEvent;
            use oteryn_dev_client::client_runtime::world_interaction::{
                self, Action, Command, Target,
            };
            use oteryn_dev_client::client_ui::achievement_notices::{
                AchievementNoticesPanel, notices_panel_text, reduce,
            };
            harness_support::replay_production_path(
                &replay.incoming,
                &replay.outgoing,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: crate::foundation::CharacterId::decode(&replay.character)?,
                    // The signed token is deliberately stripped. The transcript begins at ServerAccepted.
                    admission_material: b"offline replay",
                    client_build_id: "oteryn-dev-client/world-qualification",
                    supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: Duration::from_secs(3),
                },
                async |session| {
                    if session.join_snapshot().game_session_id.as_bytes() != &replay.session {
                        return Err("W19d replay admitted a different game session".into());
                    }
                    let inventory = session.inventory().ok_or("W19d replay has no inventory")?;
                    let tokens: Vec<_> = inventory
                        .entries
                        .iter()
                        .filter(|entry| entry.item_definition_ref == reference)
                        .collect();
                    let [token] = tokens.as_slice() else {
                        return Err(
                            "W19d replay requires exactly one issued Sparkion handle".into()
                        );
                    };
                    if token.count.get() != 1 {
                        return Err("W19d replay requires exactly one Sparkion token".into());
                    }
                    let handle = token.handle;
                    let mut expected_inventory = inventory.clone();
                    expected_inventory
                        .entries
                        .retain(|entry| entry.handle != handle);
                    let before = session.last_server_sequence();
                    let label = world_interaction::send_framed(
                        session,
                        &Command {
                            target: Target::Item(handle),
                            action: Action::Use,
                            selection: None,
                        },
                        true,
                    )
                    .await?;
                    if label != "Use: completed" {
                        return Err(format!("W19d UI label {label:?}").into());
                    }
                    let use_result_sequence = session.last_server_sequence();
                    session.service_liveness(Duration::from_millis(100)).await?;
                    let logout = session.logout().await?;
                    if logout.result
                        != Some(oteryn_dev_client::native_session::LogoutResult::Accepted)
                        || logout.status != CommandStatus::Accepted
                        || !session.take_duplicate_outcomes().is_empty()
                    {
                        return Err(
                            "W19d replay did not observe exactly one accepted logout".into()
                        );
                    }
                    if session.inventory() != Some(&expected_inventory) {
                        return Err("W19d replay changed unrelated inventory through logout".into());
                    }
                    let mut inventory_publications = 0;
                    let mut panel = AchievementNoticesPanel {
                        selected: true,
                        ..AchievementNoticesPanel::default()
                    };
                    for event in session.take_events() {
                        match event {
                            SessionEvent::Inventory(delta) => {
                                if use_result_sequence.checked_add(1) != Some(delta.server_sequence)
                                    || delta.server_sequence != publication_sequence
                                    || delta.value != expected_inventory
                                {
                                    return Err(format!(
                                        "W19d wrong inventory publication {delta:?}"
                                    )
                                    .into());
                                }
                                inventory_publications += 1;
                            }
                            SessionEvent::AchievementEarned(delta) => {
                                if delta.server_sequence <= before || delta.value.key != COWBOY {
                                    return Err(format!("W19d wrong achievement {delta:?}").into());
                                }
                                reduce(&mut panel, delta.value);
                            }
                            _ => {}
                        }
                    }
                    if inventory_publications != 1 {
                        return Err(format!(
                            "W19d saw {inventory_publications} inventory publications"
                        )
                        .into());
                    }
                    let text = notices_panel_text(&panel);
                    if panel.recent.len() != 1
                        || text
                            != concat!(
                                "Achievements: 1 · Total points: 1\r\n\r\n",
                                "Recent notices (this session, latest 32):\r\n",
                                "Achievement earned: Natural Born Cowboy\r\n",
                            )
                    {
                        return Err(
                            format!("W19d wrong rendered achievement panel {text:?}").into()
                        );
                    }
                    Ok(())
                },
            )
            .await
        })
}
