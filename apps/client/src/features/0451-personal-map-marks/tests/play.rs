use super::*;
use oteryn_client_ui::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
#[test]
fn personal_map_marks_native_query_publishes_only_confirmed_sets()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    outbox.personal_map_marks_initialize();
    assert!(
        matches!(link.poll(),Some(PlayEvent::Pushed(p)) if p.personal_map_marks==Some(Ok(PersonalMapMarks::default())))
    );
    let expected = PersonalMapMarks(vec![PersonalMapMark {
        key: "sterling".into(),
        x: 31948,
        y: 31924,
        floor: 7,
        text: "Treasure".into(),
    }]);
    let mut result = oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: expected.encode().ok_or("encode")?,
    };
    outbox.personal_map_marks_result(&result)?;
    result.status = CommandStatus::DuplicateReplay;
    outbox.personal_map_marks_result(&result)?;
    assert!(
        matches!(link.poll(),Some(PlayEvent::Pushed(p)) if p.personal_map_marks==Some(Ok(expected)))
    );
    result.command_id = 2;
    result.server_sequence = 2;
    result.status = CommandStatus::Rejected;
    result.payload.clear();
    outbox.personal_map_marks_result(&result)?;
    assert!(matches!(
        link.poll(),
        Some(PlayEvent::Pushed(p)) if p.personal_map_marks == Some(Err(CommandStatus::Rejected))
    ));
    result.command_id = 3;
    result.server_sequence = 3;
    result.status = CommandStatus::Accepted;
    result.payload = vec![255];
    assert!(outbox.personal_map_marks_result(&result).is_err());
    assert!(link.poll().is_none());
    Ok(())
}

#[test]
fn rejected_personal_map_marks_refresh_clears_native_minimap()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let mut view = view()?;
    let confirmed = PersonalMapMarks(vec![PersonalMapMark {
        key: "sterling".into(),
        x: 31948,
        y: 31924,
        floor: 7,
        text: "Treasure".into(),
    }]);
    outbox.personal_map_marks_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: confirmed.encode().ok_or("encode")?,
    })?;
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(
        view.minimap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .quest_marks,
        confirmed
    );

    outbox.personal_map_marks_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: Vec::new(),
    })?;
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(
        view.minimap
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .quest_marks,
        PersonalMapMarks::default()
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn native_minimap_distinguishes_refused_poll_from_confirmed_empty_marks()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0011_world_interaction::protocol::use_receipts as peer;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), peer::Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            for (status, payload, caption_visible) in [
                (CommandStatus::Accepted, PersonalMapMarks::default().encode().ok_or("encode")?, false),
                (CommandStatus::Rejected, Vec::new(), true),
            ] {
                let (link, commands, outbox) = play_channel();
                let mut view = runtime.block_on(async {
                    let caps = [3, 4, 6, 18, 451];
                    let (client, mut server) = tokio::io::duplex(4096);
                    let peer = tokio::spawn(async move {
                        peer::admit_peer(&mut server, &caps).await?;
                        peer::exchange(&mut server, 0, 741, &[], status, &payload).await
                    });
                    let session = peer::admit(client, &caps).await?;
                    let view = view()?.with_join_scene(&session)?;
                    tokio::time::timeout(
                        Duration::from_secs(5),
                        crate::play::session_loop::run_session(session, commands, outbox),
                    ).await?;
                    peer.await??;
                    Ok::<_, peer::Error>(view)
                })?;
                // The peer closes after the result. The native tick presents it before EOF.
                assert!(view.tick(&link).is_err());
                assert_eq!(view.scene().minimap_caption_height() > 0., caption_visible);
                assert_eq!(
                    crate::play::feature_local_minimap::state::lock(&view.minimap).quest_marks_status,
                    caption_visible.then_some("Marks unavailable"),
                );
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "minimap polling test failed")?
        .map_err(|error| error.to_string().into())
}

/// Names extend the drawn atlas; the marks and their caption must address that one.
#[test]
fn personal_marks_survive_a_larger_drawn_atlas() -> Result<(), Box<dyn std::error::Error>> {
    let mut play = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    let mut map = super::feature_local_world_view::live_snapshot(100);
    map.header.origin.floor = 7;
    map.header.first_visible_floor = 7;
    for tile in &mut map.tiles {
        tile.position.floor = 7;
    }
    play.set_live_map(&map)?;
    crate::play::feature_local_minimap::state::lock(&play.minimap).quest_marks =
        PersonalMapMarks(vec![PersonalMapMark {
            key: "sterling".into(),
            x: 101,
            y: 200,
            floor: 7,
            text: "Treasure".into(),
        }]);
    let caption_width =
        (oteryn_client_ui::minimap::COLUMNS * oteryn_client_ui::minimap::TILE_PX) as f32;
    let caption_top = crate::scene::Scene::MINIMAP_CAPTION_TOP as f32;
    let pixels = |play: &PlayView| -> Result<Vec<_>, Box<dyn std::error::Error>> {
        let atlas = play.scene().atlas();
        play.scene()
            .sprites()
            .instances()
            .iter()
            .filter(|quad| {
                quad.size == [1.; 2]
                    || (quad.position == [0., caption_top] && quad.size[0] == caption_width)
            })
            .map(|quad| {
                let u = (quad.uv[0] + quad.uv[2]) / 2. * atlas.width() as f32;
                let v = (quad.uv[1] + quad.uv[3]) / 2. * atlas.height() as f32;
                let at = (v as usize * atlas.width() as usize + u as usize) * 4;
                let pixel = atlas.rgba().get(at..at + 4).ok_or("outside the atlas")?;
                Ok((quad.size.map(f32::to_bits), pixel.to_vec()))
            })
            .collect()
    };
    let mut push = |play: &mut PlayView, name: Option<&str>| {
        play.set_presentations(vec![oteryn_session::VisibleAppearance {
            entity: WorldSpatialEntity {
                motion: None,
                display_name: name
                    .and_then(|name| oteryn_session::EntityDisplayName::new(name).ok()),
                kind: oteryn_session::EntityKind::Creature,
                entity: EntityRef {
                    identity: [1; 16],
                    generation: 1,
                },
                position: ActorPosition {
                    x: 102,
                    y: 200,
                    floor: 7,
                },
                detail: oteryn_session::EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            },
            look: None,
            light: None,
            forge_stacks: None,
        }])
    };
    push(&mut play, None)?;
    let width = play.scene().atlas().width();
    let expected = pixels(&play)?;
    assert!(expected.iter().any(|(_, pixel)| pixel == &[255, 0, 0, 255]));
    assert!(
        expected
            .iter()
            .any(|(size, pixel)| *size != [1_f32.to_bits(); 2] && pixel == &[0, 0, 0, 255]),
        "the caption background is black"
    );
    push(&mut play, Some("Orc Warlord"))?;
    assert!(play.scene().atlas().width() > width);
    assert_eq!(pixels(&play)?, expected);
    Ok(())
}
