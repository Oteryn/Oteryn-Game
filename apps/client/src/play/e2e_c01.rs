//! Replay the live C01 transport at the recorded command boundaries.
use super::{play_channel, run_session};
use crate::bevy_shell::C01Hud;
use oteryn_session::test_support::wire;
use oteryn_session::{ActorCombatState, Admission, CharacterId, ChaseMode, FightMode, FightModes};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn command(
    peer: &mut tokio::io::DuplexStream,
    generation: u64,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), Error> {
    loop {
        let raw = oteryn_session::read_frame(peer).await?;
        let envelope = wire::decode_wire_envelope(&raw)?;
        if envelope.message_type() == wire::MessageType::LivenessAck {
            continue;
        }
        let actual = envelope.client_command(generation)?;
        assert_eq!(actual.command_id, id);
        assert_eq!(actual.command_type, kind);
        assert_eq!(actual.payload, payload);
        return Ok(());
    }
}

#[tokio::test]
#[ignore = "requires a fresh live C01 qualification capture"]
async fn replay_c01_native_combat() -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let root =
            std::path::PathBuf::from(std::env::var("E2E_ALL_CAPTURE_DIR")?).canonicalize()?;
        let manifest = std::fs::read_to_string(root.join("c01.capture"))?;
        let [
            path,
            character,
            live_session,
            command_offset,
            logout_offset,
            command_ids,
            sequences,
            digest,
        ] = manifest
            .lines()
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "C01 manifest arity")?;
        require_current_admission(
            &std::env::var("OTERYN_C01_ADMISSION")?,
            character,
            live_session,
        )?;
        let path = std::path::Path::new(path).canonicalize()?;
        assert!(path.starts_with(&root));
        let character = super::capture_test_support::hex(&serde_json::Value::from(character))?;
        let live_session =
            super::capture_test_support::hex(&serde_json::Value::from(live_session))?;
        let raw = std::fs::read(path)?;
        let digest = super::capture_test_support::hex(&serde_json::Value::from(digest))?;
        assert_eq!(&Sha256::digest(&raw)[..], digest.as_slice());
        let command_offset = command_offset.parse::<usize>()?;
        let logout_offset = logout_offset.parse::<usize>()?;
        assert!(0 < command_offset && command_offset < logout_offset && logout_offset < raw.len());
        assert!(raw.len() <= 8 * 1024 * 1024);

        let mut prefix = &raw[..command_offset];
        let first = oteryn_session::read_frame(&mut prefix).await?;
        let accepted = wire::decode_wire_envelope(&first)?;
        assert_eq!(accepted.message_type(), wire::MessageType::ServerAccepted);
        let generation = wire::decode_server_accepted(accepted.payload())?.connection_generation;
        let (client, mut peer) = tokio::io::duplex(raw.len());
        peer.write_all(&raw[..command_offset]).await?;
        let session = oteryn_session::Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&character)?,
                admission_material: b"local replay",
                client_build_id: "c01-native-replay",
                supported_capabilities: &[4, 6, 11, 12, 14, 15, 17, 18, 21, 30, 508],
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(
            session.join_snapshot().game_session_id.as_bytes(),
            live_session.as_slice()
        );
        let id = session.next_command_id();
        let ids = command_ids
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(
            ids,
            [id, id.checked_add(1).ok_or("C01 command id exhausted")?]
        );
        let mut observed = Vec::new();
        let mut frames = &raw[command_offset..];
        while !frames.is_empty() {
            let raw = oteryn_session::read_frame(&mut frames).await?;
            let frame = wire::decode_wire_envelope(&raw)?;
            match frame.message_type() {
                wire::MessageType::CommandResult => {
                    let reply = wire::decode_command_result(frame.payload())?;
                    let expected_id = if observed.is_empty() { ids[0] } else { ids[1] };
                    assert_eq!(reply.command_id, expected_id);
                    observed.push(frame.server_sequence());
                }
                wire::MessageType::StateDelta
                    if wire::decode_state_delta(frame.payload())?.domain_id
                        == wire::attack::STATE_DOMAIN_ACTOR_COMBAT_STATE =>
                {
                    observed.push(frame.server_sequence());
                }
                _ => {}
            }
        }
        let expected_sequences = sequences
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(expected_sequences.len(), 3);
        assert_eq!(observed, expected_sequences);
        let baseline = ActorCombatState {
            target: None,
            modes: FightModes {
                fight_mode: FightMode::Balanced,
                chase: ChaseMode::Stand,
                secure: true,
            },
            in_fight: false,
        };
        let expected = ActorCombatState {
            modes: FightModes {
                chase: ChaseMode::Chase,
                ..baseline.modes
            },
            ..baseline
        };
        let (link, commands, outbox) = play_channel();
        let mut hud = C01Hud::new(link)?;
        let client = async {
            while hud.link()?.battle_panel().combat.is_none() {
                tokio::task::yield_now().await;
            }
            assert_eq!(hud.link()?.battle_panel().combat, Some(baseline));
            hud.activate_chase()?;
            let link = hud.link()?;
            loop {
                if let Some(super::PlayEvent::Combat(report)) = link.poll() {
                    assert_eq!(
                        report,
                        crate::combat_input::CombatReport::Modes(
                            wire::attack::AttackIntentDisposition::Ok
                        ),
                    );
                    break;
                }
                tokio::task::yield_now().await;
            }
            while link.battle_panel().combat != Some(expected) {
                tokio::task::yield_now().await;
            }
            let panel = link.battle_panel();
            assert!(!panel.pending);
            assert_eq!(
                panel.feedback,
                Some(oteryn_client_ui::localization::tr("Combat modes updated"))
            );
            link.request_logout();
            loop {
                match link.poll() {
                    Some(super::PlayEvent::LoggedOut) => return Ok::<(), Error>(()),
                    Some(super::PlayEvent::LogoutRefused(result)) => {
                        return Err(format!("C01 shipped logout refused: {result:?}").into());
                    }
                    _ => tokio::task::yield_now().await,
                }
            }
        };
        let server = async {
            oteryn_session::read_frame(&mut peer).await?; // Replay-only ClientBootstrap.
            let payload = wire::attack::encode_fight_modes_intent(&expected.modes);
            command(
                &mut peer,
                generation,
                id,
                wire::attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
                &payload,
            )
            .await?;
            peer.write_all(&raw[command_offset..logout_offset]).await?;
            command(
                &mut peer,
                generation,
                ids[1],
                wire::logout::COMMAND_TYPE_LOGOUT_INTENT,
                &wire::logout::encode_logout_intent(),
            )
            .await?;
            peer.write_all(&raw[logout_offset..]).await?;
            Ok::<(), Error>(())
        };
        let runner = async {
            run_session(session, commands, outbox).await;
            Ok::<(), Error>(())
        };
        tokio::try_join!(client, server, runner)?;
        eprintln!("C01_SHIPPED_REPLAY_PASS");
        Ok::<(), Error>(())
    })
    .await?
}

fn require_current_admission(expected: &str, character: &str, session: &str) -> Result<(), Error> {
    if expected.split_once(' ') != Some((character, session)) {
        return Err("C01 capture does not match this invocation's admission".into());
    }
    Ok(())
}

#[test]
fn c01_prior_admission_is_rejected() -> Result<(), Error> {
    let character = "01".repeat(16);
    let current = "02".repeat(16);
    let previous = "03".repeat(16);
    let expected = format!("{character} {current}");
    assert!(require_current_admission(&expected, &character, &previous).is_err());
    assert!(require_current_admission(&expected, &previous, &current).is_err());
    require_current_admission(&expected, &character, &current)
}
