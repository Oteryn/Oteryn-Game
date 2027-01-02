use super::*;
use crate::{
    bevy_shell::{
        owner::{ActivePlay, HostOwner},
        ui::Skins,
    },
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use oteryn_client_ui::task_board::{TaskBoardPanel, task_board::full::*};
use oteryn_client_ui_bevy as source;
mod batch23_progress;
mod rows;
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn board(current: u32) -> TaskBoardPanel {
    TaskBoardPanel {
        selected: true,
        weekly: Some(Reply {
            refusal: 0,
            period: 42,
            points: 0,
            bounty_points: 0,
            soulseals: 0,
            weekly: Weekly {
                started: true,
                difficulty: 1,
                expanded: false,
                multiplier: 2,
                kill_experience: 100,
                delivery_experience: 50,
                pending_points: 5,
                pending_soulseals: 2,
                kills: vec![KillTask {
                    race: "rat".into(),
                    current,
                    required: 10,
                }],
                deliveries: vec![],
            },
            weekly_results: None,
            bounty: Bounty {
                elite: false,
                state: 1,
                difficulty: 1,
                selected: 1,
                current,
                rerolls: 0,
                daily_reroll_at: 0,
                daily_bounty_claimed_for_committed_reset: false,
                offers: vec![],
                active: Some(BountyOffer {
                    elite: false,
                    dust: 0,
                    race: "dragon".into(),
                    required: 10,
                    experience: 500,
                    points: 7,
                    grade: 1,
                }),
                lists: vec![],
            },
            talisman: Default::default(),
            shop: vec![],
        }),
        ..Default::default()
    }
}
fn fixture() -> Result<
    (
        App,
        Outbox,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ),
    Box<dyn std::error::Error>,
> {
    let (link, commands, outbox) = play_channel();
    outbox.bevy_task_board_fixture(board(3));
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.task_tracker = Some(owner.generation());
    let mut app = App::new();
    app.insert_non_send(owner)
        .insert_resource(Time::<()>::default())
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(
            Startup,
            (
                super::super::setup,
                |mut roots: Query<&mut Node, With<super::super::GameRoot>>| {
                    for mut node in &mut roots {
                        node.display = Display::Flex;
                    }
                },
            )
                .chain(),
        );
    install(&mut app);
    Ok((app, outbox, commands))
}
/// Every text on the screen, a row of the tracker as one line: "Dragon: 3/10".
fn text(app: &mut App) -> String {
    let rows: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<TaskRow>>()
        .iter(app.world())
        .collect();
    let mut inside = Vec::new();
    let mut lines = Vec::new();
    for row in rows {
        let world = app.world();
        let mut parts = Vec::new();
        let mut open = vec![row];
        while let Some(entity) = open.pop() {
            if let Some(text) = world.get::<Text>(entity) {
                parts.push(text.0.clone());
                inside.push(entity);
            }
            let children = world.get::<Children>(entity);
            open.extend(
                children
                    .into_iter()
                    .flat_map(|children| children.iter().rev()),
            );
        }
        lines.push(parts.join(": "));
    }
    let others = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .filter(|(entity, _)| !inside.contains(entity))
        .map(|(_, text)| text.0.clone())
        .collect::<Vec<_>>();
    others
        .into_iter()
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}
/// What the rows say while the pointer stands on them.
fn hints(app: &mut App) -> String {
    use crate::bevy_shell::game_ui::parts::HoverText;
    app.world_mut()
        .query_filtered::<&HoverText, With<TaskRow>>()
        .iter(app.world())
        .map(|hint| hint.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn link(app: &App) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}
#[test]
fn task_tracker_survives_closed_board_and_refreshes_live_progress() -> TestResult {
    let (mut app, outbox, mut commands) = fixture()?;
    app.update();
    let rendered = text(&mut app);
    assert!(rendered.contains("Task tracker"), "{rendered}");
    assert!(rendered.contains("Dragon: 3/10"), "{rendered}");
    assert!(rendered.contains("Rat: 3/10"), "{rendered}");
    assert!(!link(&app)?.task_board_panel().open);
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    outbox.bevy_task_board_fixture(board(8));
    app.update();
    assert!(text(&mut app).contains("Dragon: 8/10"));
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs(10));
    app.update();
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs(10));
    app.update(); // pending query must not be duplicated
    assert!(commands.try_recv().is_err());
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert!(!text(&mut app).contains("Task tracker"));
    Ok(())
}
#[test]
fn a_refresh_neither_moves_nor_resizes_the_tracker() -> TestResult {
    let (mut app, outbox, _commands) = fixture()?;
    app.update();
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<Tracker>>()
        .single(app.world())?;
    let below = app.world_mut().spawn(Node::default()).id();
    let dock = app.world().get::<ChildOf>(root).ok_or("dock")?.parent();
    app.world_mut().entity_mut(dock).add_child(below);
    let rows = text(&mut app).lines().count();
    for (current, pending) in [(3, true), (3, false), (4, true), (4, false)] {
        let mut panel = board(current);
        panel.pending = pending;
        outbox.bevy_task_board_fixture(panel);
        app.update();
        let shown = text(&mut app);
        assert_eq!(shown.lines().count(), rows, "{shown}");
        assert!(shown.contains(&format!("Rat: {current}/10")), "{shown}");
        let children = app.world().get::<Children>(dock).ok_or("children")?;
        let place = |entity| children.iter().position(|child| child == entity);
        assert!(place(root).is_some() && place(root) < place(below));
    }
    // Folding keeps the place too.
    app.world_mut().resource_mut::<State>().fold(true);
    app.update();
    assert!(!text(&mut app).contains("Rat:"));
    app.world_mut().resource_mut::<State>().fold(false);
    app.update();
    assert!(text(&mut app).contains("Rat: 4/10"));
    let children = app.world().get::<Children>(dock).ok_or("children")?;
    assert_eq!(children.last(), Some(&below));
    Ok(())
}
#[test]
fn task_tracker_prey_uses_server_hunting_time_and_capability_gates() -> TestResult {
    use oteryn_client_ui::prey::{CommandStatus, PreyResponse, prey};
    let (mut app, outbox, mut commands) = fixture()?;
    outbox.bevy_task_board_fixture(TaskBoardPanel::default());
    app.update();
    assert!(commands.try_recv().is_err());
    assert!(text(&mut app).contains("Prey unavailable"));
    outbox.bevy_prey_initialize(true);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs(10));
    app.update();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(prey::Request::Query)
    ));
    let reply = prey::Reply {
        status: 0,
        wildcard_balance: 5,
        list_size: 9,
        expansion_owned: false,
        offered_today: vec![],
        offered_next: String::new(),
        slots: vec![prey::Slot {
            slot: 1,
            state: 2,
            creatures: vec![],
            selected: "oteryn:creature.dragon".into(),
            bonus: 1,
            grade: 7,
            percent: 19,
            hunting_seconds: 3660,
            option: 0,
            free_reroll_at: 0,
            chosen_tier: 1,
            allowed_tier: 1,
            selection_epoch: 1,
        }],
    };
    let apply = |reply: &prey::Reply| -> TestResult {
        outbox.bevy_prey_result(&PreyResponse {
            request: prey::Request::Query,
            status: CommandStatus::Accepted,
            payload: prey::encode_reply(reply).map_err(|e| format!("{e:?}"))?,
            current: None,
        });
        Ok(())
    };
    apply(&reply)?;
    app.update();
    assert!(hints(&mut app).contains("Damage +19%"));
    assert!(text(&mut app).contains("Dragon: 01:01"));
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(std::time::Duration::from_secs(60));
    app.update();
    assert!(text(&mut app).contains("Dragon: 01:01"));
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(prey::Request::Query)
    ));
    let mut spent = reply;
    spent.slots[0].hunting_seconds = 3600;
    spent.slots[0].free_reroll_at = 1060;
    use oteryn_client_ui::mechanics_status::{MechanicsStatus, MechanicsStatusPanel};
    let mut mechanics = MechanicsStatusPanel::default();
    let observation = MechanicsStatus {
        observed_unix_ms: 1_000_000,
        dust: 0,
        dust_limit: 100,
        deaths: vec![],
        timers: vec![],
        members: vec![],
    }
    .encode()
    .ok_or("server clock observation")?;
    assert!(mechanics.finish(true, &observation));
    link(&app)?.bevy_status_fixture(
        Default::default(),
        Default::default(),
        Default::default(),
        mechanics,
    );
    apply(&spent)?;
    app.update();
    assert!(text(&mut app).contains("Dragon: 01:00"));
    assert!(
        hints(&mut app).contains("Free reroll in 00:01:00"),
        "{}",
        hints(&mut app)
    );
    let mut panel = oteryn_client_ui::prey::PreyPanel {
        selected: true,
        confirmed: Some(spent),
        ..default()
    };
    panel.confirmed.as_mut().ok_or("reply")?.slots[0].free_reroll_at = 1060;
    let hint = |seconds: u64| -> String {
        content(
            &TaskBoardPanel::default(),
            &panel,
            &BTreeMap::new(),
            Some(Duration::from_secs(seconds)),
        )
        .into_iter()
        .map(|row| row.hover)
        .collect()
    };
    let (first, later) = (hint(1000), hint(1030));
    assert!(first.contains("Free reroll in 00:01:00"));
    assert!(later.contains("Free reroll in 00:00:30"));
    assert!(!hint(1060).contains("Free reroll in"));
    Ok(())
}
#[test]
fn task_tracker_click_opens_board_and_rejects_stale_session() -> TestResult {
    use bevy::ui_widgets::Activate;
    let (mut app, _, _commands) = fixture()?;
    app.update();
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<Tracker>>()
        .single(app.world())?;
    assert_eq!(
        app.world()
            .get::<ChildOf>(root)
            .ok_or("tracker parent")?
            .parent(),
        app.world()
            .resource::<super::super::Sidebar>()
            .right_widgets
    );
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .entity_mut(root)
        .insert(Tracker(generation.wrapping_add(1)));
    app.world_mut().trigger(Activate { entity: root });
    assert!(!link(&app)?.task_board_panel().open);
    app.world_mut().entity_mut(root).insert(Tracker(generation));
    app.world_mut().trigger(Activate { entity: root });
    assert!(link(&app)?.task_board_panel().open);
    link(&app)?.task_board_set_open(false);
    app.update();
    assert!(text(&mut app).contains("Dragon: 3/10"));
    Ok(())
}

#[test]
fn task_tracker_open_is_fenced_by_foreground_map_modal() -> TestResult {
    let (mut app, _, mut commands) = fixture()?;
    app.update();
    while commands.try_recv().is_ok() {}
    let entity = app
        .world_mut()
        .query_filtered::<Entity, With<Tracker>>()
        .single(app.world())?;
    let modal = app
        .world_mut()
        .spawn((super::super::GameModal, Node::default(), GlobalZIndex(250)))
        .id();
    app.world_mut().trigger(Activate { entity });
    assert!(!link(&app)?.task_board_panel().open);
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(modal);
    app.world_mut().trigger(Activate { entity });
    assert!(link(&app)?.task_board_panel().open);
    Ok(())
}

#[test]
fn tracker_controls_collapse_restore_and_open_destinations() -> TestResult {
    let (mut app, outbox, _) = fixture()?;
    outbox.bevy_prey_initialize(true);
    app.update();
    let click = |app: &mut App, kind: Destination| -> TestResult {
        let entity = app
            .world_mut()
            .query::<(Entity, &TrackerControl)>()
            .iter(app.world())
            .find(|(_, control)| control.kind == kind)
            .ok_or("missing control")?
            .0;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    click(&mut app, Destination::Toggle)?;
    assert!(!text(&mut app).contains("Dragon: 3/10"));
    click(&mut app, Destination::Toggle)?;
    assert!(text(&mut app).contains("Dragon: 3/10"));
    click(&mut app, Destination::Weekly)?;
    assert!(link(&app)?.task_board_panel().open);
    assert!(link(&app)?.task_board_panel().open_weekly);
    link(&app)?.task_board_set_open(false);
    click(&mut app, Destination::Prey)?;
    assert!(link(&app)?.prey_panel().open);
    Ok(())
}

#[test]
fn s6fu1_open_prey_button_queues_first_read_during_admission() -> TestResult {
    let (mut app, outbox, mut commands) = fixture()?;
    outbox.bevy_task_board_fixture(TaskBoardPanel::default());
    outbox.begin_exchange_admission();
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &TrackerControl)>()
        .iter(app.world())
        .find_map(|(entity, control)| matches!(control.kind, Destination::Prey).then_some(entity))
        .ok_or("Open Prey control")?;
    app.world_mut().trigger(Activate { entity: button });
    assert!(link(&app)?.prey_panel().open);
    assert!(commands.try_recv().is_err());
    outbox.bevy_prey_initialize(true);
    outbox.finish_test_panel_admission();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(oteryn_client_ui::prey::prey::Request::Query)
    ));
    Ok(())
}

#[test]
fn a_closed_task_tracker_stays_closed_for_its_character() -> TestResult {
    fn enter(app: &mut App, character: u8) {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.enter_character(Some([character; 16]));
        for _ in 0..2 {
            app.update();
        }
    }
    let shown = |app: &mut App| text(app).contains("Task tracker");
    let (mut app, _outbox, _commands) = fixture()?;
    enter(&mut app, 1);
    assert!(!shown(&mut app), "a tracker nobody opened");
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.task_tracker = Some(owner.generation());
    }
    app.update();
    assert!(shown(&mut app));
    enter(&mut app, 2);
    assert!(!shown(&mut app), "the tracker of another character");
    enter(&mut app, 1);
    assert!(shown(&mut app));
    let close = app
        .world_mut()
        .query::<(Entity, &TrackerControl)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == Destination::Close).then_some(entity))
        .ok_or("close button")?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(!shown(&mut app));
    enter(&mut app, 1);
    assert!(!shown(&mut app));
    Ok(())
}

#[test]
fn a_walking_player_waits_for_one_read_of_the_tracker_at_a_time() -> TestResult {
    use oteryn_client_ui::prey::prey::Request;
    let (mut app, outbox, mut commands) = fixture()?;
    outbox.bevy_prey_initialize(true);
    link(&app)?.bevy_gap_between_steps();
    app.update();
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "a second read in the same gap holds the next step back"
    );
    link(&app)?.bevy_gap_between_steps();
    app.update();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Prey(Request::Query)
    ));
    link(&app)?.bevy_gap_between_steps();
    app.update();
    assert!(commands.try_recv().is_err(), "each is asked for once");
    Ok(())
}
