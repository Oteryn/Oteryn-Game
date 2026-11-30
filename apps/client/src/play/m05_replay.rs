//! Replay the four live door publications through native input, Session, and scene selection.
use super::{GroundItem, PlayView, Stepper, play_channel, session_stepper::publish};
use crate::combat_input::PlayCommand;
use crate::input::StepDir;
use oteryn_input_actions::Modifier;
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{self, MessageType};
use oteryn_session::world_map::{MapDefinition, MapOrigin};
use oteryn_session::{
    Admission, CharacterId, Session, StepDirection, StepDisposition, read_frame, write_frame,
};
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

#[derive(Clone, Copy)]
struct DoorReplay {
    tile: TileCoord,
    closed: u16,
    open: u16,
    return_west: bool,
}

const BASIC: DoorReplay = DoorReplay {
    tile: TileCoord::new(32402, 32235),
    closed: 2177,
    open: 2178,
    return_west: true,
};

const KEY: DoorReplay = DoorReplay {
    tile: TileCoord::new(32379, 32198),
    closed: 1629,
    open: 1630,
    return_west: false,
};

async fn replay(
    records: Vec<Record>,
    character_id: CharacterId,
    door: Option<DoorReplay>,
    relog_door: Option<(TileCoord, (u16, u64), TileCoord)>,
) -> Result<([u8; 16], TileCoord), Error> {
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
    let initialize_door_controls = |session: &Session<_>| {
        outbox.map_initialize(session.feature_snapshot(17), session.world_position());
        outbox.world_context_initialize(session.is_selected(28), session.is_selected(11));
    };
    initialize_door_controls(&session);
    let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
    let session_id = *session.join_snapshot().game_session_id.as_bytes();
    let mut held = Vec::new();
    let mut threshold_steps = [0; 6];
    let mut relog_steps = 0;
    let tick = |view: &mut PlayView| {
        view.tick(&link)
            .map_err(|error| format!("M05 play tick: {error:?}"))
    };
    publish(&mut session, &outbox, &mut held);
    tick(&mut view)?;
    if outbox.scope_needs_initialize() {
        initialize_door_controls(&session);
    }
    if let Some((tile, closed, landing)) = relog_door {
        assert_eq!(view.own, landing);
        assert_eq!(scene_door(&view, tile)?, closed);
    }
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
            if !ready || session.last_server_sequence() < preceding_sequence {
                session.service_liveness(Duration::from_millis(5)).await?;
                publish(&mut session, &outbox, &mut held);
                tick(&mut view)?;
            }
        }
        assert_eq!(session.last_server_sequence(), preceding_sequence);
        if relog_door.is_some()
            && relog_steps == 0
            && command.command_type != wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
        {
            return Err(
                "M05 fresh relog must probe the closed threshold before any other command".into(),
            );
        }
        match command.command_type {
            wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                let direction = wire::world_spatial::decode_step_intent_selected(
                    session.selected_capabilities(),
                    command.payload,
                )
                .map_err(|error| format!("M05 captured step payload: {error:?}"))?;
                let direction = match direction {
                    StepDirection::North => StepDir::North,
                    StepDirection::East => StepDir::East,
                    StepDirection::South => StepDir::South,
                    StepDirection::West => StepDir::West,
                    StepDirection::NorthEast => StepDir::NorthEast,
                    StepDirection::SouthEast => StepDir::SouthEast,
                    StepDirection::SouthWest => StepDir::SouthWest,
                    StepDirection::NorthWest => StepDir::NorthWest,
                };
                let before = view.own;
                let relog_probe = relog_steps == 0 && relog_door.is_some();
                if relog_probe {
                    let (tile, closed, landing) = relog_door.ok_or("M05 relog door missing")?;
                    assert_eq!(before, landing);
                    assert_eq!(direction.from(before), tile);
                    assert_eq!(scene_door(&view, tile)?, closed);
                }
                let expected = door.and_then(|door| {
                    let west = TileCoord::new(door.tile.x - 1, door.tile.y);
                    let east = TileCoord::new(door.tile.x + 1, door.tile.y);
                    match (uses, before, direction) {
                        (0 | 1, at, StepDir::East) if at == west => Some(uses),
                        (2, at, StepDir::West) if at == east => Some(2),
                        (3, at, StepDir::West) if door.return_west && at == east => Some(3),
                        (3, at, StepDir::West) if door.return_west && at == door.tile => Some(4),
                        (4, at, StepDir::East) if door.return_west && at == west => Some(5),
                        _ => None,
                    }
                });
                view.arrow(direction);
                let native = loop {
                    tick(&mut view)?;
                    match inputs.try_recv() {
                        Ok(PlayCommand::Step(native)) => break native,
                        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                            if tokio::time::Instant::now() < deadline =>
                        {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        _ => return Err("M05 native arrow did not dispatch a step".into()),
                    }
                };
                assert_eq!(native, direction);
                if view.prewalk.is_some() {
                    assert_eq!(view.own, direction.from(before));
                }
                let outcome =
                    super::session_loop::run_step(&mut session, &outbox, &mut held, native).await?;
                assert_eq!(outcome.command_id, command.command_id);
                tick(&mut view)?;
                if let Some(index) = expected {
                    threshold_steps[index] += 1;
                }
                if relog_probe || matches!(expected, Some(0 | 2 | 5)) {
                    assert_eq!(outcome.disposition, StepDisposition::Blocked);
                    assert_eq!(view.own, before);
                    assert!(view.prewalk.is_none());
                    assert!(view.walk.is_none());
                    assert!(!view.in_flight);
                    relog_steps += usize::from(relog_probe);
                } else {
                    assert_eq!(outcome.disposition, StepDisposition::Moved);
                    if expected.is_some() {
                        assert_eq!(view.own, direction.from(before));
                    }
                }
            }
            wire::world_object::COMMAND_TYPE_USE_INTENT => {
                let DoorReplay {
                    tile,
                    closed,
                    open,
                    return_west,
                } = door.ok_or("M05 unexpected use on final admission")?;
                let west = TileCoord::new(tile.x - 1, tile.y);
                let east = TileCoord::new(tile.x + 1, tile.y);
                let (before, after, origin, destination) = match uses {
                    0 => ((closed, 0), (open, 1), west, west),
                    1 => ((open, 1), (closed, 2), tile, east),
                    2 if return_west => ((closed, 2), (open, 3), east, east),
                    3 if return_west => ((open, 3), (closed, 4), west, west),
                    _ => return Err("M05 replay found an extra door command".into()),
                };
                assert_eq!(view.own, origin);
                assert_eq!(scene_door(&view, tile)?, before);
                assert!(view.modifier_click(tile, &link, Modifier::Control));
                let PlayCommand::WorldContext(native) = inputs.try_recv()? else {
                    return Err("M05 native input failed to dispatch USE".into());
                };
                outbox.world_context_run(&mut session, &native).await?;
                publish(&mut session, &outbox, &mut held);
                tick(&mut view)?;
                if view.world_context_feedback.as_deref() != Some("Use: completed") {
                    return Err(format!(
                        "M05 native use at {origin:?} refused: {:?}",
                        view.world_context_feedback
                    )
                    .into());
                }
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                loop {
                    let observed = scene_door(&view, tile)?;
                    if observed == after && view.own == destination {
                        break;
                    }
                    if (observed != before && observed != after)
                        || (view.own != origin && view.own != destination)
                        || tokio::time::Instant::now() >= deadline
                    {
                        return Err(format!(
                            "M05 native door state {observed:?} at {:?}, expected {after:?} at {destination:?}", view.own
                        )
                        .into());
                    }
                    session.service_liveness(Duration::from_millis(5)).await?;
                    publish(&mut session, &outbox, &mut held);
                    tick(&mut view)?;
                }
                uses += 1;
            }
            wire::logout::COMMAND_TYPE_LOGOUT_INTENT => {
                view.logout();
                tick(&mut view)?;
                if !matches!(inputs.try_recv()?, PlayCommand::Logout) {
                    return Err("M05 native logout input did not dispatch".into());
                }
                let reply = session.logout().await?;
                assert_eq!(reply.command_id, command.command_id);
                assert!(session.take_duplicate_outcomes().is_empty());
                session.drain_through_logout(reply).await?;
                logout = true;
            }
            _ => return Err("M05 capture contains an unrelated command".into()),
        }
    }
    let expected_uses = door.map_or(0, |door| if door.return_west { 4 } else { 2 });
    if !logout || uses != expected_uses {
        return Err("M05 capture is missing a door transaction or logout".into());
    }
    assert_eq!(
        threshold_steps,
        match expected_uses {
            4 => [1; 6],
            2 => [1, 1, 1, 0, 0, 0],
            _ => [0; 6],
        }
    );
    assert_eq!(relog_steps, usize::from(relog_door.is_some()));
    tokio::time::timeout(Duration::from_secs(5), replay_peer).await???;
    Ok((session_id, view.own))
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
        let (basic_id, _) = replay(basic, character, Some(BASIC), None).await?;
        let (key_id, _) = replay(
            key,
            character,
            Some(KEY),
            Some((BASIC.tile, (BASIC.closed, 4), TileCoord::new(32401, 32235))),
        )
        .await?;
        let (relog_id, position) = replay(
            relog,
            character,
            None,
            Some((KEY.tile, (KEY.closed, 2), TileCoord::new(32380, 32198))),
        )
        .await?;
        assert_ne!(basic_id, key_id);
        assert_ne!(basic_id, relog_id);
        assert_ne!(key_id, relog_id);
        assert_eq!(position, TileCoord::new(32380, 32198));
        Ok::<(), Error>(())
    })?;
    println!("M05_NATIVE_REPLAY status=PASS transitions=6");
    Ok(())
}

#[test]
#[ignore = "requires a saved M05 audit capture that accepted Occupied and skipped the relog probe"]
fn m05_rejects_the_audited_occupied_and_missing_relog_probe() -> Result<(), Error> {
    let root =
        std::env::var_os("M05_REJECTED_CAPTURE_DIR").ok_or("M05 audit capture is required")?;
    let root = Path::new(&root);
    let character = CharacterId::decode(&std::fs::read(root.join("m05.character"))?)?;
    let [basic, key, relog] = open_capture(&root.join("m05.wire"))?
        .try_into()
        .map_err(|_| "M05 audit capture requires exactly three sessions")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for (records, door) in [(basic, BASIC), (key, KEY)] {
            let occupied = replay(records, character, Some(door), None)
                .await
                .expect_err("occupied-close refusal must fail the native replay");
            assert!(occupied.to_string().contains("Use: occupied"), "{occupied}");
        }
        // The old final admission is already west of the door. Bind that actual
        // landing here to isolate the missing probe from the old displacement.
        let missing = replay(
            relog,
            character,
            None,
            Some((
                TileCoord::new(32379, 32198),
                (KEY.closed, 2),
                TileCoord::new(32378, 32198),
            )),
        )
        .await
        .expect_err("relogging without a threshold probe must fail the native replay");
        assert_eq!(
            missing.to_string(),
            "M05 fresh relog must probe the closed threshold before any other command"
        );
        println!("M05_AUDIT_NEGATIVE rejected=basic-occupied-close,key-occupied-close,missing-relog-probe");
        Ok(())
    })
}
