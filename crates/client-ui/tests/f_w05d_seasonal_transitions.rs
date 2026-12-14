use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::world_event::{WorldEventPanel, apply_result, panel_text, request};

#[test]
fn f_w05d_world_event_panel_replaces_seasonal_labels_at_each_reset()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = WorldEventPanel {
        selected: true,
        open: true,
        ..WorldEventPanel::default()
    };
    // WorldEventState wire snapshots for consecutive observed reset epochs.
    let transitions: &[(u64, &str, &[u8])] = &[
        (
            40,
            "Halloween is active.",
            b"\x08\x28\x10\x01\x1a\x14Halloween is active.",
        ),
        (41, "", b"\x08\x29"),
        (
            42,
            "Christmas is active.",
            b"\x08\x2a\x10\x01\x1a\x14Christmas is active.",
        ),
        (43, "", b"\x08\x2b"),
        (
            44,
            "A Piece of Cake is active.",
            b"\x08\x2c\x10\x01\x1a\x1aA Piece of Cake is active.",
        ),
        (45, "", b"\x08\x2d"),
    ];
    for &(epoch, announcement, payload) in transitions {
        let command = request(&mut panel).ok_or("seasonal refresh")?;
        assert_eq!((command.capability, command.kind), (53, 64));
        assert!(command.payload.is_empty());
        assert!(panel.pending);
        apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: epoch,
                server_sequence: epoch,
                status: CommandStatus::Accepted,
                payload: payload.to_vec(),
            },
        );
        let state = panel.state.as_ref().ok_or("decoded seasonal state")?;
        assert_eq!(state.reset_epoch, epoch);
        assert_eq!(state.active, !announcement.is_empty());
        assert_eq!(state.announcement, announcement);
        assert!(!panel.pending);
        assert!(panel.open);
        let label = if state.active {
            announcement
        } else {
            "No active world event"
        };
        assert_eq!(
            panel_text(&panel),
            format!("World event\r\n{label}\r\nReset epoch: {epoch}")
        );
    }
    Ok(())
}
