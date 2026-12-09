use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::task_board::{TaskBoardPanel, TaskBoardStatus, apply_full_result, talisman};

// Task Board full-reply wire payloads. Keep the bytes independent of the
// current encoder so that changes to the decoder cannot update the fixture.
const PURCHASE: &[u8] = &[
    8, 0, 16, 1, 24, 50, 32, 40, 40, 0, 50, 16, 8, 0, 16, 0, 24, 0, 32, 1, 40, 0, 48, 0, 56, 0, 64,
    0, 58, 12, 8, 0, 16, 0, 24, 0, 32, 0, 40, 3, 48, 0, 66, 6, 8, 0, 16, 0, 24, 5, 66, 7, 8, 1, 16,
    172, 2, 24, 17, 66, 7, 8, 2, 16, 222, 2, 24, 29, 66, 7, 8, 3, 16, 160, 6, 24, 41,
];
const UPGRADE: &[u8] = &[
    8, 0, 16, 1, 24, 50, 32, 35, 40, 0, 50, 16, 8, 0, 16, 0, 24, 0, 32, 1, 40, 0, 48, 0, 56, 0, 64,
    0, 58, 12, 8, 0, 16, 0, 24, 0, 32, 0, 40, 3, 48, 0, 66, 7, 8, 1, 16, 172, 2, 24, 17, 66, 7, 8,
    1, 16, 172, 2, 24, 17, 66, 7, 8, 2, 16, 222, 2, 24, 29, 66, 7, 8, 3, 16, 160, 6, 24, 41,
];

#[test]
fn purchase_and_upgrade_replies_refresh_points_and_all_talisman_paths() -> Result<(), &'static str>
{
    let mut panel = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    for (command_id, intent, action, payload, bounty_points, damage) in [
        (1, talisman::Intent::Buy, 17, PURCHASE, 40, (0, 0, 5)),
        (
            2,
            talisman::Intent::Upgrade(0),
            18,
            UPGRADE,
            35,
            (1, 300, 17),
        ),
    ] {
        let command = talisman::request(&mut panel, intent).ok_or("talisman command")?;
        assert_eq!((command.capability, command.kind), (72, 89));
        assert_eq!(command.payload, [8, action, 16, 0, 26, 0]);
        assert!(panel.pending);
        assert!(apply_full_result(
            &mut panel,
            &GatedCommandResult {
                command_id,
                status: CommandStatus::Accepted,
                server_sequence: command_id,
                payload: payload.to_vec(),
            },
        ));
        assert!(!panel.pending);
        assert_eq!(panel.status, TaskBoardStatus::Idle);
        let reply = panel.weekly.as_ref().ok_or("Task Board panel reply")?;
        assert_eq!((reply.points, reply.bounty_points), (50, bounty_points));
        assert_eq!(
            reply
                .talisman
                .map(|path| (path.level, path.bonus, path.next_cost)),
            [damage, (1, 300, 17), (2, 350, 29), (3, 800, 41)],
        );
    }
    Ok(())
}
