use oteryn_client::play::{PlayEvent, PlayView, play_channel};
use oteryn_client_ui::world_event::{WorldEventPanel, apply_result, panel_text, request};
use oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta;
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent};

#[test]
fn fury_gate_refresh_replaces_open_announcement_and_projects_authoritative_position()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(32263, 32164), 7, &[])?;
    let mut panel = WorldEventPanel {
        selected: true,
        open: true,
        ..Default::default()
    };

    // Fixed payloads exercise the client with wire bytes independent of the server encoder.
    // The open entry lands in Fury Dungeon. On the next save an east step
    // remains in Thais and the world-event refresh carries no Fury announcement.
    for (epoch, active, announcement, position, expected_center) in [
        (
            41,
            true,
            &b"\x08\x29\x10\x01\x1a\x1aWorld changes: Fury Gates."[..],
            [18, 10, 8, 148, 136, 4, 16, 212, 240, 3, 24, 26],
            (33290, 31786, 13),
        ),
        (
            42,
            false,
            &b"\x08\x2a"[..],
            [18, 10, 8, 144, 248, 3, 16, 200, 246, 3, 24, 14],
            (32264, 32164, 7),
        ),
    ] {
        let command = request(&mut panel).ok_or("world-event refresh command")?;
        assert_eq!((command.capability, command.kind), (53, 64));
        assert!(command.payload.is_empty());
        assert!(panel.pending);
        assert!(panel.state.is_none());
        apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: epoch,
                server_sequence: 2 * epoch - 1,
                status: CommandStatus::Accepted,
                payload: announcement.to_vec(),
            },
        );
        let state = panel.state.as_ref().ok_or("world-event refresh reply")?;
        assert_eq!((state.reset_epoch, state.active), (epoch, active));
        assert!(!panel.pending);
        assert_eq!(panel.feedback, None);
        let text = panel_text(&panel);
        assert_eq!(text.contains("Fury Gates"), active);
        assert_eq!(text.contains("No active world event"), !active);

        let mut spatial = vec![10, 32];
        spatial.extend([11; 32]);
        spatial.extend(position);
        outbox.push(vec![SessionEvent::WorldSpatialEntities(AppliedDelta {
            server_sequence: 2 * epoch,
            base_revision: epoch - 1,
            new_revision: epoch,
            value: decode_world_spatial_entities_delta(&spatial)
                .map_err(|error| format!("recorded spatial delta: {error:?}"))?,
        })]);
        let Some(PlayEvent::Pushed(pushed)) = link.poll() else {
            return Err("gate movement did not reach the play view".into());
        };
        view.apply_pushed(&pushed)?;
        assert_eq!(view.map_center(), expected_center);
    }
    Ok(())
}
