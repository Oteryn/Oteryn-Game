//! Replay tutorial frames captured from the composed PostgreSQL Newhaven STEP test.
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, play_channel, run_session};
use oteryn_protocol_oteryn::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1;
use oteryn_protocol_oteryn::world_spatial::{self, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{self as wire, ServerAcceptedValue};
use oteryn_session::{Admission, CharacterId, ServerMessage, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::sync::oneshot;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[CAPABILITY_TUTORIAL_NOTICES_V1];
const HOLE_HINT: &str = "I should not climb down again but rather venture forth.";

#[test]
fn recorded_newhaven_hole_hint_follows_step_and_clears_on_disconnect() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay()).await? })
        })?
        .join()
        .map_err(|_| "client replay thread panicked")?
}

fn fixture_id(seed: u8) -> [u8; 16] {
    let mut id = [seed; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn replay() -> Result<(), Error> {
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let (release_notice, notice_received) = oneshot::channel();
    let (close_peer, peer_closed) = oneshot::channel();
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?
                .client_bootstrap()?
                .supported_capabilities,
            CAPABILITIES
        );
        // The recording begins after admission. Use its real fixture IDs and initial cursor.
        let accepted = wire::encode_server_accepted(&ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&fixture_id(50))?,
            world_id: wire::WorldId::decode(&fixture_id(42))?,
            channel_id: wire::ChannelId::decode(&fixture_id(43))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?;
        write_frame(&mut server, &accepted).await?;
        let [join @ .., step_result, tutorial_delta] = RECORDING else {
            return Err("the recording lacks a STEP or tutorial delta".into());
        };
        for frame in join {
            write_frame(&mut server, frame).await?;
        }

        let intent = read_frame(&mut server).await?;
        let intent = wire::decode_wire_envelope(&intent)?.client_command(1)?;
        assert_eq!(intent.command_id, 1);
        assert_eq!(
            intent.command_type,
            world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
        );
        assert_eq!(
            intent.payload,
            world_spatial::encode_step_intent(StepDirection::West)
        );
        write_frame(&mut server, step_result).await?;
        notice_received.await?;
        write_frame(&mut server, tutorial_delta).await?;
        peer_closed.await?;
        Ok::<_, Error>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&fixture_id(41))?,
            admission_material: b"newhaven-wire-replay",
            client_build_id: "tutorial-replay-test",
            supported_capabilities: CAPABILITIES,
            deadline: DEADLINE,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    link.request(StepDir::West);
    let step = loop {
        match link.poll() {
            Some(PlayEvent::Stepped(step)) => break step,
            Some(PlayEvent::Ended(reason)) => {
                return Err(format!("ended before STEP: {reason:?}").into());
            }
            _ => tokio::task::yield_now().await,
        }
    };
    assert_eq!(step.disposition, StepDisposition::Blocked);
    assert!(step.world_spatial_delta.is_none());
    assert!(link.notices_panel().tutorial.is_empty());
    release_notice
        .send(())
        .map_err(|()| "peer dropped before the tutorial delta")?;
    // A status text belongs to the map's bottom line and the Server Log, not to the tutorial.
    loop {
        match link.poll() {
            Some(PlayEvent::Pushed(pushed)) if !pushed.server_messages.is_empty() => {
                let said: Vec<_> = pushed
                    .server_messages
                    .iter()
                    .map(|one| &one.value)
                    .collect();
                assert_eq!(said, [&ServerMessage::StatusText(HOLE_HINT.into())]);
                break;
            }
            Some(PlayEvent::Ended(reason)) => {
                return Err(format!("ended before the tutorial delta: {reason:?}").into());
            }
            _ => tokio::task::yield_now().await,
        }
    }
    assert!(link.notices_panel().tutorial.is_empty());
    close_peer
        .send(())
        .map_err(|()| "peer dropped before disconnect")?;
    peer.await??;
    task.await?;
    assert!(std::iter::from_fn(|| link.poll()).any(|event| matches!(event, PlayEvent::Ended(_))));
    assert!(
        link.notices_panel().tutorial.is_empty(),
        "the ended session still shows its hole hint"
    );
    Ok(())
}

// Captured by newhaven_hole_step_is_blocked_before_the_status_hint_without_progress.
const RECORDING: &[&[u8]] = &[
    &[8, 11, 16, 1, 34, 7, 8, 1, 16, 1, 24, 189, 1],
    &[
        8, 12, 16, 1, 34, 194, 1, 8, 1, 26, 189, 1, 10, 54, 8, 1, 16, 1, 24, 1, 34, 46, 10, 32, 81,
        34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8, 251, 192,
        11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 10, 8, 172, 252, 3, 16, 130,
        252, 3, 24, 14, 10, 99, 8, 2, 24, 1, 34, 93, 10, 91, 10, 32, 81, 34, 235, 183, 159, 116,
        69, 205, 252, 240, 171, 195, 212, 58, 162, 155, 239, 8, 251, 192, 11, 69, 70, 145, 107,
        211, 163, 147, 141, 207, 50, 191, 18, 22, 111, 116, 101, 114, 121, 110, 58, 99, 101, 108,
        108, 47, 101, 110, 116, 114, 121, 45, 100, 111, 111, 114, 26, 29, 111, 116, 101, 114, 121,
        110, 58, 114, 101, 102, 101, 114, 101, 110, 99, 101, 46, 115, 116, 97, 116, 101, 46, 99,
        108, 111, 115, 101, 100, 32, 0, 10, 20, 8, 3, 16, 1, 24, 1, 34, 12, 8, 150, 1, 16, 150, 1,
        24, 55, 32, 55, 40, 100, 10, 8, 8, 23, 24, 1, 34, 2, 8, 1,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
    &[8, 8, 16, 1, 24, 1, 34, 8, 8, 1, 16, 1, 42, 2, 8, 2],
    &[
        8, 9, 16, 1, 24, 2, 34, 65, 8, 23, 24, 1, 32, 1, 42, 57, 18, 55, 73, 32, 115, 104, 111,
        117, 108, 100, 32, 110, 111, 116, 32, 99, 108, 105, 109, 98, 32, 100, 111, 119, 110, 32,
        97, 103, 97, 105, 110, 32, 98, 117, 116, 32, 114, 97, 116, 104, 101, 114, 32, 118, 101,
        110, 116, 117, 114, 101, 32, 102, 111, 114, 116, 104, 46,
    ],
];
