//! Replay the four live door publications through native input, Session, and scene selection.
use super::{GroundItem, PlayView, play_channel};
use crate::combat_input::PlayCommand;
use oteryn_input_actions::Modifier;
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{self, MessageType};
use oteryn_session::world_map::{MapDefinition, MapOrigin};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::io::{BufReader, Read};
use std::path::Path;
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Record = (u8, Vec<u8>);

fn open_capture(path: &Path) -> Result<Vec<Vec<Record>>, Error> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > 64 * 1024 * 1024 {
        return Err("M05 capture exceeds the replay bound".into());
    }
    let mut file = BufReader::new(file);
    let mut sessions: Vec<Vec<Record>> = Vec::new();
    loop {
        let mut direction = [0];
        if file.read(&mut direction)? == 0 {
            break;
        }
        let mut length = [0; 4];
        file.read_exact(&mut length)?;
        let length = wire::FrameLength::from_prefix(&length)?.get() as usize;
        let mut frame = vec![0; length];
        file.read_exact(&mut frame)?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if direction == [b'S'] && envelope.message_type() == MessageType::ServerAccepted {
            sessions.push(Vec::new());
        }
        sessions
            .last_mut()
            .ok_or("M05 capture lacks original ServerAccepted")?
            .push((direction[0], frame));
    }
    Ok(sessions)
}

fn scene_door(view: &PlayView, tile: TileCoord) -> Result<(u16, u64), Error> {
    match view.scene().item_target_at(tile) {
        Some(GroundItem::Map { item, position, .. }) => {
            let MapDefinition::Item(reference) = item.definition else {
                return Err("M05 door has no item definition".into());
            };
            if !view
                .local
                .world()
                .native_item_resolved_at(position, reference.get())
            {
                return Err(format!(
                    "M05 door appearance {} is unresolved at {position:?}",
                    item.appearance_id
                )
                .into());
            }
            match item.origin {
                MapOrigin::BaseOrdinal {
                    object_revision, ..
                } => Ok((item.appearance_id, object_revision)),
                _ => Err("M05 door has no base placement".into()),
            }
        }
        _ => Err("M05 door is absent from the native scene".into()),
    }
}

async fn replay(
    records: Vec<Record>,
    character_id: CharacterId,
    door: Option<(TileCoord, u16, u16)>,
) -> Result<(), Error> {
    let mut commands = Vec::new();
    let mut preceding_sequence = 0;
    for (direction, frame) in &records {
        let envelope = wire::decode_wire_envelope(frame)?;
        match (*direction, envelope.message_type()) {
            (b'C', MessageType::ClientCommand) => {
                commands.push((frame.clone(), preceding_sequence));
            }
            (b'S', _) => {
                preceding_sequence = preceding_sequence.max(envelope.server_sequence());
            }
            _ => {}
        }
    }
    let (transport, mut peer) = tokio::io::duplex(256 * 1024);
    let (ready, mut next_command) = tokio::sync::mpsc::unbounded_channel();
    let replay_peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut peer).await?;
        if wire::decode_wire_envelope(&bootstrap)?.message_type() != MessageType::ClientBootstrap {
            return Err("M05 replay did not send bootstrap".into());
        }
        for (direction, frame) in records {
            match direction {
                b'S' => write_frame(&mut peer, &frame).await?,
                b'C' => {
                    let envelope = wire::decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::ClientCommand {
                        ready.send(
                            envelope
                                .client_command(envelope.connection_generation())?
                                .command_id,
                        )?;
                    }
                    let actual = read_frame(&mut peer).await?;
                    if actual != frame {
                        return Err("M05 native output differs from the captured command".into());
                    }
                }
                _ => return Err("invalid M05 capture direction".into()),
            }
        }
        Ok::<(), Error>(())
    });
    let mut session = Session::admit(
        transport,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id,
            admission_material: b"offline-m05-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    let (link, mut inputs, outbox) = play_channel();
    outbox.world_context_initialize(session.is_selected(28), session.is_selected(11));
    let mut uses = 0;
    let mut logout = false;
    for (frame, preceding_sequence) in commands {
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(envelope.connection_generation())?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut ready = false;
        while !ready || session.last_server_sequence() < preceding_sequence {
            if let Ok(id) = next_command.try_recv() {
                assert_eq!(id, command.command_id);
                ready = true;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "M05 command {} did not reach its captured boundary",
                    command.command_id
                )
                .into());
            }
            session.service_liveness(Duration::from_millis(5)).await?;
        }
        match command.command_type {
            wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                let direction = wire::world_spatial::decode_step_intent_selected(
                    session.selected_capabilities(),
                    command.payload,
                )
                .map_err(|error| format!("M05 captured step payload: {error:?}"))?;
                let _ = session.step(direction).await?;
            }
            wire::world_object::COMMAND_TYPE_USE_INTENT => {
                let (tile, closed, open) = door.ok_or("M05 unexpected use on final admission")?;
                let (before, after) = match uses {
                    0 => ((closed, 0), (open, 1)),
                    1 => ((open, 1), (open, 1)),
                    2 => ((open, 1), (closed, 2)),
                    _ => return Err("M05 replay found an extra door command".into()),
                };
                let position = session.world_spatial().actor_position;
                let make_view = |session: &Session<_>| {
                    PlayView::new(
                        TileCoord::new(position.x, position.y),
                        position.floor,
                        session.world_object_overlay(),
                    )?
                    .with_join_scene(session)
                };
                let mut view = make_view(&session)?;
                assert_eq!(scene_door(&view, tile)?, before);
                assert!(view.modifier_click(tile, &link, Modifier::Control));
                let PlayCommand::WorldContext(native) = inputs.try_recv()? else {
                    return Err("M05 native input failed to dispatch USE".into());
                };
                outbox.world_context_run(&mut session, &native).await?;
                let feedback = if uses == 1 {
                    "Use: occupied"
                } else {
                    "Use: completed"
                };
                assert_eq!(link.world_context_feedback().as_deref(), Some(feedback));
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                loop {
                    let next = make_view(&session)?;
                    if scene_door(&next, tile)? == after {
                        break;
                    }
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    session.wait_for_events(remaining).await?;
                }
                uses += 1;
            }
            wire::logout::COMMAND_TYPE_LOGOUT_INTENT => {
                let reply = session.logout().await?;
                session.drain_through_logout(reply).await?;
                logout = true;
            }
            _ => return Err("M05 capture contains an unrelated command".into()),
        }
    }
    if !logout || uses != if door.is_some() { 3 } else { 0 } {
        return Err("M05 capture is missing a door transaction or logout".into());
    }
    tokio::time::timeout(Duration::from_secs(5), replay_peer).await???;
    Ok(())
}

#[test]
#[ignore = "requires the live M05 node-boot wire capture"]
fn m05_replays_four_live_door_transitions() -> Result<(), Error> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("M05 capture directory is required")?;
    let root = Path::new(&root);
    let character = CharacterId::decode(&std::fs::read(root.join("m05.character"))?)?;
    let [basic, key, relog] = open_capture(&root.join("m05.wire"))?
        .try_into()
        .map_err(|_| "M05 requires two live door sessions and the final relog")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        replay(
            basic,
            character,
            Some((TileCoord::new(32402, 32235), 2177, 2178)),
        )
        .await?;
        replay(
            key,
            character,
            Some((TileCoord::new(32379, 32198), 1629, 1630)),
        )
        .await?;
        replay(relog, character, None).await?;
        Ok::<(), Error>(())
    })?;
    println!("M05_NATIVE_REPLAY status=PASS transitions=4");
    Ok(())
}
