//! Live first-mount replay through the native item context action and achievement panel.
use super::*;
use oteryn_dev_client::native_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, FrameCapture};
use std::fs::OpenOptions;
use std::path::PathBuf;

const CAPTURE_FILE: &str = "w19d-sparkion.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct Capture {
    character: [u8; 16],
    incoming: Vec<(usize, Vec<u8>)>,
    outgoing: Vec<u8>,
}

fn capture_path() -> TestResult<PathBuf> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W19d requires a fresh capture directory")?;
    Ok(PathBuf::from(path).join(CAPTURE_FILE))
}

pub(super) fn save_capture(character: [u8; 16], frames: FrameCapture) -> TestResult {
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
                    let inventory = session.inventory().ok_or("W19d replay has no inventory")?;
                    let handles: Vec<_> = inventory
                        .entries
                        .iter()
                        .filter(|entry| {
                            entry.item_definition_ref == reference && entry.count.get() == 1
                        })
                        .map(|entry| entry.handle)
                        .collect();
                    let [handle] = handles.as_slice() else {
                        return Err(
                            "W19d replay requires exactly one issued Sparkion handle".into()
                        );
                    };
                    let before = session.last_server_sequence();
                    let label = world_interaction::send_framed(
                        session,
                        &Command {
                            target: Target::Item(*handle),
                            action: Action::Use,
                            selection: None,
                        },
                        true,
                    )
                    .await?;
                    if label != "Use: completed" {
                        return Err(format!("W19d UI label {label:?}").into());
                    }
                    session.service_liveness(Duration::from_millis(100)).await?;
                    let inventory = session.inventory().ok_or("W19d replay lost inventory")?;
                    if inventory
                        .entries
                        .iter()
                        .any(|entry| entry.item_definition_ref == reference)
                    {
                        return Err("W19d replay retained the consumed Sparkion handle".into());
                    }
                    let mut panel = AchievementNoticesPanel {
                        selected: true,
                        ..AchievementNoticesPanel::default()
                    };
                    for event in session.take_events() {
                        if let SessionEvent::AchievementEarned(delta) = event {
                            if delta.server_sequence <= before || delta.value.key != COWBOY {
                                return Err(format!("W19d wrong achievement {delta:?}").into());
                            }
                            reduce(&mut panel, delta.value);
                        }
                    }
                    let text = notices_panel_text(&panel);
                    if panel.recent.len() != 1
                        || !text.contains("Achievements: 1 · Total points: 1")
                        || !text.contains("Achievement earned: Natural Born Cowboy")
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
