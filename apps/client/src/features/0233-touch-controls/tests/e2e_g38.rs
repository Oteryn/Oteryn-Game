//! Replay G38's untouched native transcript through the shipped touch and world-context paths.
use super::*;
use crate::play::capture_test_support::{self as capture, Capture, Error};
use oteryn_session::test_support::wire;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

struct ReplayRead<'a> {
    bytes: &'a [u8],
    read: &'a AtomicUsize,
    through: &'a AtomicUsize,
}
impl AsyncRead for ReplayRead<'_> {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let at = self.read.load(Ordering::Relaxed);
        let end = self
            .through
            .load(Ordering::Relaxed)
            .min(at + buf.remaining());
        if at == end {
            return Poll::Pending;
        }
        buf.put_slice(&self.bytes[at..end]);
        self.read.store(end, Ordering::Relaxed);
        Poll::Ready(Ok(()))
    }
}

struct ReplayWrite<'a> {
    expected: &'a [u8],
    written: &'a AtomicUsize,
    read: &'a AtomicUsize,
    through: &'a AtomicUsize,
    command_barriers: [(usize, usize); 2],
}

impl AsyncWrite for ReplayWrite<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if self.read.load(Ordering::Relaxed) != 0 {
            let start = self.written.load(Ordering::Relaxed);
            let end = start + bytes.len();
            if self.expected.get(start..end) != Some(bytes) {
                return Poll::Ready(Err(std::io::Error::other(format!(
                    "G38 client wire differs from the capture at byte {start}"
                ))));
            }
            self.written.store(end, Ordering::Relaxed);
            for (command_end, server_end) in self.command_barriers {
                if start < command_end && end >= command_end {
                    self.through.store(server_end, Ordering::Relaxed);
                }
            }
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[test]
#[ignore = "requires the live G38 qualification capture"]
fn production_touch_door_replay() -> Result<(), Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(replay())
}

async fn replay() -> Result<(), Error> {
    use sha2::Digest;
    let bytes =
        std::fs::read(std::env::var_os("OTERYN_G38_CAPTURE").ok_or("required G38 capture path")?)?;
    assert!(bytes.len() <= 32 * 1024 * 1024);
    let digest: String = sha2::Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, std::env::var("OTERYN_G38_CAPTURE_SHA256")?);
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(value["schema"], "OTERYN_G38_WIRE_V1");
    let character = capture::hex(&value["character_id"])?
        .try_into()
        .map_err(|_| "G38 character identity")?;
    let capture = Capture { value, character };
    let server = capture::hex(&capture.value["server_wire"])?;
    let commands = capture::hex(&capture.value["commands"])?;
    assert_eq!(
        capture.value["game_session_id"].as_str(),
        Some(std::env::var("OTERYN_G38_SESSION_ID")?.as_str())
    );
    let session_id = capture::hex(&capture.value["game_session_id"])?;
    let approach_end = usize::try_from(
        capture.value["approach_end"]
            .as_u64()
            .ok_or("G38 approach boundary")?,
    )?;
    let open_end = usize::try_from(
        capture.value["open_end"]
            .as_u64()
            .ok_or("G38 open boundary")?,
    )?;
    assert!(0 < approach_end && approach_end < open_end && open_end < server.len());
    let read = AtomicUsize::new(0);
    let through = AtomicUsize::new(approach_end);
    let written = AtomicUsize::new(0);
    let mut scan = commands.as_slice();
    let mut use_ends = Vec::new();
    while !scan.is_empty() {
        let frame = oteryn_session::read_frame(&mut scan).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() != wire::MessageType::LivenessAck
            && envelope
                .client_command(envelope.connection_generation())?
                .command_type
                == 2
        {
            use_ends.push(commands.len() - scan.len());
        }
    }
    let [open_command, close_command] = use_ends.as_slice() else {
        return Err("G38 needs two captured door commands".into());
    };
    {
        let transport = tokio::io::join(
            ReplayRead {
                bytes: &server,
                read: &read,
                through: &through,
            },
            ReplayWrite {
                expected: &commands,
                written: &written,
                read: &read,
                through: &through,
                command_barriers: [(*open_command, open_end), (*close_command, server.len())],
            },
        );
        let mut session = oteryn_session::Session::admit(
            transport,
            oteryn_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&capture.character)?,
                admission_material: b"qualification replay",
                client_build_id: "g38-replay",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(2),
            },
        )
        .await?;
        assert_eq!(
            session
                .join_snapshot()
                .game_session_id
                .as_bytes()
                .as_slice(),
            session_id
        );
        let (link, mut gestures, outbox) = play_channel();
        crate::play::session_initialize::initialize(&session, &outbox)?;
        let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
        let mut held = Vec::new();
        crate::play::session_stepper::publish(&mut session, &outbox, &mut held);
        view.apply_session_events(&link)
            .map_err(|_| "G38 admission delivery ended")?;
        if outbox.scope_needs_initialize() {
            crate::play::session_initialize::initialize(&session, &outbox)?;
        }
        let mut sent = commands.as_slice();
        let mut walked = 0;
        let mut use_count = 0;
        while !sent.is_empty() {
            let frame = oteryn_session::read_frame(&mut sent).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            if envelope.message_type() == wire::MessageType::LivenessAck {
                continue;
            }
            if let Some(binding) = envelope.client_command_session_id()? {
                assert_eq!(binding, session_id);
            }
            let command = envelope.client_command(envelope.connection_generation())?;
            if command.command_type == 1 {
                assert_eq!(use_count, 0);
                let direction = wire::world_spatial::decode_step_intent_selected(
                    session.selected_capabilities(),
                    command.payload,
                )
                .map_err(|error| format!("G38 STEP: {error:?}"))?;
                let center = Layout::new(view.scene().view()).center;
                let [dx, dy] = joystick_offset(direction);
                touch(&mut view, &link, 1, Phase::Started, center);
                touch(
                    &mut view,
                    &link,
                    1,
                    Phase::Moved,
                    [center[0] + dx, center[1] + dy],
                );
                view.dispatch_inputs(&link)
                    .map_err(|_| "G38 joystick dispatch ended")?;
                let gesture = match gestures.try_recv()? {
                    PlayCommand::Step(direction) => direction,
                    other => return Err(format!("G38 joystick issued {other:?}").into()),
                };
                let native_direction =
                    crate::play::feature_0013_paced_movement::protocol::step_direction(gesture);
                assert_eq!(native_direction, direction);
                view.dispatch_inputs(&link)
                    .map_err(|_| "G38 in-flight dispatch ended")?;
                assert!(gestures.try_recv().is_err(), "STEP issued before receipt");
                touch(&mut view, &link, 1, Phase::Ended, center);
                let outcome = crate::play::Stepper::step(&mut session, native_direction).await?;
                assert_eq!(outcome.status, oteryn_session::CommandStatus::Accepted);
                assert_eq!(outcome.disposition, StepDisposition::Moved);
                assert_ne!(outcome.step_wait_ms, 0);
                let wait = Duration::from_millis(u64::from(outcome.step_wait_ms));
                outbox.stepped(outcome);
                crate::play::session_stepper::publish(&mut session, &outbox, &mut held);
                view.apply_session_events(&link)
                    .map_err(|_| "G38 step delivery ended")?;
                view.dispatch_inputs(&link)
                    .map_err(|_| "G38 released joystick dispatch ended")?;
                assert!(
                    gestures.try_recv().is_err(),
                    "released joystick issued STEP"
                );
                assert_eq!(view.walk_duration(), Some(wait));
                tokio::time::sleep(wait).await;
                walked += 1;
            } else {
                assert_eq!(command.command_type, 2);
                use_count += 1;
            }
        }
        assert_eq!((walked, use_count), (77, 2));
        session.service_liveness(Duration::from_millis(10)).await?;
        assert_eq!(read.load(Ordering::Relaxed), approach_end);
        crate::play::session_stepper::publish(&mut session, &outbox, &mut held);
        view.apply_session_events(&link)
            .map_err(|_| "G38 approach delivery ended")?;
        let tile = TileCoord::new(32402, 32235);
        let hotbar = Layout::new(view.scene().view()).button_center(3);
        touch(&mut view, &link, 1, Phase::Started, hotbar);
        touch(&mut view, &link, 1, Phase::Ended, hotbar);
        view.project_presentation(std::time::Instant::now())?;

        let mut closed_render = None;
        for (index, boundary) in [open_end, server.len()].into_iter().enumerate() {
            let [x, y] = view.scene().view().tile_to_screen(tile);
            let screen = [f64::from(x) + 2.0, f64::from(y) + 2.0];
            touch(&mut view, &link, 2, Phase::Started, screen);
            touch(&mut view, &link, 2, Phase::Ended, screen);
            let gesture = gestures.try_recv()?;
            let PlayCommand::WorldContext(command) = gesture else {
                return Err(format!("G38 touch {index} issued {gesture:?}").into());
            };
            assert!(gestures.try_recv().is_err(), "one command per door touch");
            assert_eq!(
                command.action,
                oteryn_client_runtime::world_interaction::Action::Use
            );
            if index == 0 {
                closed_render = Some(door_render_digest(&view, tile)?);
            }
            outbox.world_context_run(&mut session, &command).await?;
            session.service_liveness(Duration::from_millis(10)).await?;
            let map = session.world_map_snapshot().ok_or("G38 post-USE map")?;
            let expected_appearance = capture.value[if index == 0 {
                "open_appearance"
            } else {
                "closed_appearance"
            }]
            .as_u64()
            .ok_or("G38 expected door appearance")?;
            let door = ActorPosition {
                x: 32402,
                y: 32235,
                floor: 7,
            };
            let actual = map
                .tiles
                .iter()
                .filter(|entry| entry.position == door)
                .flat_map(|entry| &entry.items)
                .filter_map(|item| match item.origin {
                    oteryn_session::world_map::MapOrigin::BaseOrdinal {
                        ordinal: 2,
                        object_revision,
                    } => Some((
                        object_revision,
                        u64::from(item.appearance_id),
                        item.definition,
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let [
                (revision, appearance, oteryn_session::world_map::MapDefinition::Item(definition)),
            ] = actual.as_slice()
            else {
                return Err("expected exactly one door item at the captured placement".into());
            };
            assert_eq!(
                (*revision, *appearance),
                (index as u64 + 1, expected_appearance)
            );
            assert_eq!(read.load(Ordering::Relaxed), boundary);
            crate::play::session_stepper::publish(&mut session, &outbox, &mut held);
            view.apply_session_events(&link)
                .map_err(|_| "G38 door delivery ended")?;
            view.project_presentation(std::time::Instant::now())?;
            assert!(
                view.local
                    .world()
                    .native_item_resolved_at(door, definition.get()),
                "the native world must resolve the new door appearance"
            );
            let rendered = door_render_digest(&view, tile)?;
            let initial = closed_render.ok_or("G38 initial render")?;
            if index == 0 {
                assert_ne!(rendered, initial, "door must visibly open");
            } else {
                assert_eq!(
                    rendered, initial,
                    "door must visibly return to its closed state"
                );
            }
        }
    }
    assert_eq!(
        written.load(Ordering::Relaxed),
        commands.len(),
        "all captured commands must be emitted"
    );
    Ok(())
}

fn joystick_offset(direction: StepDirection) -> [f64; 2] {
    use StepDirection::*;
    match direction {
        North => [0.0, -48.0],
        NorthEast => [48.0, -48.0],
        East => [48.0, 0.0],
        SouthEast => [48.0, 48.0],
        South => [0.0, 48.0],
        SouthWest => [-48.0, 48.0],
        West => [-48.0, 0.0],
        NorthWest => [-48.0, -48.0],
    }
}

fn door_render_digest(view: &PlayView, tile: TileCoord) -> Result<[u8; 32], Error> {
    use sha2::Digest;
    let world = view.local.world();
    let draws = world
        .floor_tile(7, tile.x, tile.y)
        .ok_or("door draw tile missing")?;
    let atlas = world.atlas();
    let scene = view.scene();
    let [x, y] = scene.view().tile_to_screen(tile);
    let scale = scene.view().tile_px() as f32 / 32.0;
    let pixels = atlas.cell_px() as usize;
    let width = atlas.width() as usize;
    let columns = width / pixels;
    let mut digest = sha2::Sha256::new();
    for (layer, cells) in [&draws.under, &draws.over].into_iter().enumerate() {
        digest.update(layer.to_le_bytes());
        for draw in cells {
            let position = [
                x + draw.offset[0] as f32 * scale,
                y + draw.offset[1] as f32 * scale,
            ];
            let uv = scene.atlas().uv_rect(draw.cell)?;
            assert!(
                scene
                    .sprites()
                    .instances()
                    .iter()
                    .any(|quad| quad.position == position && quad.uv == uv),
                "door draw cell must be submitted in the native sprite batch"
            );
            let cell = usize::from(draw.cell);
            let row = cell / columns * pixels;
            let column = cell % columns * pixels;
            digest.update(draw.offset[0].to_le_bytes());
            digest.update(draw.offset[1].to_le_bytes());
            for y in row..row + pixels {
                let start = (y * width + column) * 4;
                digest.update(&atlas.rgba()[start..start + pixels * 4]);
            }
        }
    }
    Ok(digest.finalize().into())
}
