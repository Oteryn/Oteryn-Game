use super::*;
use crate::play::FeatureForm;
use oteryn_session::test_support::wire as protocol;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncWriteExt, DuplexStream};

const BOSS: &str = "oteryn:boss.faceless_bane";

#[derive(Deserialize)]
struct Capture {
    session: String,
    character: [u8; 16],
    capabilities: Vec<u32>,
    initial: Vec<u8>,
    query_frames: Vec<u8>,
    lever_frames: Vec<u8>,
    logout_frames: Vec<u8>,
    query: (u32, u32),
    query_payload: Vec<u8>,
    cooldowns: (u64, u64),
    lever: (u64, u64),
    lever_request: Vec<u8>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn check_reply(
    mut frames: &[u8],
    generation: u64,
    expected: (u64, u64),
    status: CommandStatus,
) -> Result<Vec<u8>, Error> {
    let mut result = None;
    while !frames.is_empty() {
        let frame = oteryn_session::read_frame(&mut frames).await?;
        let envelope = protocol::decode_wire_envelope(&frame)?;
        envelope.validate(protocol::Direction::ServerToClient, true)?;
        assert_eq!(envelope.connection_generation(), generation);
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let reply = protocol::decode_command_result(envelope.payload())?;
            assert_eq!((reply.command_id, envelope.server_sequence()), expected);
            assert_eq!(reply.status, status);
            assert!(result.replace(reply.payload.to_vec()).is_none());
        }
    }
    result.ok_or_else(|| "W02 result missing from captured wire".into())
}

async fn expect_command(
    peer: &mut DuplexStream,
    session: protocol::GameSessionId,
    generation: u64,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), Error> {
    loop {
        let frame = oteryn_session::read_frame(peer).await?;
        let envelope = protocol::decode_wire_envelope(&frame)?;
        if envelope.message_type() == protocol::MessageType::LivenessAck {
            continue;
        }
        let command = envelope.client_command(generation)?;
        if let Some(binding) = envelope.client_command_session_id()? {
            assert_eq!(binding, session.as_bytes());
        }
        assert_eq!(
            (command.command_id, command.command_type, command.payload),
            (id, kind, payload)
        );
        return Ok(());
    }
}

#[test]
#[ignore = "requires a fresh W02 live capture and its node log provenance"]
fn e2e_w02_replays_cooldowns_and_lever_reply() -> Result<(), Error> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W02 live capture required")?;
    let bytes = std::fs::read(std::path::Path::new(&root).join("w02-exchange.json"))?;
    let capture: Capture = serde_json::from_slice(&bytes)?;
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        std::env::var("W02_CAPTURE_SHA256")?
    );
    assert_eq!(capture.session, std::env::var("W02_CAPTURE_SESSION")?);
    assert_eq!(capture.cooldowns.0.checked_add(1), Some(capture.lever.0));
    assert!(capture.cooldowns.1 > 0 && capture.cooldowns.1 < capture.lever.1);
    assert_eq!(
        capture.query,
        (
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::COMMAND_TYPE_BOSS_COOLDOWNS
        )
    );

    oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
        let (stream, mut peer) = tokio::io::duplex(4 * 1024 * 1024);
        let first = oteryn_session::read_frame(&mut capture.initial.as_slice()).await?;
        let accepted =
            protocol::decode_server_accepted(protocol::decode_wire_envelope(&first)?.payload())?;
        let session_id = accepted.game_session_id;
        let observed = hex(session_id.as_bytes());
        assert_eq!(observed, capture.session.replace('-', ""));
        let generation = accepted.connection_generation;
        let capabilities = capture.capabilities.clone();
        let character = protocol::CharacterId::decode(&capture.character)?;
        let query_reply = check_reply(
            &capture.query_frames,
            generation,
            capture.cooldowns,
            CommandStatus::Accepted,
        )
        .await?;
        let expected_snapshot = wire::decode(&query_reply).ok_or("invalid live cooldown reply")?;
        let lever_reply = check_reply(
            &capture.lever_frames,
            generation,
            capture.lever,
            CommandStatus::Rejected,
        )
        .await?;
        assert_eq!(
            wire::decode_boss_activity_reply(&lever_reply).checked()?,
            wire::BossActivityReply::Refused(wire::BossActivityRefusal::Position)
        );

        let server = tokio::spawn(async move {
            let bootstrap = oteryn_session::read_frame(&mut peer).await?;
            let envelope = protocol::decode_wire_envelope(&bootstrap)?;
            let bootstrap = envelope.client_bootstrap()?;
            assert_eq!(bootstrap.supported_capabilities, capture.capabilities);
            peer.write_all(&capture.initial).await?;
            expect_command(
                &mut peer,
                session_id,
                generation,
                capture.cooldowns.0,
                capture.query.1,
                &capture.query_payload,
            )
            .await?;
            peer.write_all(&capture.query_frames).await?;
            expect_command(
                &mut peer,
                session_id,
                generation,
                capture.lever.0,
                wire::COMMAND_TYPE_BOSS_LEVER,
                &capture.lever_request,
            )
            .await?;
            peer.write_all(&capture.lever_frames).await?;
            expect_command(
                &mut peer,
                session_id,
                generation,
                capture
                    .lever
                    .0
                    .checked_add(1)
                    .ok_or("W02 command id overflow")?,
                protocol::logout::COMMAND_TYPE_LOGOUT_INTENT,
                &protocol::logout::encode_logout_intent(),
            )
            .await?;
            peer.write_all(&capture.logout_frames).await?;
            peer.shutdown().await?;
            Ok::<(), Error>(())
        });
        let session = oteryn_session::Session::admit(
            stream,
            oteryn_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"w02-live-transcript",
                client_build_id: "w02-transcript-replay",
                supported_capabilities: &capabilities,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(session.join_snapshot().game_session_id, session_id);
        let (link, incoming, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, incoming, outbox));
        ready(&link).await?;
        use oteryn_input_actions::{
            ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
        };
        assert!(
            link.boss_encounter_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(13)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::NONE
                    .with(Modifier::Control)
                    .with(Modifier::Alt)
                    .with(Modifier::Shift),
                repeat: false,
            }])
        );
        ready(&link).await?;
        let panel = link.boss_encounter_panel();
        assert!(panel.cooldowns_open);
        let snapshot = panel.snapshot.as_ref().ok_or("cooldowns never rendered")?;
        assert_eq!(snapshot, &expected_snapshot);
        assert_eq!(snapshot.points, 0);
        assert!(snapshot.cooldowns.is_empty() && snapshot.progress.is_empty());
        assert!(snapshot.cooldown_next.is_none() && snapshot.progress_next.is_none());
        let form = FeatureForm::all()
            .iter()
            .copied()
            .find(|form| form.title(&link) == "Boss cooldown tracker")
            .ok_or("native cooldown tracker form not registered")?;
        let tracker = link.feature_form_view(form);
        assert!(tracker.open && !tracker.pending);
        assert_eq!(tracker.buttons, ["Refresh", "Next page"]);
        assert!(tracker.labels.is_empty() && tracker.fields.is_empty());
        assert_eq!(
            tracker.text.lines().collect::<Vec<_>>(),
            [
                "Boss cooldown tracker — Ctrl+Alt+Shift+J",
                "No cooldown records on this page"
            ]
        );

        link.boss_encounter_edit(0, BOSS.to_owned());
        link.boss_encounter_request(Intent::Enter);
        ready(&link).await?;
        let rendered = link.boss_encounter_panel();
        assert_eq!(rendered.snapshot, panel.snapshot);
        assert_eq!(
            rendered.summary,
            "A party member is not on a required entry tile."
        );
        let tracker = link.feature_form_view(form);
        assert!(tracker.open && !tracker.pending);
        assert_eq!(
            tracker.text.lines().collect::<Vec<_>>(),
            [
                "Boss cooldown tracker — Ctrl+Alt+Shift+J",
                "No cooldown records on this page",
                "The server refused the boss request",
            ]
        );
        link.request_logout();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await??
            .checked()?;
        tokio::time::timeout(Duration::from_secs(5), task).await??;
        Ok(())
    })?
}
