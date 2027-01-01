use super::*;
use crate::{
    bevy_shell::{
        owner::ActivePlay,
        ui::{Control as ToolbarControl, toolbar::open_toolbar},
    },
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{picking::pointer::PointerButton, text::EditableText};
use oteryn_client_runtime::{
    cyclopedia_tracker::{
        TrackerAction, TrackerEntry, TrackerRequest, TrackerSnapshot, encode_domain_snapshot,
        encode_request, encode_snapshot,
    },
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::cyclopedia_tracker::Intent;
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with(|_| {})
}
fn fixture_with(
    prepare: impl FnOnce(&mut HostOwner),
) -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_app(prepare, App::new())
}
fn fixture_app(
    prepare: impl FnOnce(&mut HostOwner),
    mut app: App,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_cyclopedia_tracker_initialize();
    let mut owner = HostOwner::new(None)?;
    prepare(&mut owner);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    app.insert_non_send(owner)
        .init_resource::<bevy::input_focus::InputFocus>()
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
    app.update();
    Ok((app, commands, outbox))
}
fn toolbar(app: &mut App, id: &'static str) -> TestResult {
    let opened = {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        open_toolbar(&mut owner, ToolbarControl::Shortcut(id))
    };
    if !opened {
        return Err("toolbar entry refused".into());
    }
    app.update();
    Ok(())
}
fn command(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected feature command".into());
    };
    assert_eq!(command.capability, 197);
    Ok(command)
}
fn reply(app: &mut App, outbox: &Outbox, snapshot: &TrackerSnapshot) -> TestResult {
    outbox.bevy_cyclopedia_tracker_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_snapshot(snapshot).ok_or("snapshot")?,
    });
    app.update();
    Ok(())
}
fn tracker(boss: bool, entries: &[(&str, u32)]) -> TrackerSnapshot {
    TrackerSnapshot {
        boss,
        entries: entries
            .iter()
            .map(|&(key, kill_count)| TrackerEntry {
                creature_key: key.into(),
                kill_count,
                thresholds: [5, 25, 250],
                completed: false,
            })
            .collect(),
    }
}
fn change(action: TrackerAction, key: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(encode_request(&TrackerRequest::Change {
        action,
        creature_key: key.into(),
    })
    .ok_or("request")?)
}
fn click(app: &mut App, boss: bool, action: &Action) -> TestResult {
    // Follow the player's path: the menu that holds the entry comes first.
    match action {
        Action::Stop(key) => pointer_click(app, boss, key, PointerButton::Secondary)?,
        Action::Sort(_) | Action::Descending(_) => activate_control(app, boss, &Action::Menu)?,
        Action::Menu | Action::Open | Action::Close => {}
    }
    activate_control(app, boss, action)
}
/// Clicks the row of this creature or boss.
fn pointer_click(app: &mut App, boss: bool, key: &str, button: PointerButton) -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerId},
    };
    let entity = app
        .world_mut()
        .query::<(Entity, &Row)>()
        .iter(app.world())
        .find_map(|(entity, row)| (row.boss == boss && row.key == key).then_some(entity))
        .ok_or("row absent")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    Ok(())
}
fn activate_control(app: &mut App, boss: bool, action: &Action) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (control.boss == boss && control.action == *action).then_some(entity)
        })
        .ok_or("control absent")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}
fn shows(app: &mut App, wanted: &str) -> bool {
    texts(app).iter().any(|text| text == wanted)
}
/// The rows of one tracker from top to bottom, as "Rat 3/250".
fn rows(app: &mut App, boss: bool) -> Vec<String> {
    window_texts(app, boss)
        .windows(2)
        .filter(|pair| pair[1].contains('/'))
        .map(|pair| pair.join(" "))
        .collect()
}
/// Asks as the "Track" boxes of the Bestiary and the Bosstiary do.
fn request(app: &App, boss: bool, intent: Intent, key: &str) -> TestResult {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    play.link.cyclopedia_tracker_change(boss, intent, key);
    Ok(())
}
/// The entries of the open menu.
fn menu_entries(app: &mut App) -> usize {
    app.world_mut()
        .query::<&crate::bevy_shell::gameplay_dialogs::popup::PopupEntry>()
        .iter(app.world())
        .count()
}

#[test]
fn full_bestiary_tracker_says_so_until_a_slot_opens() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 383);
    let mut snapshot = tracker(false, &[]);
    snapshot.entries = (0..50)
        .map(|index| TrackerEntry {
            creature_key: format!("oteryn:creature.test_{index}"),
            kill_count: 0,
            thresholds: [5, 25, 250],
            completed: true,
        })
        .collect();
    reply(&mut app, &outbox, &snapshot)?;
    assert_eq!(rows(&mut app, false).len(), 50);
    let full = "Bestiary Tracker is full (50 creatures)";
    assert!(shows(&mut app, full));

    let first = "oteryn:creature.test_0";
    assert_eq!(snapshot.entries.remove(0).creature_key, first);
    click(&mut app, false, &Action::Stop(first.into()))?;
    assert_eq!(
        command(&mut commands)?.payload,
        change(TrackerAction::Remove, first)?
    );
    reply(&mut app, &outbox, &snapshot)?;
    assert_eq!(rows(&mut app, false).len(), 49);
    assert!(!shows(&mut app, full));
    Ok(())
}

#[test]
fn tracker_windows_open_from_toolbar_track_stop_and_follow_domain_pushes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    let read = command(&mut commands)?;
    assert_eq!((read.kind, read.payload.as_slice()), (383, &[][..]));
    assert!(shows(&mut app, "Bestiary Tracker"), "{:?}", texts(&mut app));
    assert!(shows(&mut app, "Waiting for the server"));
    reply(
        &mut app,
        &outbox,
        &tracker(false, &[("oteryn:creature.rat", 3)]),
    )?;
    assert!(
        rows(&mut app, false).contains(&"Rat 3/250".to_owned()),
        "{:?}",
        texts(&mut app)
    );

    request(&app, false, Intent::Add, "oteryn:creature.wolf")?;
    let add = command(&mut commands)?;
    assert_eq!(add.kind, 383);
    assert_eq!(
        add.payload,
        change(TrackerAction::Add, "oteryn:creature.wolf")?
    );
    reply(
        &mut app,
        &outbox,
        &tracker(
            false,
            &[("oteryn:creature.rat", 3), ("oteryn:creature.wolf", 0)],
        ),
    )?;
    assert!(
        rows(&mut app, false).contains(&"Wolf 0/250".to_owned()),
        "{:?}",
        texts(&mut app)
    );

    click(&mut app, false, &Action::Stop("oteryn:creature.rat".into()))?;
    let remove = command(&mut commands)?;
    assert_eq!(remove.kind, 383);
    assert_eq!(
        remove.payload,
        change(TrackerAction::Remove, "oteryn:creature.rat")?
    );
    reply(
        &mut app,
        &outbox,
        &tracker(false, &[("oteryn:creature.wolf", 0)]),
    )?;
    assert!(!rows(&mut app, false).contains(&"Rat 3/250".to_owned()));

    // Domain 98 carries both trackers after a credited kill.
    outbox.bevy_cyclopedia_tracker_push(
        encode_domain_snapshot(
            &tracker(false, &[("oteryn:creature.wolf", 7)]),
            &tracker(true, &[("oteryn:creature.ferumbras", 1)]),
        )
        .ok_or("domain snapshot")?,
    );
    app.update();
    assert!(
        rows(&mut app, false).contains(&"Wolf 7/250".to_owned()),
        "{:?}",
        texts(&mut app)
    );

    toolbar(&mut app, "bosstiary_tracker")?;
    let boss_read = command(&mut commands)?;
    assert_eq!(
        (boss_read.kind, boss_read.payload.as_slice()),
        (384, &[][..])
    );
    reply(
        &mut app,
        &outbox,
        &tracker(true, &[("oteryn:creature.ferumbras", 2)]),
    )?;
    assert!(shows(&mut app, "Bosstiary Tracker"));
    assert!(
        rows(&mut app, true).contains(&"Ferumbras 2/250".to_owned()),
        "{:?}",
        texts(&mut app)
    );
    assert!(rows(&mut app, false).contains(&"Wolf 7/250".to_owned()));

    click(&mut app, false, &Action::Close)?;
    app.update();
    assert!(!shows(&mut app, "Bestiary Tracker"));
    assert!(shows(&mut app, "Bosstiary Tracker"));
    assert!(commands.try_recv().is_err(), "closing sends nothing");
    Ok(())
}

/// The texts of one tracker window in display order (depth first over `Children`).
fn window_texts(app: &mut App, boss: bool) -> Vec<String> {
    let name = if boss {
        "bosstiary_tracker.window"
    } else {
        "bestiary_tracker.window"
    };
    let Some(root) = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, n)| (n.as_str() == name).then_some(entity))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if let Some(text) = app.world().get::<Text>(entity) {
            out.push(text.0.clone());
        }
        if let Some(children) = app.world().get::<Children>(entity) {
            stack.extend(children.iter().rev());
        }
    }
    out
}
fn refused(app: &mut App, outbox: &Outbox) {
    outbox.bevy_cyclopedia_tracker_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: Vec::new(),
    });
    app.update();
}

#[test]
fn an_open_order_menu_stays_across_domain_pushes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    command(&mut commands)?;
    let entries = |kills| {
        [
            ("oteryn:creature.rat", kills),
            ("oteryn:creature.wolf", 200),
        ]
    };
    reply(&mut app, &outbox, &tracker(false, &entries(3)))?;
    assert_eq!(rows(&mut app, false), ["Wolf 200/250", "Rat 3/250"]);
    click(&mut app, false, &Action::Menu)?;
    assert_eq!(menu_entries(&mut app), 5);
    // A credited kill pushes domain 98 while the player reads the menu.
    outbox.bevy_cyclopedia_tracker_push(
        encode_domain_snapshot(&tracker(false, &entries(4)), &tracker(true, &[]))
            .ok_or("domain snapshot")?,
    );
    app.update();
    assert_eq!(rows(&mut app, false), ["Wolf 200/250", "Rat 4/250"]);
    assert_eq!(menu_entries(&mut app), 5);
    activate_control(&mut app, false, &Action::Sort(TrackerSort::Name))?;
    assert_eq!(rows(&mut app, false), ["Rat 4/250", "Wolf 200/250"]);
    assert_eq!(menu_entries(&mut app), 0);
    Ok(())
}

#[test]
fn opening_both_trackers_before_a_reply_reads_both_and_keeps_their_state_apart() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    toolbar(&mut app, "bosstiary_tracker")?;
    let read = command(&mut commands)?;
    assert_eq!(read.kind, 383);
    assert!(commands.try_recv().is_err(), "one request in flight");
    // The Bosstiary window waits for its read, queued behind the Bestiary read.
    assert!(window_texts(&mut app, true).contains(&"Waiting for the server".to_owned()));
    reply(
        &mut app,
        &outbox,
        &tracker(false, &[("oteryn:creature.rat", 3)]),
    )?;
    let boss_read = command(&mut commands)?;
    assert_eq!(
        (boss_read.kind, boss_read.payload.as_slice()),
        (384, &[][..])
    );
    reply(
        &mut app,
        &outbox,
        &tracker(true, &[("oteryn:creature.ferumbras", 2)]),
    )?;
    assert!(
        rows(&mut app, true).contains(&"Ferumbras 2/250".to_owned()),
        "{:?}",
        window_texts(&mut app, true)
    );

    // A Bosstiary request in flight leaves the Bestiary window usable.
    click(
        &mut app,
        true,
        &Action::Stop("oteryn:creature.ferumbras".into()),
    )?;
    assert_eq!(command(&mut commands)?.kind, 384);
    // A Bestiary request waits for it and then goes out.
    click(&mut app, false, &Action::Stop("oteryn:creature.rat".into()))?;
    assert!(commands.try_recv().is_err());
    refused(&mut app, &outbox);
    let refused_text = "The server refused the tracker action".to_owned();
    assert!(window_texts(&mut app, true).contains(&refused_text));
    assert!(!window_texts(&mut app, false).contains(&refused_text));
    assert_eq!(command(&mut commands)?.kind, 383);
    reply(
        &mut app,
        &outbox,
        &tracker(false, &[("oteryn:creature.rat", 3)]),
    )?;
    assert!(window_texts(&mut app, true).contains(&refused_text));
    assert!(!window_texts(&mut app, false).contains(&refused_text));
    Ok(())
}

#[test]
fn the_order_menu_sorts_the_rows_and_marks_the_present_order() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    command(&mut commands)?;
    let mut snapshot = tracker(
        false,
        &[
            ("oteryn:creature.bear", 20),
            ("oteryn:creature.rat", 4),
            ("oteryn:creature.wolf", 250),
        ],
    );
    snapshot.entries[2].completed = true;
    reply(&mut app, &outbox, &snapshot)?;
    let (bear, rat, wolf) = ("Bear 20/250", "Rat 4/250", "Wolf 250/250");
    // The fewest kills to the last goal come first; a finished creature stays.
    assert_eq!(rows(&mut app, false), [wolf, bear, rat]);
    click(&mut app, false, &Action::Descending(true))?;
    assert_eq!(rows(&mut app, false), [rat, bear, wolf]);
    click(&mut app, false, &Action::Sort(TrackerSort::Name))?;
    assert_eq!(rows(&mut app, false), [wolf, rat, bear]);
    click(&mut app, false, &Action::Descending(false))?;
    assert_eq!(rows(&mut app, false), [bear, rat, wolf]);
    let orders = app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .tracker_orders;
    assert_eq!(
        orders,
        [
            TrackerOrder {
                by: TrackerSort::Name,
                descending: false
            },
            TrackerOrder::default()
        ],
        "each tracker has its own order"
    );
    assert!(commands.try_recv().is_err(), "sorting is local");
    Ok(())
}

#[test]
fn open_tracker_windows_are_saved_in_the_layout_and_reopen_next_session() -> TestResult {
    let (mut app, mut commands, _outbox) = fixture()?;
    toolbar(&mut app, "bosstiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 384);
    click(&mut app, true, &Action::Sort(TrackerSort::Name))?;
    let preferences = app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .clone();
    assert!(preferences.panel_visible("bosstiary-tracker"));
    assert!(!preferences.panel_visible("bestiary-tracker"));

    // The next session starts with the saved layout and reopens the window.
    let (mut next, mut next_commands, _next_outbox) =
        fixture_with(|owner| owner.settings.apply(preferences))?;
    assert_eq!(command(&mut next_commands)?.kind, 384);
    next.update();
    assert!(shows(&mut next, "Bosstiary Tracker"));
    let orders = next
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .tracker_orders;
    assert_eq!(orders[1].by, TrackerSort::Name);
    assert!(!shows(&mut next, "Bestiary Tracker"));
    click(&mut next, true, &Action::Close)?;
    assert!(!shows(&mut next, "Bosstiary Tracker"));
    assert!(
        !next
            .world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .panel_visible("bosstiary-tracker")
    );
    Ok(())
}

#[test]
fn the_window_button_opens_the_bestiary_and_the_bosstiary() -> TestResult {
    use super::super::cyclopedia_navigation::CharmPage;
    let (mut app, _commands, _outbox) = fixture()?;
    app.insert_resource(CharmPage(true));
    toolbar(&mut app, "bestiary_tracker")?;
    toolbar(&mut app, "bosstiary_tracker")?;
    let open = |app: &App| -> Result<(bool, bool), Box<dyn std::error::Error>> {
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        Ok((
            play.link.charm_progression_panel().open,
            owner.settings.preferences.panel_visible("bosstiary"),
        ))
    };
    assert_eq!(open(&app)?, (false, false));
    click(&mut app, false, &Action::Open)?;
    assert_eq!(open(&app)?, (true, false));
    // The creatures come up, not the charms.
    assert!(!app.world().resource::<CharmPage>().0);
    click(&mut app, true, &Action::Open)?;
    assert_eq!(open(&app)?, (true, true));
    // Pressed again, neither is closed.
    click(&mut app, true, &Action::Open)?;
    click(&mut app, false, &Action::Open)?;
    assert_eq!(open(&app)?, (true, true));
    Ok(())
}

#[test]
fn the_tracker_asks_for_no_creature_key() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 383);
    reply(&mut app, &outbox, &tracker(false, &[]))?;
    assert_eq!(
        window_texts(&mut app, false),
        ["Bestiary Tracker", "»", "...", "−", "×"]
    );
    click(&mut app, false, &Action::Menu)?;
    let fields = app
        .world_mut()
        .query::<&EditableText>()
        .iter(app.world())
        .count();
    assert_eq!(fields, 0, "creatures come from the Bestiary's own box");
    Ok(())
}

#[test]
fn percentage_control_orders_by_fraction_and_reverses() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    command(&mut commands)?;
    let mut snapshot = tracker(
        false,
        &[("oteryn:creature.rat", 10), ("oteryn:creature.bear", 20)],
    );
    snapshot.entries[0].thresholds = [1, 5, 10];
    reply(&mut app, &outbox, &snapshot)?;
    click(&mut app, false, &Action::Sort(TrackerSort::Completion))?;
    assert_eq!(rows(&mut app, false), ["Bear 20/250", "Rat 10/10"]);
    click(&mut app, false, &Action::Descending(true))?;
    assert_eq!(rows(&mut app, false), ["Rat 10/10", "Bear 20/250"]);
    Ok(())
}

#[test]
fn tracked_boss_opens_matching_catalogue_entry_across_pages() -> TestResult {
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page, Query};
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_bosstiary_initialize();
    toolbar(&mut app, "bosstiary_tracker")?;
    command(&mut commands)?;
    let key = "oteryn:creature.ferumbras";
    reply(&mut app, &outbox, &tracker(true, &[(key, 7)]))?;
    pointer_click(&mut app, true, key, PointerButton::Primary)?;
    for (after, next, species, name) in [
        (0, Some(1), "oteryn:creature.orc", "Orc"),
        (1, None, key, "Ferumbras"),
    ] {
        let PlayCommand::Feature(cmd) = commands.try_recv()? else {
            return Err("boss catalogue".into());
        };
        assert_eq!(
            Query::decode(&cmd.payload).ok_or("boss request")?.after,
            after
        );
        let entry = Entry {
            key: species.into(),
            name: name.into(),
            category: 1,
            kills: 1,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        };
        outbox.bevy_bosstiary_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Page {
                entries: vec![entry],
                points: 0,
                next,
            }
            .encode()
            .ok_or("boss page")?,
        });
        app.update();
    }
    let owner = app.world().non_send::<HostOwner>();
    assert!(owner.settings.preferences.panel_visible("bosstiary"));
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .boss_encounter_panel();
    assert_eq!(panel.fields[0], key);
    Ok(())
}

#[test]
fn rejected_tracked_boss_request_preserves_feedback_on_next_frame() {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_bosstiary_initialize();
    link.boss_encounter_edit(1, "x".repeat(513));
    assert!(!link.tracked_boss_open("oteryn:creature.ferumbras"));
    let feedback = link.boss_encounter_panel().feedback;
    assert!(feedback.is_some());
    link.boss_encounter_edit(1, String::new());
    link.tracked_boss_continue();
    let panel = link.boss_encounter_panel();
    assert_eq!(panel.feedback, feedback);
    assert!(panel.tracker_target.is_none());
    assert!(commands.try_recv().is_err());
}

#[test]
fn recovered_bestiary_tracker_renders_authoritative_maximum_once_without_old_generation_update()
-> TestResult {
    // audit row L11-091
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    let _read = command(&mut commands)?;
    let entries = (0..oteryn_protocol_oteryn::cyclopedia_tracker::MAX_TRACKED)
        .map(|index| {
            (
                format!("oteryn:creature.audit_{index}"),
                u32::try_from(index + 1),
            )
        })
        .map(|(key, kills)| Ok((key, kills?)))
        .collect::<Result<Vec<_>, std::num::TryFromIntError>>()?;
    let snapshot = TrackerSnapshot {
        boss: false,
        entries: entries
            .iter()
            .map(|(key, kills)| TrackerEntry {
                creature_key: key.clone(),
                kill_count: *kills,
                thresholds: [5, 25, 250],
                completed: false,
            })
            .collect(),
    };
    reply(&mut app, &outbox, &snapshot)?;
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_tracker_panel();
    assert_eq!(
        panel.bestiary_snapshot.as_ref().ok_or("snapshot")?.entries,
        snapshot.entries
    );
    assert!(owner.settings.preferences.panel_visible("bestiary-tracker"));
    assert!(
        commands.try_recv().is_err(),
        "no old-generation update was replayed"
    );
    Ok(())
}

#[test]
fn recovered_bosstiary_snapshot_keeps_eligible_toggle_and_excludes_zero_kill_boss() -> TestResult {
    // audit row L11-092
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bosstiary_tracker")?;
    let _read = command(&mut commands)?;
    let eligible = "oteryn:creature.eligible_boss";
    reply(&mut app, &outbox, &tracker(true, &[(eligible, 1)]))?;
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_tracker_panel();
    let snapshot = panel.bosstiary_snapshot.as_ref().ok_or("boss snapshot")?;
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].creature_key, eligible);
    assert!(snapshot.entries.iter().all(|entry| entry.kill_count > 0));
    assert!(
        commands.try_recv().is_err(),
        "dropped old-generation toggle was not replayed"
    );
    Ok(())
}

#[test]
fn the_order_menu_starts_closed_and_goes_with_its_window() -> TestResult {
    use crate::bevy_shell::gameplay_dialogs::popup::PopupScrim;

    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 383);
    reply(&mut app, &outbox, &tracker(false, &[]))?;
    assert_eq!(menu_entries(&mut app), 0);
    click(&mut app, false, &Action::Menu)?;
    assert_eq!(menu_entries(&mut app), 5);
    // The window goes, and its menu with it.
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        toggle(&mut owner, false);
    }
    app.update();
    let scrims = app
        .world_mut()
        .query::<&PopupScrim>()
        .iter(app.world())
        .count();
    assert_eq!((menu_entries(&mut app), scrims), (0, 0));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_question_on_its_way_adds_no_line_to_a_tracker_with_rows() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    command(&mut commands)?;
    let tracked = tracker(false, &[("oteryn:creature.rat", 3)]);
    reply(&mut app, &outbox, &tracked)?;
    let before = window_texts(&mut app, false);
    request(&app, false, Intent::Add, "oteryn:creature.wolf")?;
    command(&mut commands)?;
    app.update();
    assert_eq!(window_texts(&mut app, false), before);
    reply(&mut app, &outbox, &tracked)?;
    assert_eq!(window_texts(&mut app, false), before);
    Ok(())
}
