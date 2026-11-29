use super::{HostOwner, keys};
use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome, battle_instinct_status as wire,
};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(serde::Deserialize)]
struct Capture {
    run: String,
    session: String,
    four: Vec<u8>,
    five: Vec<u8>,
    recovered: Vec<u8>,
}

fn decode_reply(bytes: &[u8]) -> Result<(u64, GatedCommandResult), Error> {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_command_result, decode_wire_envelope,
    };
    let envelope = decode_wire_envelope(bytes)?;
    envelope.validate(Direction::ServerToClient, true)?;
    if envelope.message_type() != MessageType::CommandResult {
        return Err("C11 capture is missing its command result envelope".into());
    }
    let result = decode_command_result(envelope.payload())?;
    Ok((
        envelope.connection_generation(),
        GatedCommandResult {
            command_id: result.command_id,
            server_sequence: envelope.server_sequence(),
            status: result.status,
            payload: result.payload.to_vec(),
        },
    ))
}

fn capture_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn validated_capture(
    bytes: &[u8],
    expected: &str,
    run: &str,
) -> Result<VecDeque<GatedCommandResult>, Error> {
    let capture: Capture = serde_json::from_slice(bytes)?;
    let digest = capture_digest(bytes);
    let (generation, four) = decode_reply(&capture.four)?;
    let (five_generation, five) = decode_reply(&capture.five)?;
    let (recovered_generation, recovered) = decode_reply(&capture.recovered)?;
    let binding = format!(
        "run={} session={} sequences={},{},{} digest={digest}",
        capture.run,
        capture.session,
        four.server_sequence,
        five.server_sequence,
        recovered.server_sequence,
    );
    if capture.run != run || binding != expected {
        return Err("C11 capture does not match the live run evidence".into());
    }
    if generation != five_generation
        || generation != recovered_generation
        || four.command_id == 0
        || four.server_sequence == 0
        || !(four.command_id < five.command_id && five.command_id < recovered.command_id)
        || !(four.server_sequence < five.server_sequence
            && five.server_sequence < recovered.server_sequence)
        || [&four, &five, &recovered]
            .iter()
            .any(|reply| reply.status != CommandStatus::Accepted)
        || recovered.payload != five.payload
    {
        return Err("C11 capture has invalid replay reply identity or order".into());
    }
    Ok(VecDeque::from([four, five, recovered]))
}

#[test]
fn c11_capture_rejects_swapped_runs_and_mutated_bytes() -> Result<(), Error> {
    use oteryn_protocol_oteryn::encode_command_result;
    let frame = |sequence, command, payload: &[u8]| {
        encode_command_result(1, sequence, command, CommandStatus::Accepted, payload)
    };
    let bytes = serde_json::to_vec(&serde_json::json!({
        "run": "one",
        "session": "fixture",
        "four": frame(4, 1, &[1])?,
        "five": frame(5, 2, &[2])?,
        "recovered": frame(6, 3, &[2])?,
    }))?;
    let digest = capture_digest(&bytes);
    let binding = format!("run=one session=fixture sequences=4,5,6 digest={digest}");
    assert_eq!(validated_capture(&bytes, &binding, "one")?.len(), 3);
    assert!(validated_capture(&bytes, &binding, "two").is_err());
    assert!(validated_capture(&bytes, &binding.replace("4,5,6", "4,5,7"), "one").is_err());
    let mut changed = bytes;
    changed.push(b' ');
    assert!(validated_capture(&changed, &binding, "one").is_err());
    Ok(())
}

struct CapturedPeer {
    replies: VecDeque<GatedCommandResult>,
    delivered: Arc<AtomicUsize>,
}

impl Stepper for CapturedPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == wire::CAPABILITY_BATTLE_INSTINCT_STATUS_V1
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        assert_eq!(
            (command.capability, command.kind, command.payload.as_slice()),
            (
                wire::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
                wire::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
                &[][..]
            )
        );
        let reply = self
            .replies
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        self.delivered.fetch_add(1, Ordering::Relaxed);
        Ok(reply)
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

#[test]
#[ignore = "requires a live C11 run capture and its independently logged binding"]
fn c11_live_native_replay() -> Result<(), Error> {
    let dir = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C11 capture directory missing")?;
    let bytes = std::fs::read(Path::new(&dir).join("c11-capture.json"))?;
    let run = std::env::var("C11_CAPTURE_RUN")?;
    let binding = std::env::var("C11_CAPTURE_EVIDENCE")?;
    let capture = validated_capture(&bytes, &binding, &run)?;
    assert!(validated_capture(&bytes, &binding, "wrong-run").is_err());
    assert!(validated_capture(&bytes, "wrong-binding", &run).is_err());
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async move {
                let (mut app, commands, outbox) =
                    super::super::super::tests::replay_app().map_err(|error| error.to_string())?;
                let delivered = Arc::new(AtomicUsize::new(0));
                let peer = CapturedPeer {
                    replies: capture,
                    delivered: Arc::clone(&delivered),
                };
                let task = tokio::spawn(run_session(peer, commands, outbox));
                let link = |app: &bevy::prelude::App| {
                    // The app's actual link is used for both input and HUD projection.
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .map(|play| play.link.battle_instinct_status_panel())
                };
                let input = NormalizedInputEvent::Key {
                    code: KeyCode::new(5)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control)
                        .with(Modifier::Alt)
                        .with(Modifier::Shift),
                    repeat: false,
                };
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link(&app).is_some_and(|panel| panel.selected) {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link(&app).is_some_and(|panel| !panel.open && panel.snapshot.is_none()));
                assert!(
                    !keys(&mut app)
                        .map_err(|error| error.to_string())?
                        .iter()
                        .any(|key| key == "Battle Instinct")
                );
                app.world_mut()
                    .non_send_mut::<HostOwner>()
                    .route_input(std::slice::from_ref(&input), false);
                use bevy::prelude::{Display, Node, Text, With};
                let mut panels = app.world_mut().query_filtered::<
                    (&Text, &Node), With<super::super::BattleInstinctPanel>,
                >();
                // The first HUD projection queues its normal refresh, which consumes the five-actor reply.
                for (melee, shielding, label, state) in
                    [(0, 0, "Instinct ready", "Eligible"), (1, 6, "Instinct", "Active")]
                {
                    let expected = wire::BattleInstinctStatus {
                        active: true,
                        melee,
                        shielding,
                    };
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while !link(&app).is_some_and(|panel| {
                            panel.open
                                && !panel.pending
                                && panel.error.is_none()
                                && panel.snapshot == Some(expected)
                        }) {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    app.update();
                    let (text, node) = panels.single(app.world())?;
                    assert_eq!(node.display, Display::Flex);
                    assert_eq!(
                        text.0,
                        format!("Battle Instinct: {state}\r\nMelee: +{melee}\r\nShielding: +{shielding}\r\n")
                    );
                    assert!(
                        keys(&mut app)
                            .map_err(|error| error.to_string())?
                            .iter()
                            .any(|key| key == "Battle Instinct")
                    );
                    let mut rows = app.world_mut().query::<&super::super::StatusRow>();
                    let mut rendered_rows = 0;
                    for row in rows.iter(app.world()).filter(|row| !row.0.is_empty()) {
                        let mut icons = row.0.iter().filter(|icon| icon.key == "Battle Instinct");
                        assert_eq!(icons.next().map(|icon| icon.label.as_str()), Some(label));
                        assert!(icons.next().is_none());
                        rendered_rows += 1;
                    }
                    assert!(rendered_rows > 0);
                }
                app.world_mut()
                    .non_send_mut::<HostOwner>()
                    .route_input(std::slice::from_ref(&input), false);
                tokio::time::timeout(Duration::from_secs(3), async {
                    while delivered.load(Ordering::Relaxed) != 3
                        || !link(&app).is_some_and(|panel| {
                            panel.open && !panel.pending && panel.error.is_none()
                                && panel.snapshot == Some(wire::BattleInstinctStatus {
                                    active: true, melee: 1, shielding: 6,
                                })
                        })
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                app.update();
                let (text, node) = panels.single(app.world())?;
                assert_eq!(node.display, Display::Flex);
                assert_eq!(text.0, "Battle Instinct: Active\r\nMelee: +1\r\nShielding: +6\r\n");
                drop(app);
                task.await?;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "C11 replay worker panicked")?
}
