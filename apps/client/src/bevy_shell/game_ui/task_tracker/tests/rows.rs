//! The rows of the tracker as the player sees them, and the reads while a window is open.
use super::*;
use crate::bevy_shell::game_ui::parts::{Picture, Progress};
use oteryn_client_ui::prey::prey::Request;

#[test]
fn the_rows_show_pictures_bars_and_open_their_windows() -> TestResult {
    let (mut app, outbox, _commands) = fixture()?;
    outbox.bevy_prey_initialize(true);
    let mut value = board(10);
    let reply = value.weekly.as_mut().ok_or("reply")?;
    reply.weekly.kills.push(KillTask {
        race: String::new(),
        current: 4,
        required: 20,
    });
    outbox.bevy_task_board_fixture(value.clone());
    app.update();
    let shown = text(&mut app);
    for row in [
        "Dragon: 10/10",
        "Weekly Tasks",
        "Rat: 10/10",
        "Any Creature: 4/20",
    ] {
        // Without the picture of the creature a "?" stands before the name.
        let drawn = |line: &str| line.trim_start_matches("?: ") == row;
        assert!(shown.lines().any(drawn), "{row} in {shown}");
    }
    let hints = hints(&mut app);
    for hint in [
        "Bounty Task: Dragon\nProgress: 10/10 kills\nCompleted! Click to claim your reward.",
        "Weekly Task: Rat\nProgress: 10/10 kills\nCompleted!",
        "Weekly Task: Any Creature\nProgress: 4/20 kills",
    ] {
        assert!(hints.contains(hint), "{hint} in {hints}");
    }
    let rows = content(&value, &prey::PreyPanel::default(), &BTreeMap::new(), None);
    assert!(
        rows.iter()
            .any(|row| row.picture == Picture::Creature("dragon".into()))
    );
    assert_eq!(
        app.world_mut()
            .query::<&Progress>()
            .iter(app.world())
            .count(),
        3
    );
    // A weekly row opens the weekly tab.
    let weekly = app
        .world_mut()
        .query_filtered::<(Entity, &TrackerControl), With<TaskRow>>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == Destination::Weekly).then_some(entity))
        .ok_or("weekly row")?;
    app.world_mut().trigger(Activate { entity: weekly });
    let panel = link(&app)?.task_board_panel();
    assert!(panel.open && panel.open_weekly);
    Ok(())
}

#[test]
fn a_kill_fills_only_the_row_that_it_counts_for() -> TestResult {
    let (mut app, outbox, _commands) = fixture()?;
    app.update();
    let parts = |app: &mut App| -> Vec<(Entity, Option<Entity>)> {
        app.world_mut()
            .query_filtered::<(Entity, &Children), With<TaskRow>>()
            .iter(app.world())
            .map(|(row, children)| (row, children.first().copied()))
            .collect()
    };
    let before = parts(&mut app);
    let mut value = board(3);
    value.weekly.as_mut().ok_or("reply")?.weekly.kills[0].current = 4;
    outbox.bevy_task_board_fixture(value);
    app.update();
    let after = parts(&mut app);
    assert!(text(&mut app).contains("Rat: 4/10"));
    assert_eq!(before.len(), after.len());
    assert!(before.iter().zip(&after).all(|(old, new)| old.0 == new.0));
    let drawn = before.iter().zip(&after).filter(|(old, new)| old != new);
    assert_eq!(drawn.count(), 1, "one row was drawn again");
    Ok(())
}

#[test]
fn the_open_windows_are_read_again_and_keep_what_the_server_said() -> TestResult {
    use oteryn_client_ui::task_board::TaskBoardStatus;
    let (mut app, outbox, mut commands) = fixture()?;
    outbox.bevy_prey_initialize(true);
    let mut value = board(3);
    value.open = true;
    value.status = TaskBoardStatus::Refused {
        command_id: None,
        code: Some(2),
    };
    let said = value.feedback();
    outbox.bevy_task_board_fixture(value);
    link(&app)?.prey_set_open(true);
    app.update();
    assert!(commands.try_recv().is_err(), "the windows have just asked");
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs(5));
    for _ in 0..3 {
        app.update();
        link(&app)?.bevy_gap_between_steps();
    }
    let mut read = [false; 2];
    while let Ok(command) = commands.try_recv() {
        match command {
            PlayCommand::Feature(_) => read[0] = true,
            PlayCommand::Prey(Request::Query) => read[1] = true,
            _ => {}
        }
    }
    assert_eq!(read, [true; 2], "the board and the prey are read");
    let panel = link(&app)?.task_board_panel();
    assert!(panel.pending && panel.quiet);
    assert_eq!(panel.feedback(), said, "the refusal stays readable");

    // Without the reads the windows ask nothing by themselves.
    app.insert_resource(OpenReads(false));
    let mut value = board(3);
    value.open = true;
    outbox.bevy_task_board_fixture(value);
    app.update();
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs(60));
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}
