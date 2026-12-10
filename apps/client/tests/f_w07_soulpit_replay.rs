use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use serde::Deserialize;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "f_w07_soulpit_replay/f_w07_recorded.rs"]
mod recorded;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const TIMEOUT: Duration = Duration::from_secs(10);
const OBELISK: TileCoord = TileCoord::new(32375, 31157);

#[derive(Deserialize)]
struct Capture {
    character: String,
    metadata: Metadata,
    command: Option<CapturedCommand>,
    frames: Vec<String>,
}

#[derive(Deserialize)]
struct Metadata {
    game_session_id: String,
    world_id: String,
    channel_id: String,
    connection_generation: u64,
    current_server_sequence: u64,
    next_command_id: u64,
    schema_revision: u32,
    selected_capabilities: Vec<u32>,
}

#[derive(Deserialize)]
struct CapturedCommand {
    kind: u32,
    payload: String,
}

#[test]
fn f_w07_soulpit_actual_entry_refusal_and_return_replay_preserves_scene_and_inventory() -> TestResult
{
    let directory = std::env::var_os("OTERYN_TEST_W07_CAPTURE_DIR").map(PathBuf::from);
    std::thread::Builder::new()
        .name("f-w07-client-replay".into())
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let entry = load(directory.as_deref(), "f_w07_entry.json")?;
                let refusal = load(directory.as_deref(), "f_w07_refusal.json")?;
                let returned = load(directory.as_deref(), "f_w07_return.json")?;
                let core_definition =
                    replay(entry, (32375, 31158, 8), (32373, 31151, 8), None, 2, 1, "Entered activity instance")
                        .await?;
                replay(refusal, (32375, 31158, 8), (32375, 31158, 8), Some(core_definition), 2, 2, "refused")
                    .await?;
                replay(returned, (32373, 31151, 8), (32373, 31158, 8), Some(core_definition), 1, 1, "Returned to the channel")
                    .await?;
                eprintln!("WIRE_REPLAY_COMPLETED f_w07_soulpit_actual_entry_refusal_and_return_replay_preserves_scene_and_inventory");
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "W07 client replay thread panicked")?
}

fn load(directory: Option<&Path>, file: &str) -> TestResult<Capture> {
    if let Some(directory) = directory {
        return Ok(serde_json::from_slice(&std::fs::read(
            directory.join(file),
        )?)?);
    }
    let mut recordings = zip::ZipArchive::new(Cursor::new(hex(recorded::RECORDINGS)?))?;
    Ok(serde_json::from_reader(recordings.by_name(file)?)?)
}

fn hex(text: &str) -> TestResult<Vec<u8>> {
    let (pairs, tail) = text.as_bytes().as_chunks::<2>();
    if !tail.is_empty() {
        return Err("incomplete captured hex pair".into());
    }
    pairs
        .iter()
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect()
}

async fn replay(
    capture: Capture,
    started_at: (i32, i32, i16),
    ended_at: (i32, i32, i16),
    core_definition: Option<std::num::NonZeroU32>,
    initial_count: u32,
    final_count: u32,
    status: &str,
) -> TestResult<std::num::NonZeroU32> {
    use wire::world_object::{UseTarget, decode_use_intent_target};
    let metadata = capture.metadata;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&hex(&metadata.game_session_id)?)?,
        world_id: wire::WorldId::decode(&hex(&metadata.world_id)?)?,
        channel_id: wire::ChannelId::decode(&hex(&metadata.channel_id)?)?,
        connection_generation: metadata.connection_generation,
        current_server_sequence: metadata.current_server_sequence,
        next_command_id: metadata.next_command_id,
        schema_revision: metadata.schema_revision,
        selected_capabilities: &metadata.selected_capabilities,
    })?;
    let frames = capture
        .frames
        .iter()
        .map(|frame| hex(frame))
        .collect::<TestResult<Vec<_>>>()?;
    let boundary = frames
        .iter()
        .position(|frame| {
            wire::decode_wire_envelope(frame)
                .is_ok_and(|frame| frame.message_type() == wire::MessageType::SnapshotCommit)
        })
        .ok_or("recorded initial snapshot commit")?
        + 1;
    let command = capture
        .command
        .map(|command| -> TestResult<_> {
            let payload = hex(&command.payload)?;
            let intent = decode_use_intent_target(&metadata.selected_capabilities, &payload)
                .map_err(|error| format!("captured USE: {error:?}"))?;
            let UseTarget::Item(handle) = intent.target else {
                return Err("captured USE did not name a carried handle".into());
            };
            Ok((command.kind, payload, handle))
        })
        .transpose()?;
    let handle = command.as_ref().map(|(_, _, handle)| *handle);
    let (client, mut peer) = tokio::io::duplex(4 << 20);
    let (start, ready) = tokio::sync::oneshot::channel();
    let (done, finished) = tokio::sync::oneshot::channel();
    let generation = metadata.connection_generation;
    let ordinal = metadata.next_command_id;
    let reader = tokio::spawn(async move {
        let bootstrap = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        write_frame(&mut peer, &accepted).await?;
        for frame in &frames[..boundary] {
            write_frame(&mut peer, frame).await?;
        }
        ready.await?;
        if let Some((kind, payload, _)) = command {
            loop {
                let frame = read_frame(&mut peer).await?;
                let envelope = wire::decode_wire_envelope(&frame)?;
                if envelope.message_type() == wire::MessageType::LivenessAck {
                    continue;
                }
                let sent = envelope.client_command(generation)?;
                assert_eq!(sent.command_type, kind);
                assert_eq!(sent.command_id, ordinal);
                assert_eq!(sent.payload, payload.as_slice());
                break;
            }
        }
        for frame in &frames[boundary..] {
            write_frame(&mut peer, frame).await?;
        }
        finished.await?;
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: metadata.schema_revision,
            character_id: CharacterId::decode(&hex(&capture.character)?)?,
            admission_material: b"w07-recorded-admission",
            client_build_id: "f-w07-recorded",
            supported_capabilities: &metadata.selected_capabilities,
            deadline: TIMEOUT,
        },
    )
    .await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(&session.world_map_snapshot().ok_or("recorded initial map")?)?;
    assert_eq!(view.map_center(), started_at);
    let (link, commands, outbox) = play_channel();
    let runner = tokio::spawn(run_session(session, commands, outbox));
    let resolved_core = tokio::time::timeout(TIMEOUT, async {
        loop {
            view.tick(&link)
                .map_err(|error| format!("initial replay: {error:?}"))?;
            if let Some(core) = link.inventory_panel().rows().into_iter().find(|row| {
                core_definition.map_or_else(
                    || Some(row.handle) == handle,
                    |id| row.item_definition_ref == id,
                )
            }) {
                assert_eq!(core.count.get(), initial_count);
                break Ok::<_, Box<dyn std::error::Error + Send + Sync>>(core.item_definition_ref);
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    if let Some(handle) = handle {
        assert!(link.inventory_select(handle));
        assert!(link.inventory_use_with());
        assert!(view.use_with_click(OBELISK, &link));
    }
    start
        .send(())
        .map_err(|_| "recorded peer closed before USE")?;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            view.tick(&link)
                .map_err(|error| format!("transition replay: {error:?}"))?;
            let feedback_visible = view.combat_status().contains(status)
                || link
                    .world_context_feedback()
                    .is_some_and(|feedback| feedback.contains(status));
            // The scope transition can publish its scene and feedback before
            // the inventory snapshot for the new scope arrives.
            let inventory_ready = link.inventory_panel().rows().iter().any(|row| {
                row.item_definition_ref == resolved_core && row.count.get() == final_count
            });
            if view.map_center() == ended_at && feedback_visible && inventory_ready {
                assert!(view.scene().sprites().len() > 1);
                break Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    drop(link);
    runner.await?;
    done.send(())
        .map_err(|_| "recorded peer closed before render assertion")?;
    reader.await??;
    Ok(resolved_core)
}
