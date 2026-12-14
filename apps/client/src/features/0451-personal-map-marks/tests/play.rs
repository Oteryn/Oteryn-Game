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
