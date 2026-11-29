//! Replay the two live admissions and their intervening logout, then verify private minimap memory.
use super::*;
use oteryn_platform_client::native_login::parse_uuid_v7;
use oteryn_protocol_oteryn::CommandStatus;
#[cfg(bevy_shell)]
use oteryn_protocol_oteryn::world_map::{
    STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewSnapshot, decode_world_map_snapshot, in_window,
};
#[cfg(bevy_shell)]
use oteryn_protocol_oteryn::{decode_server_accepted, decode_wire_envelope};
#[cfg(bevy_shell)]
use oteryn_session::{Admission, CharacterId, Session, read_frame};
use std::collections::BTreeSet;
#[cfg(bevy_shell)]
use std::time::Duration;
#[cfg(bevy_shell)]
use tokio::io::{AsyncWriteExt, DuplexStream};

#[cfg(bevy_shell)]
#[path = "e2e_n07d_tests.rs"]
mod replay_tests;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    command_id: u64,
    game_session_id: String,
    #[cfg_attr(not(bevy_shell), allow(dead_code))]
    payload: Vec<u8>,
    server_sequence: u64,
    status: u32,
}

impl Envelope {
    fn check(&self, session: &[u8; 16], command: u64, sequence: u64) -> Result<(), Error> {
        if parse_uuid_v7(&self.game_session_id).as_ref() != Some(session)
            || self.command_id != command
            || self.server_sequence != sequence
            || self.status != CommandStatus::Accepted as u32
        {
            return Err("N07d envelope session, command, sequence or status mismatch".into());
        }
        Ok(())
    }
}

#[cfg(bevy_shell)]
fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn id(value: &str) -> Result<[u8; 16], Error> {
    parse_uuid_v7(value).ok_or_else(|| "N07d capture identifier is not a UUIDv7".into())
}

#[cfg(bevy_shell)]
async fn admit(
    stream: DuplexStream,
    envelope: &Envelope,
    session_id: &[u8; 16],
    world: &str,
    character: CharacterId,
) -> Result<(Session<DuplexStream>, crate::play::PlayView), Error> {
    let accepted_frame = read_frame(&mut envelope.payload.as_slice()).await?;
    let raw = decode_wire_envelope(&accepted_frame)?;
    let accepted = decode_server_accepted(raw.payload())?;
    if accepted.world_id.as_bytes() != &id(world)?
        || accepted.game_session_id.as_bytes() != session_id
        || accepted.next_command_id != envelope.command_id
    {
        return Err("N07d recorded ServerAccepted does not match the live admission".into());
    }
    let session = Session::admit(
        stream,
        Admission {
            appearance_items: None,
            schema_revision: accepted.schema_revision,
            character_id: character,
            admission_material: b"local-replay",
            client_build_id: "n07d-minimap-replay",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    envelope.check(
        session.join_snapshot().game_session_id.as_bytes(),
        session.next_command_id(),
        session.last_server_sequence(),
    )?;
    let view = crate::native_entry::admitted_play_view(&session, character, world)?;
    assert_eq!(
        view.minimap_cache_identity(),
        Some((*character.as_bytes(), world.to_owned()))
    );
    Ok((session, view))
}

fn assert_remembered_cells(minimap: &Minimap, walkable: &BTreeSet<CellPosition>) {
    let remembered: BTreeSet<_> = minimap.cells.keys().copied().collect();
    assert_eq!(
        remembered, *walkable,
        "remembered minimap coordinates differ from captured walkable terrain"
    );
}

#[cfg(bevy_shell)]
fn pinned_digest(hex: &str) -> Result<[u8; 32], Error> {
    if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("N07d invalid pinned cache digest".into());
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)?;
    }
    Ok(digest)
}

#[cfg(bevy_shell)]
fn binding(map: &WorldMapViewSnapshot) -> ([u8; 32], [u8; 32], u64) {
    (
        map.header.content_generation,
        map.header.bundle_digest,
        map.header.reset_epoch,
    )
}

#[cfg(bevy_shell)]
fn replay() -> Result<(), Error> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("N07d live capture directory is required")?;
    let root = std::path::Path::new(&root);
    let expected = std::fs::read_to_string(root.join("n07d-expected.txt"))?;
    if root.as_os_str() != value(&expected, "capture_dir")? {
        return Err("N07d capture belongs to a different run directory".into());
    }
    let first: Envelope =
        serde_json::from_slice(&std::fs::read(root.join("n07d-admission.json"))?)?;
    let step: Envelope = serde_json::from_slice(&std::fs::read(root.join("n07d-step.json"))?)?;
    let logout: Envelope = serde_json::from_slice(&std::fs::read(root.join("n07d-logout.json"))?)?;
    let second: Envelope = serde_json::from_slice(&std::fs::read(root.join("n07d-relog.json"))?)?;
    let checkpoints: [(Envelope, Envelope); 4] =
        serde_json::from_slice(&std::fs::read(root.join("n07d-checkpoints.json"))?)?;
    let terrain = std::fs::read(root.join("n07d-snapshot.bin"))?;
    let moved_terrain =
        decode_world_map_snapshot(&std::fs::read(root.join("n07d-moved-snapshot.bin"))?)
            .map_err(|error| format!("N07d invalid moved viewport reference: {error:?}"))?;
    let ground: (BTreeSet<CellPosition>, BTreeSet<CellPosition>) =
        serde_json::from_slice(&std::fs::read(root.join("n07d-ground.json"))?)?;
    // The production host shuts down its own runtime when dropped.
    let mut host = crate::bevy_shell::N07dHost::new(true)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(verify(
            ([first, step, logout, second], checkpoints),
            (terrain, moved_terrain),
            ground,
            &expected,
            &mut host,
        ))
}

#[cfg(bevy_shell)]
fn require_moved_step(payload: &[u8], capabilities: &[u32]) -> Result<(), Error> {
    use oteryn_protocol_oteryn::{refusal_detail, world_spatial::*};
    let (payload, detail) = if capabilities.contains(&66) {
        refusal_detail::split_refusal_detail(payload).map_err(|error| format!("{error:?}"))?
    } else {
        (payload, None)
    };
    let step = decode_step_result_profile(
        payload,
        capabilities.contains(&CAPABILITY_PACED_MOVEMENT_V1),
        capabilities.contains(&CAPABILITY_DIAGONAL_MOVEMENT_V1),
    )
    .map_err(|error| format!("{error:?}"))?;
    if step.disposition != StepDisposition::Moved || detail.is_some() {
        return Err(format!("N07d expected typed Moved, got {:?}", step.disposition).into());
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn n07d_rejects_blocked_step_even_with_accepted_status() -> Result<(), Error> {
    use oteryn_protocol_oteryn::world_spatial::{StepDisposition, encode_step_result};
    assert!(require_moved_step(&encode_step_result(StepDisposition::Blocked), &[]).is_err());
    require_moved_step(&encode_step_result(StepDisposition::Moved), &[])
}

#[cfg(bevy_shell)]
async fn check_reply(
    receipt: &Envelope,
    session: &[u8; 16],
    command: u64,
    step_profile: Option<&[u32]>,
) -> Result<(), Error> {
    use oteryn_protocol_oteryn::{
        MessageType, decode_command_result, decode_state_delta, item_view,
    };
    let mut frames = receipt.payload.as_slice();
    let mut seen_result = false;
    while !frames.is_empty() {
        let bytes = read_frame(&mut frames).await?;
        let frame = decode_wire_envelope(&bytes)?;
        match frame.message_type() {
            MessageType::CommandResult
                if !seen_result && frame.server_sequence() == receipt.server_sequence =>
            {
                let result = decode_command_result(frame.payload())?;
                assert_eq!(result.command_id, command);
                assert_eq!(result.status, CommandStatus::Accepted);
                receipt.check(session, command, frame.server_sequence())?;
                if let Some(capabilities) = step_profile {
                    require_moved_step(result.payload, capabilities)?;
                } else {
                    use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
                    assert_eq!(
                        decode_logout_result(result.payload)
                            .map_err(|error| format!("{error:?}"))?,
                        LogoutResult::Accepted,
                    );
                    assert!(
                        frames.is_empty(),
                        "N07d trailing frames after logout receipt"
                    );
                }
                seen_result = true;
            }
            _ if step_profile.is_none() => {
                return Err("N07d unexpected frame before logout receipt".into());
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload())?;
                assert!(
                    !matches!(
                        delta.domain_id,
                        item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                            | item_view::STATE_DOMAIN_OPEN_CONTAINER
                            | oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
                    ),
                    "N07d unexpected inventory or container delta during east step: {delta:?}"
                );
            }
            MessageType::LivenessProbe => {}
            other => return Err(format!("N07d unexpected {other:?} during east step").into()),
        }
    }
    if !seen_result {
        return Err("N07d recorded reply sequence missing".into());
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[tokio::test]
async fn n07d_logout_receipt_rejects_an_earlier_result() -> Result<(), Error> {
    let game_session_id = "01a224c6-5bc4-7edf-834d-fdd8a50be3c5";
    let session = id(game_session_id)?;
    let mut receipt = Envelope {
        command_id: 2,
        game_session_id: game_session_id.into(),
        payload: vec![
            0, 0, 0, 16, 8, 8, 16, 1, 24, 4, 34, 8, 8, 2, 16, 1, 42, 2, 8, 1,
        ],
        server_sequence: 4,
        status: CommandStatus::Accepted as u32,
    };
    check_reply(&receipt, &session, 2, None).await?;
    let mut earlier = receipt.payload.clone();
    // The fixture uses a one-byte server_sequence varint.
    earlier[9] = 3;
    receipt.payload.splice(..0, earlier);
    let Err(error) = check_reply(&receipt, &session, 2, None).await else {
        return Err("N07d accepted an extra result before logout".into());
    };
    assert_eq!(
        error.to_string(),
        "N07d unexpected frame before logout receipt"
    );
    Ok(())
}

#[cfg(bevy_shell)]
async fn verify(
    ([first, step, logout, second], checkpoints): ([Envelope; 4], [(Envelope, Envelope); 4]),
    (terrain, moved_terrain): (Vec<u8>, WorldMapViewSnapshot),
    ground: (BTreeSet<CellPosition>, BTreeSet<CellPosition>),
    expected: &str,
    host: &mut crate::bevy_shell::N07dHost,
) -> Result<(), Error> {
    let appearances = pinned_appearances()?;
    let first_id = id(value(expected, "first_session")?)?;
    let second_id = id(value(expected, "second_session")?)?;
    if first_id == second_id {
        return Err("N07d relog needs a different game session".into());
    }
    let world_text = value(expected, "world")?;
    let character = CharacterId::decode(&id(value(expected, "character")?)?)?;
    let (client, mut peer) = tokio::io::duplex(
        first
            .payload
            .len()
            .max(second.payload.len())
            .max(logout.payload.len())
            .max(step.payload.len()),
    );
    let first_wire = first.payload.clone();
    let step_wire = step.payload.clone();
    let logout_wire = logout.payload.clone();
    let step_command = step.command_id;
    let logout_command = logout.command_id;
    let first_peer = tokio::spawn(async move {
        use oteryn_protocol_oteryn::{logout, world_spatial};
        read_frame(&mut peer).await?;
        peer.write_all(&first_wire).await?;
        let bytes = read_frame(&mut peer).await?;
        let wire = decode_wire_envelope(&bytes)?;
        let generation = wire.connection_generation();
        let command = wire.client_command(generation)?;
        assert_eq!(command.command_id, step_command);
        assert_eq!(
            command.command_type,
            world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
        );
        assert_eq!(
            world_spatial::decode_step_intent(command.payload)
                .map_err(|error| format!("{error:?}"))?,
            world_spatial::StepDirection::East
        );
        peer.write_all(&step_wire).await?;
        let bytes = read_frame(&mut peer).await?;
        let wire = decode_wire_envelope(&bytes)?;
        let command = wire.client_command(generation)?;
        assert_eq!(command.command_id, logout_command);
        assert_eq!(command.command_type, logout::COMMAND_TYPE_LOGOUT_INTENT);
        logout::decode_logout_intent(command.payload).map_err(|error| format!("{error:?}"))?;
        peer.write_all(&logout_wire).await?;
        Ok::<_, Error>(())
    });
    let (session, view) = admit(client, &first, &first_id, world_text, character).await?;
    let snapshot = session
        .gated_snapshot(STATE_DOMAIN_WORLD_MAP_VIEW)
        .ok_or("N07d missing admitted map")?;
    assert_eq!(snapshot.revision.to_string(), value(expected, "revision")?);
    assert_eq!(snapshot.payload, terrain);
    let expected_map = decode_world_map_snapshot(&terrain).map_err(|error| format!("{error:?}"))?;
    let (walkable, moved_ground) = ground;
    assert_eq!(map_ground(&expected_map), walkable);
    assert!(!walkable.is_empty());
    let map = session
        .world_map_snapshot()
        .ok_or("N07d malformed admitted map")?;
    let origin = map.header.origin;
    assert_eq!(
        format!("{},{},{}", origin.x, origin.y, origin.floor),
        value(expected, "origin")?
    );
    assert_eq!(
        map.header.first_visible_floor.to_string(),
        value(expected, "first_visible_floor")?
    );
    let pinned_binding = (
        pinned_digest(value(expected, "content_generation")?)?,
        pinned_digest(value(expected, "bundle_digest")?)?,
        value(expected, "reset_epoch")?.parse()?,
    );
    assert_eq!(binding(&map), pinned_binding);
    assert_eq!(map.tiles.len().to_string(), value(expected, "tiles")?);

    let (link, commands, outbox) = crate::play::play_channel();
    host.admit(view, link);
    let pixels = host.minimap_pixels()?;
    let first_colors =
        assert_projected_ground(host.view()?, &map, None, &walkable, &pixels, &appearances)?;
    {
        let minimap = super::lock(&host.view()?.minimap);
        assert_eq!(
            minimap.cells.len().to_string(),
            value(expected, "walkable")?
        );
        assert_remembered_cells(&minimap, &walkable);
    }
    let destination = oteryn_session::ActorPosition {
        x: origin.x + 1,
        ..origin
    };
    let cache_path = super::lock(&host.view()?.minimap)
        .path()
        .ok_or("N07d missing live cache binding")?;
    assert!(
        !cache_path.exists(),
        "N07d expected fresh cache before periodic save"
    );
    let expected_first_disk: BTreeSet<_> = first_colors
        .iter()
        .map(|(&(floor, x, y), &color)| [i32::from(floor), x, y, i32::from(color)])
        .collect();
    // Let the ordinary host schedule write exploration before any marker or logout action.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            host.poll();
            if super::lock(&host.view()?.minimap).save_task.is_none()
                && let Some(saved) = Saved::read_from(&cache_path)?
            {
                assert_eq!(saved.cells.len(), expected_first_disk.len());
                assert_eq!(
                    saved.cells.into_iter().collect::<BTreeSet<_>>(),
                    expected_first_disk
                );
                assert!(saved.markers.is_empty());
                return Ok::<_, Error>(());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(|_| "N07d periodic exploration save did not complete")??;
    host.view_mut()?.set_live_map(&map)?;
    {
        let cache = super::lock(&host.view()?.minimap);
        assert_eq!(
            cache.cells, first_colors,
            "N07d repeated snapshot changed exploration"
        );
        assert!(
            !cache.cells_dirty,
            "N07d repeated snapshot dirtied exploration"
        );
    }
    let marker = Marker {
        x: origin.x,
        y: origin.y,
        floor: origin.floor,
        label: "Mark".into(),
        color: 0,
    };
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    host.drag_minimap([4, 0])?;
    assert_eq!(
        host.view()?.minimap_camera(),
        (origin.x + 4, origin.y, origin.floor, 1, false)
    );
    let before_shortcut = std::fs::read(&cache_path)?;
    host.route(create_mark_key()?);
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    assert_eq!(std::fs::read(&cache_path)?, before_shortcut);
    host.click_minimap_button("Save mark")?;
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&marker)
    );
    wait_for_saved_marks(host, &cache_path, std::slice::from_ref(&marker)).await?;
    host.open_mark_menu_at_cell([11, 12])?;
    host.click_minimap_button("Delete Mark")?;
    wait_for_saved_marks(host, &cache_path, &[]).await?;

    let clicked_mark = Marker {
        x: origin.x + 2,
        ..marker.clone()
    };
    host.open_mark_menu_at_cell([13, 12])?;
    host.click_minimap_button("Set Mark")?;
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    host.click_minimap_button("Save mark")?;
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&clicked_mark)
    );
    wait_for_saved_marks(host, &cache_path, std::slice::from_ref(&clicked_mark)).await?;
    host.open_mark_menu_at_cell([13, 12])?;
    host.click_minimap_button("Delete Mark")?;
    wait_for_saved_marks(host, &cache_path, &[]).await?;

    host.click_minimap_button("Rose centre")?;
    host.open_mark_menu_at_cell([15, 12])?;
    host.click_minimap_button("Set Mark")?;
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    assert!(
        Saved::read_from(&cache_path)?
            .ok_or("N07d baseline save missing")?
            .markers
            .is_empty()
    );
    host.click_minimap_button("Save mark")?;
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&marker)
    );
    wait_for_saved_marks(host, &cache_path, std::slice::from_ref(&marker)).await?;
    let step_capabilities = session.selected_capabilities().to_vec();
    check_reply(&logout, &first_id, step.command_id + 1, None).await?;
    let worker = tokio::spawn(crate::play::run_session(session, commands, outbox));
    host.drag_minimap([4, 0])?;
    let zoom = 1;
    assert_eq!(
        host.view()?.minimap_camera(),
        (origin.x + 4, origin.y, origin.floor, zoom, false)
    );
    host.step_east()?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            host.poll();
            let view = host.view()?;
            if view.minimap_camera()
                == (destination.x, destination.y, destination.floor, zoom, true)
                && moved_ground
                    .iter()
                    .all(|point| super::lock(&view.minimap).cells.contains_key(point))
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        Ok::<_, Error>(())
    })
    .await??;
    check_reply(&step, &first_id, first.command_id, Some(&step_capabilities)).await?;
    let moved_view = host.view()?;
    assert_eq!(
        moved_view.satellite_player(),
        (destination.x, destination.y, destination.floor),
        "N07d post-step actor position"
    );
    assert_eq!(
        moved_view.scene.minimap_origin,
        Some(destination),
        "N07d post-step map origin"
    );
    let projected_ground: BTreeSet<_> = moved_view
        .scene
        .minimap_memory
        .tiles
        .iter()
        .filter(|&&(x, y, floor, speed)| {
            speed > 0
                && floor >= destination.floor
                && in_window(destination, oteryn_session::ActorPosition { x, y, floor })
        })
        .map(|&(x, y, floor, _)| (floor, x, y))
        .collect();
    assert_eq!(
        projected_ground, moved_ground,
        "N07d exact post-step viewport ground"
    );

    assert_eq!(moved_terrain.header.origin, destination);
    assert_eq!(moved_terrain.header.first_visible_floor, destination.floor);
    assert_eq!(binding(&moved_terrain), pinned_binding);
    let moved_pixels = host.minimap_pixels()?;
    assert_projected_ground(
        host.view()?,
        &moved_terrain,
        Some(&map),
        &moved_ground,
        &moved_pixels,
        &appearances,
    )?;

    let retained: BTreeSet<_> = walkable
        .iter()
        .copied()
        .filter(|&(floor, x, y)| {
            !in_window(destination, oteryn_session::ActorPosition { floor, x, y })
        })
        .collect();
    assert!(
        !retained.is_empty(),
        "N07d needs ground that the relog viewport cannot reconstruct"
    );
    let union: BTreeSet<_> = moved_ground.union(&retained).copied().collect();
    let view = host.view()?;
    let remembered = super::lock(&view.minimap).cells.clone();
    for key in &retained {
        assert_eq!(
            remembered.get(key),
            first_colors.get(key),
            "N07d movement changed retained colour at {key:?}"
        );
    }
    assert!(
        moved_ground.difference(&walkable).next().is_some(),
        "N07d needs newly explored cells"
    );
    let before_logout = std::fs::read(&cache_path)?;
    let before = Saved::read_from(&cache_path)?.ok_or("N07d baseline save missing")?;
    assert!(moved_ground.difference(&walkable).all(|&(floor, x, y)| {
        !before
            .cells
            .iter()
            .any(|cell| cell[..3] == [i32::from(floor), x, y])
    }));
    // Keep the final cache owner alive so dropping the view cannot save it.
    let retained_cache = view.minimap.clone();
    let periodic_deadline = {
        let cache = super::lock(&retained_cache);
        assert!(
            cache.cells_dirty,
            "N07d movement needs a pending save at logout"
        );
        assert!(
            cache.save_task.is_none(),
            "N07d movement was already scheduled for save"
        );
        tokio::time::Instant::from_std(cache.saved_at + cache.retry_delay)
    };
    assert_remembered_cells(&super::lock(&view.minimap), &union);
    let pre_logout_feedback = super::lock(&retained_cache).feedback.clone();
    host.logout()?;
    tokio::time::timeout_at(periodic_deadline, async {
        while !host.logged_out() {
            host.poll_owner();
            assert_eq!(
                super::lock(&retained_cache).feedback,
                pre_logout_feedback,
                "N07d logout flush reported a failure before completion"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "N07d logout response missed the existing periodic-save deadline")?;
    worker.await?;
    first_peer.await??;
    tokio::time::timeout_at(periodic_deadline, async {
        while host.has_retired_saves() {
            host.poll_owner();
            assert_eq!(
                super::lock(&retained_cache).feedback,
                pre_logout_feedback,
                "N07d logout flush reported a failure before completion"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(|_| "N07d retired save missed the existing periodic-save deadline")?;
    assert_ne!(
        std::fs::read(&cache_path)?,
        before_logout,
        "N07d logout did not flush newly explored terrain"
    );
    let saved = Saved::read_from(&cache_path)?.ok_or("N07d logout cache missing")?;
    let expected_disk: BTreeSet<_> = remembered
        .iter()
        .map(|(&(floor, x, y), &color)| [i32::from(floor), x, y, i32::from(color)])
        .collect();
    assert_eq!(saved.cells.len(), expected_disk.len());
    assert_eq!(
        saved.cells.into_iter().collect::<BTreeSet<_>>(),
        expected_disk
    );
    assert_eq!(saved.markers, std::slice::from_ref(&marker));

    assert!(
        tokio::time::Instant::now() < periodic_deadline,
        "N07d logout save reached the periodic deadline"
    );
    drop(retained_cache);

    let mut relogs = MarkerRelogs {
        world: world_text,
        character,
        checkpoints: checkpoints.iter(),
        peer: None,
        worker: None,
    };
    let relogged_map = relogs.admit(host, &second, &second_id).await?;
    assert_eq!(binding(&relogged_map), pinned_binding);
    assert_eq!(
        host.view()?.satellite_player(),
        (destination.x, destination.y, destination.floor)
    );
    assert_eq!(relogged_map.header.origin, destination);
    assert_eq!(relogged_map.header.first_visible_floor, destination.floor);
    assert_eq!(map_ground(&relogged_map), moved_ground);
    // Cells outside the new viewport can only come from the saved cache.
    let pixels = host.minimap_pixels()?;
    assert_projected_ground(
        host.view()?,
        &relogged_map,
        None,
        &moved_ground,
        &pixels,
        &appearances,
    )?;
    {
        let minimap = super::lock(&host.view()?.minimap);
        assert_eq!(minimap.cells, remembered);
        assert_eq!(minimap.markers, std::slice::from_ref(&marker));
    }
    // The saved marker is immediately west of the actor's crosshair.
    let marker_tile = oteryn_renderer::TileCoord::new(
        15 + marker.x - destination.x,
        12 + marker.y - destination.y,
    );
    let [marker_x, marker_y] = oteryn_client_ui::minimap::view()?.tile_to_screen(marker_tile);
    let stride = (oteryn_client_ui::minimap::COLUMNS * oteryn_client_ui::minimap::TILE_PX) as usize;
    let ground = remembered
        .get(&(destination.floor, destination.x, destination.y))
        .ok_or("N07d missing terrain beneath the actor")?;
    assert_player_crosshair(&pixels, [255, 255, 255, 255], palette_rgba(*ground))?;
    assert_eq!(
        pixels[(marker_y as usize + 2) * stride + marker_x as usize + 2],
        palette_rgba(180),
        "N07d restored mark must remain visible beside the actor crosshair"
    );
    check_markers(host, &cache_path, marker, Some(&mut relogs)).await?;
    assert_eq!(relogs.checkpoints.len(), 0);
    assert_eq!(super::lock(&host.view()?.minimap).cells, remembered);

    let (&(_, x, y), &color) = first_colors
        .iter()
        .find(|(key, _)| key.0 == destination.floor && retained.contains(key))
        .ok_or("N07d needs retained terrain on the actor floor")?;
    host.drag_minimap([x - destination.x, y - destination.y])?;
    assert_eq!(
        host.view()?.minimap_camera(),
        (x, y, destination.floor, zoom, false)
    );
    let grid = oteryn_client_ui::minimap::view()?;
    let center = grid.tile_to_screen(oteryn_renderer::TileCoord::new(15, 12));
    assert_sidebar_tile(&host.minimap_pixels()?, center, palette_rgba(color));
    host.click_minimap_button("Rose centre")?;
    assert_eq!(
        host.view()?.minimap_camera(),
        (destination.x, destination.y, destination.floor, zoom, true)
    );
    relogs.finish(host).await
}

#[cfg(bevy_shell)]
fn assert_sidebar_tile(pixels: &[[u8; 4]], at: [f32; 2], rgba: [u8; 4]) {
    use oteryn_client_ui::minimap::{COLUMNS, TILE_PX};
    for y in at[1] as u32..at[1] as u32 + TILE_PX {
        for x in at[0] as u32..at[0] as u32 + TILE_PX {
            assert_eq!(
                pixels[(y * COLUMNS * TILE_PX + x) as usize],
                rgba,
                "N07d final sidebar pixel at ({x}, {y})"
            );
        }
    }
}

#[cfg(bevy_shell)]
#[should_panic(expected = "N07d final sidebar pixel")]
#[test]
fn n07d_rejects_a_later_overpaint_on_correct_terrain() {
    use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX};
    let expected = palette_rgba(6);
    let mut pixels = vec![expected; (COLUMNS * ROWS * TILE_PX * TILE_PX) as usize];
    assert_sidebar_tile(&pixels, [0., 0.], expected);
    pixels[1] = palette_rgba(7);
    assert_sidebar_tile(&pixels, [0., 0.], expected);
}

#[cfg(bevy_shell)]
fn palette_rgba(color: u8) -> [u8; 4] {
    [
        (color / 36 % 6) * 51,
        (color / 6 % 6) * 51,
        (color % 6) * 51,
        255,
    ]
}

#[cfg(bevy_shell)]
fn map_ground(map: &WorldMapViewSnapshot) -> BTreeSet<CellPosition> {
    map.tiles
        .iter()
        .filter(|tile| {
            tile.ground_speed > 0
                && tile.position.floor >= map.header.first_visible_floor
                && in_window(map.header.origin, tile.position)
        })
        .map(|tile| (tile.position.floor, tile.position.x, tile.position.y))
        .collect()
}

#[cfg(bevy_shell)]
fn pinned_appearances() -> Result<oteryn_client_assets::AppearanceIndex, Error> {
    use oteryn_client_assets::{AppearanceIndex, AssetStore, Catalog, world};
    let root = std::path::PathBuf::from(
        std::env::var_os("OTERYN_ASSET_DIR").ok_or("N07d requires pinned appearance assets")?,
    );
    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(world::MANIFEST_PATH),
        world::MANIFEST_SHA256,
    )?;
    let catalog = Catalog::load(&store)?;
    Ok(AppearanceIndex::load(&store, &catalog)?)
}

#[cfg(bevy_shell)]
fn assert_projected_ground(
    view: &crate::play::PlayView,
    map: &WorldMapViewSnapshot,
    previous: Option<&WorldMapViewSnapshot>,
    expected: &BTreeSet<CellPosition>,
    pixels: &[[u8; 4]],
    appearances: &oteryn_client_assets::AppearanceIndex,
) -> Result<BTreeMap<CellPosition, u8>, Error> {
    let memory = &view.scene.minimap_memory;
    assert!(memory.binding.is_some());
    assert_eq!(memory, &view.local.preferences.minimap);
    let projected: BTreeSet<_> = memory.tiles.iter().copied().collect();
    let retained = previous
        .into_iter()
        .flat_map(|snapshot| &snapshot.tiles)
        .filter(|tile| !in_window(map.header.origin, tile.position));
    let snapshot: BTreeSet<_> = map
        .tiles
        .iter()
        .chain(retained)
        .map(|tile| {
            (
                tile.position.x,
                tile.position.y,
                tile.position.floor,
                tile.ground_speed,
            )
        })
        .collect();
    assert!(
        projected == snapshot,
        "N07d exact projected terrain speed mismatch: first unexpected={:?}, first missing={:?}",
        projected.difference(&snapshot).next(),
        snapshot.difference(&projected).next()
    );
    assert_eq!(
        view.minimap_camera(),
        (
            map.header.origin.x,
            map.header.origin.y,
            map.header.origin.floor,
            1,
            true
        )
    );
    let minimap = super::lock(&view.minimap);
    let scene = view.scene();
    let grid = oteryn_client_ui::minimap::view()?;
    let rendered: Vec<_> = crate::bevy_shell::n07d_sidebar_colors(scene).collect();
    let mut verified_pixels = 0;
    let mut verified_fixed_pixel = false;
    let mut expected_colors = BTreeMap::new();
    for tile in &map.tiles {
        let pos = tile.position;
        let key = (pos.floor, pos.x, pos.y);
        if !expected.contains(&key) {
            continue;
        }
        assert!(
            !tile.more,
            "N07d cannot infer a truncated terrain colour at {key:?}"
        );
        let mut color = 0;
        assert!(
            !tile.items.is_empty(),
            "N07d terrain has no appearance at {key:?}"
        );
        for item in &tile.items {
            let appearance = appearances
                .get(u32::from(item.appearance_id))
                .ok_or_else(|| {
                    format!(
                        "N07d missing pinned appearance {} at {key:?}",
                        item.appearance_id
                    )
                })?;
            if let Some(index) = appearance.minimap_color.filter(|index| *index != 0) {
                color = index;
            }
        }
        expected_colors.insert(key, color);
        assert_eq!(
            minimap.cells.get(&key),
            Some(&color),
            "N07d terrain colour at {key:?}"
        );
        let cell = oteryn_renderer::TileCoord::new(
            pos.x - map.header.origin.x + 15,
            pos.y - map.header.origin.y + 12,
        );
        if pos.floor == map.header.origin.floor && grid.contains(cell) {
            let at = grid.tile_to_screen(cell);
            let rgba = palette_rgba(color);
            let overlay = minimap
                .markers
                .iter()
                .find(|marker| (marker.floor, marker.x, marker.y) == key);
            let colors: Vec<_> = rendered
                .iter()
                .filter(|(position, _)| *position == at)
                .map(|(_, pixel)| *pixel)
                .collect();
            let mut expected = vec![rgba];
            if let Some(marker) = overlay {
                expected.push(palette_rgba([180, 5, 30, 210][usize::from(marker.color)]));
            }
            assert_eq!(colors, expected, "N07d sidebar paint order at {key:?}");
            let away_from_own_glyph =
                (pos.x - map.header.origin.x).abs() > 1 || (pos.y - map.header.origin.y).abs() > 1;
            if away_from_own_glyph {
                let rgba = expected[expected.len() - 1];
                assert_sidebar_tile(pixels, at, rgba);
                verified_pixels += 1;
                if at == [28., 24.] {
                    verified_fixed_pixel = true;
                    let origin = map.header.origin;
                    println!(
                        "N07d sidebar pixel (28,24) origin=({},{},{}) tile={key:?} rgba={rgba:?}",
                        origin.x, origin.y, origin.floor
                    );
                }
            }
        }
    }
    assert!(
        verified_pixels > 0,
        "N07d needs visible pinned terrain to verify"
    );
    assert!(
        verified_fixed_pixel,
        "N07d fixed pixel (28,24) was not verified"
    );
    Ok(expected_colors)
}

#[cfg(bevy_shell)]
fn create_mark_key() -> Result<oteryn_input_actions::NormalizedInputEvent, Error> {
    Ok(oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(16)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Alt)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    })
}

#[cfg(bevy_shell)]
async fn wait_for_saved_marks(
    host: &mut crate::bevy_shell::N07dHost,
    path: &Path,
    expected: &[Marker],
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            host.poll();
            if super::lock(&host.view()?.minimap).save_task.is_none()
                && Saved::read_from(path)?.is_some_and(|saved| saved.markers == expected)
            {
                return Ok::<_, Error>(());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(|_| "N07d marks file did not reflect the UI action")?
}

#[cfg(bevy_shell)]
async fn require_final_peer_eof(peer: &mut DuplexStream) -> Result<(), Error> {
    if tokio::io::AsyncReadExt::read(peer, &mut [0]).await? != 0 {
        return Err("N07d unexpected command after final admission".into());
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[tokio::test]
async fn n07d_final_peer_rejects_buffered_command_after_client_closes() -> Result<(), Error> {
    let (mut client, mut peer) = tokio::io::duplex(8);
    client.write_all(&[1]).await?;
    drop(client);
    let error = tokio::spawn(async move { require_final_peer_eof(&mut peer).await })
        .await?
        .expect_err("buffered command must fail the replay");
    assert_eq!(
        error.to_string(),
        "N07d unexpected command after final admission"
    );
    Ok(())
}

#[cfg(bevy_shell)]
struct MarkerRelogs<'a> {
    world: &'a str,
    character: CharacterId,
    checkpoints: std::slice::Iter<'a, (Envelope, Envelope)>,
    peer: Option<tokio::task::JoinHandle<Result<(), Error>>>,
    worker: Option<tokio::task::JoinHandle<()>>,
}

#[cfg(bevy_shell)]
impl MarkerRelogs<'_> {
    async fn admit(
        &mut self,
        host: &mut crate::bevy_shell::N07dHost,
        admission: &Envelope,
        session_id: &[u8; 16],
    ) -> Result<WorldMapViewSnapshot, Error> {
        let (client, mut peer) = tokio::io::duplex(admission.payload.len());
        let wire = admission.payload.clone();
        let next_logout = self
            .checkpoints
            .as_slice()
            .first()
            .map(|(logout, _)| logout);
        if let Some(logout) = next_logout {
            check_reply(logout, session_id, admission.command_id, None).await?;
        }
        let logout = next_logout.map(|logout| (logout.command_id, logout.payload.clone()));
        self.peer = Some(tokio::spawn(async move {
            read_frame(&mut peer).await?;
            peer.write_all(&wire).await?;
            if let Some((command_id, payload)) = logout {
                let bytes = read_frame(&mut peer).await?;
                let frame = decode_wire_envelope(&bytes)?;
                let command = frame.client_command(frame.connection_generation())?;
                assert_eq!(command.command_id, command_id);
                assert_eq!(
                    command.command_type,
                    oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
                );
                oteryn_protocol_oteryn::logout::decode_logout_intent(command.payload)
                    .map_err(|error| format!("{error:?}"))?;
                peer.write_all(&payload).await?;
            } else {
                require_final_peer_eof(&mut peer).await?;
            }
            Ok(())
        }));
        let (session, view) =
            admit(client, admission, session_id, self.world, self.character).await?;
        let map = session
            .world_map_snapshot()
            .ok_or("N07d checkpoint snapshot missing")?;
        let (link, commands, outbox) = crate::play::play_channel();
        self.worker = Some(tokio::spawn(crate::play::run_session(
            session, commands, outbox,
        )));
        host.admit(view, link);
        Ok(map)
    }

    async fn finish(&mut self, host: &mut crate::bevy_shell::N07dHost) -> Result<(), Error> {
        host.close_replay_transport();
        tokio::time::timeout(Duration::from_secs(5), self.join_transport())
            .await
            .map_err(|_| "N07d final replay transport did not close")?
    }

    async fn join_transport(&mut self) -> Result<(), Error> {
        let peer = self.peer.take().ok_or("N07d replay peer missing")?;
        let worker = self.worker.take().ok_or("N07d replay worker missing")?;
        peer.await??;
        worker.await?;
        Ok(())
    }

    async fn checkpoint(
        &mut self,
        host: &mut crate::bevy_shell::N07dHost,
        path: &Path,
        terrain: &BTreeMap<CellPosition, u8>,
        marks: &[Marker],
    ) -> Result<(), Error> {
        let (logout, admission) = self
            .checkpoints
            .next()
            .ok_or("N07d live checkpoint missing")?;
        let new_session = id(&admission.game_session_id)?;
        assert_ne!(new_session, id(&logout.game_session_id)?);
        let (x, y, floor) = host.view()?.satellite_player();
        let old_binding = super::lock(&host.view()?.minimap).binding;
        host.logout()?;
        tokio::time::timeout(Duration::from_secs(5), async {
            while !host.logged_out() {
                host.poll_owner();
                tokio::task::yield_now().await;
            }
            self.join_transport().await
        })
        .await
        .map_err(|_| "N07d checkpoint logout did not retire")??;
        let map = self.admit(host, admission, &new_session).await?;
        assert_eq!(
            (
                map.header.origin.x,
                map.header.origin.y,
                map.header.origin.floor
            ),
            (x, y, floor)
        );
        let pixels = host.minimap_pixels()?;
        let cache = super::lock(&host.view()?.minimap);
        assert_eq!(cache.binding, old_binding);
        assert_eq!(cache.path().as_deref(), Some(path));
        assert_eq!(
            &cache.cells, terrain,
            "N07d exploration after repeated live snapshot"
        );
        assert_eq!(
            cache.markers, marks,
            "N07d marker state after fresh admission"
        );
        let grid = oteryn_client_ui::minimap::view()?;
        // Check the edited or deleted town mark left of the player's glyph.
        let [left, top] = grid.tile_to_screen(oteryn_renderer::TileCoord::new(14, 12));
        let stride =
            (oteryn_client_ui::minimap::COLUMNS * oteryn_client_ui::minimap::TILE_PX) as usize;
        let color = if let Some(mark) = marks.first() {
            assert_eq!((mark.x, mark.y, mark.floor), (x - 1, y, floor));
            [180, 5, 30, 210][usize::from(mark.color)]
        } else {
            *terrain
                .get(&(floor, x - 1, y))
                .ok_or("N07d deleted marker terrain missing")?
        };
        assert_eq!(
            pixels[(top as usize + 2) * stride + left as usize + 2],
            palette_rgba(color),
            "N07d rendered marker tile after fresh admission"
        );
        Ok(())
    }
}

#[cfg(bevy_shell)]
async fn check_markers(
    host: &mut crate::bevy_shell::N07dHost,
    path: &Path,
    mut marker: Marker,
    mut relogs: Option<&mut MarkerRelogs<'_>>,
) -> Result<(), Error> {
    let expected_terrain = super::lock(&host.view()?.minimap).cells.clone();
    let (x, y, floor, zoom, _) = host.view()?.minimap_camera();
    assert_eq!(floor, marker.floor);
    assert_eq!(zoom, 1);
    let mut cell = [15 + marker.x - x, 12 + marker.y - y];
    assert_eq!(
        super::lock(&host.view()?.minimap).position(cell[0], cell[1]),
        Some((marker.x, marker.y, marker.floor))
    );

    for (label, icon, color) in [
        ("Depot", "Green mark icon", 2),
        ("Temple", "Blue mark icon", 1),
    ] {
        host.open_mark_menu_at_cell(cell)?;
        host.click_minimap_button("Edit Mark")?;
        host.enter_mark_description(label)?;
        host.click_minimap_button(icon)?;
        host.click_minimap_button("Save mark")?;
        marker.label = label.into();
        marker.color = color;
        assert_eq!(
            super::lock(&host.view()?.minimap).markers,
            std::slice::from_ref(&marker)
        );
        wait_for_saved_marks(host, path, std::slice::from_ref(&marker)).await?;
        assert_saved_terrain(path, &expected_terrain)?;
        if let Some(relogs) = relogs.as_deref_mut() {
            relogs
                .checkpoint(host, path, &expected_terrain, std::slice::from_ref(&marker))
                .await?;
            let (x, y, _, _, _) = host.view()?.minimap_camera();
            cell = [15 + marker.x - x, 12 + marker.y - y];
        } else {
            assert_reopened_minimap(host, path, &expected_terrain, std::slice::from_ref(&marker))?;
        }
        assert_eq!(host.hovered_mark_description(cell)?.as_deref(), Some(label));
        assert_eq!(host.hovered_mark_description([cell[0], cell[1] + 1])?, None);
    }

    host.open_mark_menu_at_cell(cell)?;
    host.click_minimap_button("Edit Mark")?;
    host.enter_mark_description("  ")?;
    host.click_minimap_button("Save mark")?;
    assert_eq!(
        super::lock(&host.view()?.minimap).feedback,
        format!(
            "Map mark: {}",
            oteryn_client_ui::tr!(
                "Use map coordinates 0-65535, floor 0 to 15 and a label of up to 128 bytes"
            )
        ),
    );
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&marker)
    );
    assert_eq!(
        Saved::read_from(path)?
            .ok_or("N07d edited marks file missing")?
            .markers,
        [marker.clone()]
    );
    host.click_minimap_button("Cancel mark")?;
    let before_invalid_floor = std::fs::read(path)?;
    host.view()?.take_minimap_feedback();
    host.open_mark_editor_for_target((marker.x, marker.y, -5))?;
    host.enter_mark_description(&marker.label)?;
    host.click_minimap_button("Save mark")?;
    assert_eq!(
        host.view()?.take_minimap_feedback(),
        format!(
            "Map mark: {}",
            oteryn_client_ui::tr!(
                "Use map coordinates 0-65535, floor 0 to 15 and a label of up to 128 bytes"
            )
        ),
    );
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&marker)
    );
    assert_eq!(std::fs::read(path)?, before_invalid_floor);
    host.click_minimap_button("Cancel mark")?;
    host.open_mark_menu_at_cell(cell)?;
    host.click_minimap_button("Edit Mark")?;
    host.enter_mark_description("")?;
    host.click_minimap_button("Save mark")?;
    marker.label.clear();
    assert_eq!(
        super::lock(&host.view()?.minimap).markers,
        std::slice::from_ref(&marker)
    );
    wait_for_saved_marks(host, path, std::slice::from_ref(&marker)).await?;
    assert_saved_terrain(path, &expected_terrain)?;
    if let Some(relogs) = relogs.as_deref_mut() {
        relogs
            .checkpoint(host, path, &expected_terrain, std::slice::from_ref(&marker))
            .await?;
        let (x, y, _, _, _) = host.view()?.minimap_camera();
        cell = [15 + marker.x - x, 12 + marker.y - y];
    } else {
        assert_reopened_minimap(host, path, &expected_terrain, std::slice::from_ref(&marker))?;
    }

    assert_eq!(host.hovered_mark_description(cell)?, None);
    host.open_mark_menu_at_cell(cell)?;
    host.click_minimap_button("Delete Mark")?;
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    wait_for_saved_marks(host, path, &[]).await?;
    assert_saved_terrain(path, &expected_terrain)?;
    if let Some(relogs) = relogs {
        relogs
            .checkpoint(host, path, &expected_terrain, &[])
            .await?;
    } else {
        assert_reopened_minimap(host, path, &expected_terrain, &[])?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
fn assert_reopened_minimap(
    host: &crate::bevy_shell::N07dHost,
    path: &Path,
    expected_terrain: &BTreeMap<CellPosition, u8>,
    expected_marks: &[Marker],
) -> Result<(), Error> {
    let active = super::lock(&host.view()?.minimap);
    let mut reopened = Minimap::default();
    reopened.root = active.root.clone();
    reopened.world = active.world.clone();
    reopened.binding = active.binding;
    drop(active);
    assert_eq!(reopened.path().as_deref(), Some(path));
    reopened.load()?;
    assert_eq!(&reopened.cells, expected_terrain, "N07d loaded exploration");
    assert_eq!(reopened.markers, expected_marks, "N07d loaded markers");
    Ok(())
}

#[cfg(bevy_shell)]
fn assert_saved_terrain(path: &Path, expected: &BTreeMap<CellPosition, u8>) -> Result<(), Error> {
    let saved = Saved::read_from(path)?.ok_or("N07d edited cache missing")?;
    let expected: BTreeSet<_> = expected
        .iter()
        .map(|(&(floor, x, y), &color)| [i32::from(floor), x, y, i32::from(color)])
        .collect();
    assert_eq!(saved.cells.len(), expected.len());
    assert_eq!(saved.cells.into_iter().collect::<BTreeSet<_>>(), expected);
    Ok(())
}

#[cfg(bevy_shell)]
fn replay_fixture_view(root: std::path::PathBuf) -> Result<crate::play::PlayView, Error> {
    use oteryn_session::{
        ActorPosition,
        world_map::{MapTile, MapViewHeader},
    };
    let origin = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let mut view = crate::play::PlayView::new(
        oteryn_renderer::TileCoord::new(origin.x, origin.y),
        origin.floor,
        &[],
    )?;
    view.set_preference_character(id("01890a5d-ac96-774b-bcce-b302099a8058")?);
    view.bind_test_minimap(root);
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: origin.floor,
        },
        tiles: vec![MapTile {
            position: ActorPosition {
                x: origin.x + 5,
                ..origin
            },
            ground_speed: 100,
            more: false,
            items: Vec::new(),
        }],
    })?;
    Ok(view)
}

#[cfg(bevy_shell)]
fn assert_player_crosshair(
    pixels: &[[u8; 4]],
    crosshair: [u8; 4],
    ground: [u8; 4],
) -> Result<(), Error> {
    use oteryn_client_ui::minimap::{COLUMNS, TILE_PX, view};
    let [left, top] = view()?.tile_to_screen(oteryn_renderer::TileCoord::new(15, 12));
    let stride = (COLUMNS * TILE_PX) as usize;
    for y in 0..4 {
        for x in 0..4 {
            let expected = if matches!(x, 1 | 2) || matches!(y, 1 | 2) {
                crosshair
            } else {
                ground
            };
            assert_eq!(
                pixels[(top as usize + y) * stride + left as usize + x],
                expected,
                "N07d crosshair pixel at tile offset ({x}, {y})"
            );
        }
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn n07d_crosshair_uses_white_on_land_and_black_on_snow() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let view = replay_fixture_view(root.path().to_owned())?;
    let cache = view.minimap.clone();
    let mut host = crate::bevy_shell::N07dHost::new(true)?;
    host.admit(view, crate::play::play_channel().0);
    for (ground, expected) in [(180, [255, 255, 255, 255]), (179, [0, 0, 0, 255])] {
        super::lock(&cache).cells.insert((7, 100, 200), ground);
        host.view_mut()?.rebuild()?;
        assert_player_crosshair(&host.minimap_pixels()?, expected, palette_rgba(ground))?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn atlas_resize_on_relog_rebinds_minimap_texture() -> Result<(), Error> {
    use oteryn_client_domain::world::CELL_PX;
    use oteryn_client_ui::minimap::{COLUMNS, TILE_PX};
    use oteryn_renderer::{
        lighting::PointLight,
        world::{ATLAS_COLUMNS, atlas_from_cells, builtin_rgba},
    };

    let root = tempfile::tempdir()?;
    let view = replay_fixture_view(root.path().to_owned())?;
    // Index 137 is in palette row 4. At the resized UV, the old atlas samples row 3.
    let color = 137;
    super::lock(&view.minimap)
        .cells
        .insert((7, 105, 200), color);
    let mut host = crate::bevy_shell::N07dHost::new(true)?;
    host.admit(view, crate::play::play_channel().0);
    host.drag_minimap([13, 6])?;

    let at = [28., 24.];
    for smooth in [false, true] {
        for (rows, height) in [(3, 96), (4, 128)] {
            let mut cells = builtin_rgba();
            let count = ATLAS_COLUMNS * rows;
            cells.resize(count * (CELL_PX * CELL_PX * 4) as usize, 0);
            let atlas = atlas_from_cells(cells, count)?;
            assert_eq!((atlas.width(), atlas.height()), (4096, height));

            {
                let mut view = host.view_mut()?;
                view.scene.set_test_presentation_atlas(atlas)?;
                view.scene.set_lights(if smooth {
                    vec![PointLight {
                        position: at,
                        radius: 128.,
                        color: [96, 32, 32],
                    }]
                } else {
                    Vec::new()
                });
            }
            let pixel = host.minimap_pixels()?[(24 * COLUMNS * TILE_PX + 28) as usize];
            assert_eq!(
                pixel,
                palette_rgba(color),
                "sidebar pixel (28, 24) with a 4096x{height} atlas and smooth={smooth}"
            );
        }
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn minimap_render_target_readback_matches_scene() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let mut host = crate::bevy_shell::N07dHost::new(true)?;
    host.admit(
        replay_fixture_view(root.path().to_owned())?,
        crate::play::play_channel().0,
    );
    let expected = palette_rgba(55);
    let at = [80., 48.];
    assert!(
        crate::bevy_shell::n07d_sidebar_colors(host.view()?.scene())
            .any(|(xy, color)| xy == at && color == expected)
    );
    assert_sidebar_tile(&host.minimap_pixels()?, at, expected);
    host.click_minimap_button("Rose E")?;
    let pixels = host.minimap_pixels()?;
    assert_sidebar_tile(&pixels, at, [0, 0, 0, 255]);
    // The actor glyph stays five tiles west of the new camera centre.
    assert_sidebar_tile(&pixels, [60., 48.], expected);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn sidebar_minimap_pixel_exact_on_both_lighting_paths() -> Result<(), Error> {
    use oteryn_renderer::lighting::PointLight;

    let root = tempfile::tempdir()?;
    let mut host = crate::bevy_shell::N07dHost::new(true)?;
    host.admit(
        replay_fixture_view(root.path().to_owned())?,
        crate::play::play_channel().0,
    );
    host.drag_minimap([13, 6])?;
    let at = [28., 24.];
    for smooth in [false, true] {
        for ambient in [[32, 64, 96], [255; 3]] {
            {
                let mut view = host.view_mut()?;
                view.scene.set_ambient(ambient)?;
                view.scene.set_lights(if smooth {
                    vec![PointLight {
                        position: at,
                        radius: 128.,
                        color: [96, 32, 32],
                    }]
                } else {
                    Vec::new()
                });
            }
            assert_sidebar_tile(&host.minimap_pixels()?, at, palette_rgba(55));
        }
    }
    // Weather tints the world atlas before either rendering path samples it.
    host.view_mut()?.scene.set_weather([0, 0, 255], 128);
    assert_sidebar_tile(&host.minimap_pixels()?, at, palette_rgba(55));
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn ui_mark_edit_delete_pan_persist_on_disk() -> Result<(), Error> {
    let root = tempfile::tempdir()?;
    let mut host = crate::bevy_shell::N07dHost::new(false)?;
    let view = replay_fixture_view(root.path().to_owned())?;
    let path = super::lock(&view.minimap)
        .path()
        .ok_or("missing test cache path")?;
    host.admit(view, crate::play::play_channel().0);
    let (x, y, floor) = host.view()?.satellite_player();
    let marker = Marker {
        x,
        y,
        floor,
        label: "Mark".into(),
        color: 0,
    };
    host.route(create_mark_key()?);
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    assert!(!path.exists());
    host.click_minimap_button("Cancel mark")?;
    assert!(super::lock(&host.view()?.minimap).markers.is_empty());
    assert!(!path.exists());
    host.route(create_mark_key()?);
    host.click_minimap_button("Save mark")?;
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            wait_for_saved_marks(&mut host, &path, std::slice::from_ref(&marker)).await?;
            host.drag_minimap([5, 0])?;
            assert_eq!(host.view()?.minimap_camera(), (x + 5, y, floor, 1, false));
            check_markers(&mut host, &path, marker, None).await?;
            assert_eq!(host.view()?.satellite_player(), (x, y, floor));
            Ok(())
        })
}

#[test]
fn e2e_n07d_replays_admitted_map_into_the_explored_minimap() -> Result<(), Error> {
    #[cfg(bevy_shell)]
    return replay_tests::run();
    #[cfg(not(bevy_shell))]
    Err("N07d requires the production Bevy host".into())
}

#[test]
#[should_panic(expected = "remembered minimap coordinates differ from captured walkable terrain")]
fn e2e_n07d_rejects_wrong_coordinates_with_the_right_count() {
    let mut minimap = Minimap::default();
    minimap.cells.insert((7, 100, 200), 1);
    assert_remembered_cells(&minimap, &BTreeSet::from([(7, 99, 200)]));
}

#[test]
fn n07d_envelope_rejects_mismatched_session_command_and_sequence() -> Result<(), Error> {
    let session = "01934f10-7c00-7001-805b-3b1122334401";
    let other = "01934f10-7c00-7001-805b-3b1122334402";
    let envelope = Envelope {
        command_id: 1,
        game_session_id: session.into(),
        payload: Vec::new(),
        server_sequence: 2,
        status: CommandStatus::Accepted as u32,
    };
    envelope.check(&id(session)?, 1, 2)?;
    assert!(envelope.check(&id(other)?, 1, 2).is_err());
    assert!(envelope.check(&id(session)?, 2, 2).is_err());
    assert!(envelope.check(&id(session)?, 1, 3).is_err());
    Ok(())
}
