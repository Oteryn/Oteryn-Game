//! Replay tutorial frames captured from the composed PostgreSQL Newhaven STEP test.
use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEvent, play_channel, run_session};
use oteryn_protocol_oteryn::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1;
use oteryn_protocol_oteryn::world_spatial::{self, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{self as wire, ServerAcceptedValue};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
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
    let recording: Vec<Vec<u8>> =
        serde_json::from_slice(&std::fs::read(std::env::var("OTERYN_ADD0031_RECORDING")?)?)?;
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
        let [join @ .., step_result, tutorial_delta] = recording.as_slice() else {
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
    loop {
        let panel = link.notices_panel();
        if !panel.tutorial.is_empty() {
            assert_eq!(panel.tutorial, [HOLE_HINT]);
            break;
        }
        if let Some(PlayEvent::Ended(reason)) = link.poll() {
            return Err(format!("ended before the tutorial delta: {reason:?}").into());
        }
        tokio::task::yield_now().await;
    }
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
