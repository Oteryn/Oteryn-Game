//! Replay a freshly captured M07 use-with gesture through the native Play view.
use super::{PlayView, play_channel, session_initialize, session_stepper};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, Session, read_frame};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const TIMEOUT: Duration = Duration::from_secs(10);

async fn commands(mut input: &[u8]) -> TestResult<Vec<Vec<u8>>> {
    let mut commands = Vec::new();
    while !input.is_empty() {
        let frame = read_frame(&mut input).await?;
        let kind = wire::decode_wire_envelope(&frame)?.message_type();
        match kind {
            wire::MessageType::ClientCommand => commands.push(frame),
            wire::MessageType::LivenessAck => {}
            _ => return Err(format!("unexpected captured client message {kind:?}").into()),
        }
    }
    Ok(commands)
}

async fn replay() -> TestResult {
    let root = std::path::PathBuf::from(
        std::env::var_os("M07_REPLAY_CAPTURE").ok_or("M07 capture required")?,
    );
    let expected_session: [u8; 16] = serde_json::from_str(&std::env::var("M07_REPLAY_SESSION")?)?;
    let server = std::fs::read(root.join("server.bin"))?;
    let client = std::fs::read(root.join("commands.bin"))?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("replay.json"))?)?;
    let character: [u8; 16] = serde_json::from_value(metadata["character"].clone())?;
    let server_boundary: usize = serde_json::from_value(metadata["server_boundary"].clone())?;
    let server_sequence: u64 = serde_json::from_value(metadata["before_sequence"].clone())?;
    let client_boundary: usize = serde_json::from_value(metadata["client_boundary"].clone())?;
    let (initial, response) = server
        .split_at_checked(server_boundary)
        .ok_or("invalid server boundary")?;
    let (approach, use_with) = client
        .split_at_checked(client_boundary)
        .ok_or("invalid command boundary")?;
    let approach = commands(approach).await?;
    let mut use_commands = commands(use_with).await?;
    if response.is_empty() || use_commands.len() != 1 {
        return Err("M07 capture requires exactly one live use command and its frames".into());
    }
    let use_command = use_commands.pop().ok_or("M07 use command missing")?;
    let envelope = wire::decode_wire_envelope(&use_command)?;
    let request = envelope.client_command(envelope.connection_generation())?;
    assert_eq!(
        request.command_type,
        wire::world_object::COMMAND_TYPE_USE_INTENT
    );

    let payload = request.payload.to_vec();
    let (transport, peer) = tokio::io::duplex(32 * 1024 * 1024);
    let (mut sent, mut incoming) = tokio::io::split(peer);
    incoming.write_all(initial).await?;
    let expected_approach = approach.clone();
    let response = response.to_vec();
    let (release, keep_open) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut sent).await?;
        wire::decode_wire_envelope(&bootstrap)?.client_bootstrap()?;
        for expected in expected_approach
            .iter()
            .chain(std::iter::once(&use_command))
        {
            loop {
                let frame = read_frame(&mut sent).await?;
                if wire::decode_wire_envelope(&frame)?.message_type()
                    == wire::MessageType::LivenessAck
                {
                    continue;
                }
                assert_eq!(
                    &frame, expected,
                    "native command differs from captured live request"
                );
                break;
            }
        }
        incoming.write_all(&response).await?;
        keep_open.await?;
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    });

    let mut session = Session::admit(
        transport,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_session::CharacterId::decode(&character)?,
            admission_material: b"live-capture-replay",
            client_build_id: "m07-native-replay",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: TIMEOUT,
        },
    )
    .await?;
    assert_eq!(
        session.join_snapshot().game_session_id.as_bytes(),
        &expected_session,
        "M07 replay belongs to a different live session"
    );
    let intent =
        wire::world_object::decode_use_intent_target(session.selected_capabilities(), &payload)
            .map_err(|error| format!("M07 captured use: {error:?}"))?;
    let wire::world_object::UseTarget::Item(handle) = intent.target else {
        return Err("M07 capture must use a carried rope handle".into());
    };
    for frame in &approach {
        let envelope = wire::decode_wire_envelope(frame)?;
        let command = envelope.client_command(envelope.connection_generation())?;
        assert_eq!(
            command.command_type,
            wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
        );
        let direction = wire::world_spatial::decode_step_intent_selected(
            session.selected_capabilities(),
            command.payload,
        )
        .map_err(|error| format!("M07 captured step: {error:?}"))?;
        assert_eq!(
            session.step(direction).await?.disposition,
            oteryn_session::StepDisposition::Moved
        );
        session.take_events();
    }
    while session.last_server_sequence() < server_sequence {
        session.service_liveness(Duration::from_millis(10)).await?;
        session.take_events();
    }
    assert_eq!(session.last_server_sequence(), server_sequence);
    let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
    let (link, mut commands, outbox) = play_channel();
    session_initialize::initialize(&session, &outbox)?;
    let mut held = Vec::new();
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link)
        .map_err(|error| format!("M07 inventory render: {error:?}"))?;
    let panel_before = link.inventory_panel();
    let capacity = panel_before
        .capacity
        .ok_or("native inventory capacity missing")?;
    assert_eq!(capacity.capacity, 60_000);
    let rows_before = panel_before.rows();
    let mut ropes = rows_before.iter().filter(|row| row.appearance_id == 3003);
    let rope = ropes.next().ok_or("native inventory is missing the rope")?;
    assert_eq!(rope.handle, handle);
    assert_eq!(rope.count.get(), 1);
    assert!(
        ropes.next().is_none(),
        "native inventory shows an extra rope"
    );
    assert!(link.inventory_select(handle));
    assert!(link.inventory_use_with());
    assert!(view.use_with_click(TileCoord::new(32496, 32083), &link));
    let Some(crate::combat_input::PlayCommand::WorldContext(command)) = commands.recv().await
    else {
        return Err("native M07 gesture did not dispatch world-context Use".into());
    };
    outbox.world_context_run(&mut session, &command).await?;
    let after_sequence: u64 = serde_json::from_value(metadata["after_sequence"].clone())?;
    while session.last_server_sequence() < after_sequence {
        session.service_liveness(Duration::from_millis(10)).await?;
        session_stepper::publish(&mut session, &outbox, &mut held);
        view.tick(&link)
            .map_err(|error| format!("M07 landing render: {error:?}"))?;
    }
    assert_eq!(session.last_server_sequence(), after_sequence);
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link)
        .map_err(|error| format!("M07 landing render: {error:?}"))?;
    assert_eq!(view.own(), TileCoord::new(32496, 32084));
    assert_eq!(view.floor, 8);
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Use with: completed")
    );
    let panel_after = link.inventory_panel();
    assert_eq!(panel_after.inventory, panel_before.inventory);
    assert_eq!(panel_after.capacity, Some(capacity));
    release
        .send(())
        .map_err(|_| "M07 replay peer closed early")?;
    peer.await??;
    Ok(())
}

#[test]
#[ignore = "requires the fresh live M07 capture from Node Boot"]
fn m07_rope_ascent_native_replay() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?
                .block_on(async { tokio::time::timeout(TIMEOUT, replay()).await? })
        })?
        .join()
        .map_err(|_| "M07 native replay thread panicked")??
}
