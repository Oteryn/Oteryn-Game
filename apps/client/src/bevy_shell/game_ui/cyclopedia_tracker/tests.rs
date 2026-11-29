use super::*;
use crate::{
    bevy_shell::{
        owner::ActivePlay,
        ui::{Control as ToolbarControl, toolbar::open_toolbar},
    },
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use oteryn_client_runtime::{
    cyclopedia_tracker::{
        TrackerAction, TrackerEntry, TrackerRequest, TrackerSnapshot, encode_domain_snapshot,
        encode_request, encode_snapshot,
    },
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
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
    outbox.bevy_cyclopedia_tracker_initialize();
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    install_window(prepare, &mut app, ActivePlay { view, link })?;
    Ok((app, commands, outbox))
}

fn install_window(
    prepare: impl FnOnce(&mut HostOwner),
    app: &mut App,
    mut play: ActivePlay,
) -> TestResult {
    play.link.use_shared_frontend();
    let mut owner = HostOwner::new(None)?;
    prepare(&mut owner);
    play.view.use_shared_frontend();
    owner.play = Some(play);
    owner.phase = Phase::Playing;
    app.insert_non_send(owner)
        .init_resource::<InputFocus>()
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
    install(app);
    app.update();
    Ok(())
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
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (control.boss == boss && control.action == *action).then_some(entity)
        })
        .ok_or("control absent")?;
    app.world_mut().trigger(Activate { entity });
    // `finish` acts in PostUpdate; the window shows the result on the next frame.
    app.update();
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
    assert!(shows(&mut app, "rat: 3/250 kills"), "{:?}", texts(&mut app));

    let field = app
        .world_mut()
        .query::<(Entity, &KeyField)>()
        .iter(app.world())
        .find_map(|(entity, field)| (!field.0).then_some(entity))
        .ok_or("key field")?;
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new(" oteryn:creature.wolf "));
    click(&mut app, false, &Action::Track)?;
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
        shows(&mut app, "wolf: 0/250 kills"),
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
    assert!(!shows(&mut app, "rat: 3/250 kills"));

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
        shows(&mut app, "wolf: 7/250 kills"),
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
        shows(&mut app, "ferumbras: 2/250 kills"),
        "{:?}",
        texts(&mut app)
    );
    assert!(shows(&mut app, "wolf: 7/250 kills"));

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
fn control_disabled(
    app: &mut App,
    boss: bool,
    action: &Action,
) -> Result<bool, Box<dyn std::error::Error>> {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (control.boss == boss && control.action == *action).then_some(entity)
        })
        .ok_or("control absent")?;
    Ok(app.world().get::<InteractionDisabled>(entity).is_some())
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
fn bestiary_tracker_key_editor_keeps_focus_and_text_across_domain_pushes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    toolbar(&mut app, "bestiary_tracker")?;
    command(&mut commands)?;
    reply(
        &mut app,
        &outbox,
        &tracker(false, &[("oteryn:creature.rat", 3)]),
    )?;
    let field = app
        .world_mut()
        .query::<(Entity, &KeyField)>()
        .iter(app.world())
        .find_map(|(entity, field)| (!field.0).then_some(entity))
        .ok_or("key field")?;
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new("oteryn:creature.wo"));
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(field, bevy::input_focus::FocusCause::Navigated);
    // A credited kill pushes domain 98 while the player is typing.
    outbox.bevy_cyclopedia_tracker_push(
        encode_domain_snapshot(
            &tracker(false, &[("oteryn:creature.rat", 4)]),
            &tracker(true, &[]),
        )
        .ok_or("domain snapshot")?,
    );
    app.update();
    assert!(shows(&mut app, "rat: 4/250 kills"), "{:?}", texts(&mut app));
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    assert_eq!(
        app.world()
            .get::<EditableText>(field)
            .ok_or("key field despawned")?
            .value()
            .to_string(),
        "oteryn:creature.wo"
    );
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
        window_texts(&mut app, true).contains(&"ferumbras: 2/250 kills".to_owned()),
        "{:?}",
        window_texts(&mut app, true)
    );

    // A Bosstiary request in flight leaves the Bestiary window usable.
    click(&mut app, true, &Action::Refresh)?;
    assert_eq!(command(&mut commands)?.kind, 384);
    assert!(control_disabled(&mut app, true, &Action::Refresh)?);
    assert!(!control_disabled(&mut app, false, &Action::Refresh)?);
    // A Bestiary refresh waits for it and then goes out.
    click(&mut app, false, &Action::Refresh)?;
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
fn tracker_sort_and_hide_completed_controls_reorder_and_filter_rows() -> TestResult {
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
    let rows = |app: &mut App| -> Vec<String> {
        window_texts(app, false)
            .into_iter()
            .filter(|text| text.contains("/250 kills"))
            .collect()
    };
    let (bear, rat, wolf) = (
        "bear: 20/250 kills",
        "rat: 4/250 kills",
        "wolf: 250/250 kills (complete)",
    );
    assert_eq!(rows(&mut app), [bear, rat, wolf]);
    click(&mut app, false, &Action::Sort(TrackerSort::Kills))?;
    assert_eq!(rows(&mut app), [wolf, bear, rat]);
    assert!(shows(&mut app, "Sort: kills"));
    // Kills left to the next stage: wolf none, rat 1 (to 5), bear 5 (to 25).
    click(&mut app, false, &Action::Sort(TrackerSort::Remaining))?;
    assert_eq!(rows(&mut app), [wolf, rat, bear]);
    click(&mut app, false, &Action::Sort(TrackerSort::Name))?;
    assert_eq!(rows(&mut app), [bear, rat, wolf]);
    click(&mut app, false, &Action::HideCompleted(true))?;
    assert_eq!(rows(&mut app), [bear, rat]);
    assert!(shows(&mut app, "Show completed"));
    click(&mut app, false, &Action::HideCompleted(false))?;
    assert_eq!(rows(&mut app), [bear, rat, wolf]);
    assert!(commands.try_recv().is_err(), "sorting is local");
    Ok(())
}

#[test]
fn open_tracker_windows_are_saved_in_the_layout_and_reopen_next_session() -> TestResult {
    let (mut app, mut commands, _outbox) = fixture()?;
    toolbar(&mut app, "bosstiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 384);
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

fn keyboard_app() -> App {
    use bevy::{
        asset::AssetPlugin,
        input::InputPlugin,
        input_focus::{InputDispatchPlugin, InputFocusPlugin, tab_navigation::TabNavigationPlugin},
        text::{RemSize, TextPlugin},
        ui_widgets::{ButtonPlugin, TextInputPlugin},
        window::WindowPlugin,
    };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        InputPlugin,
        InputFocusPlugin,
        InputDispatchPlugin,
        TabNavigationPlugin,
        WindowPlugin::default(),
        TextPlugin,
        TextInputPlugin,
        ButtonPlugin,
    ))
    .init_resource::<UiScale>()
    .init_resource::<RemSize>()
    .add_systems(PostUpdate, bevy::ui::widget::update_editable_text_styles);
    app
}

fn install_keyboard_font(app: &mut App) {
    let font = app
        .world_mut()
        .resource_mut::<Assets<Font>>()
        .add(Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/assets/FiraMono-subset.ttf"
            ))
            .to_vec(),
        ));
    app.world_mut().resource_mut::<Skins>().font = font;
}

fn type_key(app: &mut App, creature: &str) -> TestResult {
    use bevy::{
        input::{
            ButtonState,
            keyboard::{Key, KeyboardInput},
        },
        input_focus::AcquireFocus,
        window::PrimaryWindow,
    };
    let world = app.world_mut();
    let field = world
        .query_filtered::<Entity, With<KeyField>>()
        .single(world)?;
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)?;
    world.trigger(AcquireFocus {
        focused_entity: field,
        window,
    });
    assert_eq!(world.resource::<InputFocus>().get(), Some(field));
    for (key_code, logical_key, state) in [
        (KeyCode::ControlLeft, Key::Control, ButtonState::Pressed),
        (
            KeyCode::KeyA,
            Key::Character("a".into()),
            ButtonState::Pressed,
        ),
        (
            KeyCode::KeyA,
            Key::Character("a".into()),
            ButtonState::Released,
        ),
        (KeyCode::ControlLeft, Key::Control, ButtonState::Released),
    ] {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key,
            state,
            text: None,
            repeat: false,
            window,
        });
        app.update();
    }
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::KeyO,
        logical_key: Key::Character(creature.into()),
        state: ButtonState::Pressed,
        text: Some(creature.into()),
        repeat: false,
        window,
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<EditableText>(field)
            .ok_or("tracker key editor absent")?
            .value()
            .to_string(),
        creature
    );
    Ok(())
}

#[test]
fn acquired_bestiary_field_accepts_typed_creature_key_and_tracks_it() -> TestResult {
    let (mut app, mut commands, outbox) = fixture_app(|_| {}, keyboard_app())?;
    install_keyboard_font(&mut app);
    toolbar(&mut app, "bestiary_tracker")?;
    assert_eq!(command(&mut commands)?.kind, 383);
    reply(&mut app, &outbox, &tracker(false, &[]))?;
    let creature = "oteryn:creature.wolf";
    type_key(&mut app, creature)?;
    press_tracker_button(&mut app, false, &Action::Track)?;
    let add = command(&mut commands)?;
    assert_eq!(add.kind, 383);
    assert_eq!(add.payload, change(TrackerAction::Add, creature)?);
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
    let rows = |app: &mut App| {
        window_texts(app, false)
            .into_iter()
            .filter(|text| text.contains(" kills"))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&mut app), ["bear: 20/250 kills", "rat: 10/10 kills"]);
    click(&mut app, false, &Action::Reverse)?;
    assert_eq!(rows(&mut app), ["rat: 10/10 kills", "bear: 20/250 kills"]);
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
    click(&mut app, true, &Action::Open(key.into()))?;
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
    link.boss_encounter_browse(
        "dragon",
        oteryn_client_ui::boss_encounter::BossCategory::All,
        false,
    );
    link.boss_visibility_toggle(false, 1);
    link.boss_visibility_toggle(true, 2);
    link.boss_encounter_edit(1, "x".repeat(513));
    let before = link.boss_encounter_panel();
    assert!(!link.tracked_boss_open("oteryn:creature.ferumbras"));
    let feedback = link.boss_encounter_panel().feedback;
    assert!(feedback.is_some());
    link.boss_encounter_edit(1, String::new());
    link.tracked_boss_continue();
    let panel = link.boss_encounter_panel();
    assert_eq!(panel.feedback, feedback);
    assert_eq!(panel.browser_search, before.browser_search);
    assert_eq!(panel.hidden_stages, before.hidden_stages);
    assert_eq!(panel.hidden_rarities, before.hidden_rarities);
    assert!(panel.tracker_target.is_none());
    assert!(commands.try_recv().is_err());
}

fn press_tracker_button(app: &mut App, boss: bool, action: &Action) -> TestResult {
    use bevy::{
        camera::NormalizedRenderTarget,
        picking::{
            backend::HitData,
            events::{Pointer, PointerClick, PointerPress, PointerRelease},
            pointer::{Location, PointerButton, PointerId},
        },
        ui_widgets::Button,
    };
    let world = app.world_mut();
    let (entity, _) = world
        .query_filtered::<(Entity, &Control), With<Button>>()
        .iter(world)
        .find(|(_, control)| control.boss == boss && control.action == *action)
        .ok_or("tracker button absent")?;
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: NormalizedRenderTarget::None {
                width: 100,
                height: 100,
            },
            position: Vec2::ZERO,
        },
    );
    let button = PointerButton::Primary;
    let hit = HitData::new(Entity::PLACEHOLDER, 0., None, None);
    world.trigger(PointerPress {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
    });
    world.flush();
    assert!(world.get::<bevy::ui::Pressed>(entity).is_some());
    world.trigger(PointerClick {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    world.flush();
    world.trigger(PointerRelease {
        entity,
        pointer,
        button,
        hit,
    });
    app.update();
    app.update();
    Ok(())
}

#[test]
#[ignore = "requires a fresh P22a node-boot capture"]
fn e2e_p22a_replays_live_tracker_controls() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{exchange_tracker, initialize_replay_play, publish_replay_play};
    use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerRefusal, decode_refusal};
    use oteryn_session::qualification_replay::replay_production_path;
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, LogoutResult};
    use std::time::Duration;

    const RAT: &str = "oteryn:creature.rat";
    const UNKNOWN: &str = "oteryn:creature.no-such-race-p22a";
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let directory = std::path::Path::new(&directory);
    let character = std::fs::read(directory.join("p22a-character.bin"))?;
    let character: [u8; 16] = character
        .try_into()
        .map_err(|_| "invalid captured character id")?;
    let mut capabilities = CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    capabilities.sort_unstable();
    capabilities.dedup();

    let expected_sessions: &[&[(bool, Intent, &str, bool)]] = &[
        &[
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
            (false, Intent::Add, RAT, true),
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
            (false, Intent::Add, UNKNOWN, true),
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
        ],
        &[
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
            (false, Intent::Remove, RAT, false),
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
        ],
        &[
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
        ],
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for (phase, expected) in expected_sessions.iter().enumerate() {
            let phase = phase + 1;
            let incoming = std::fs::read(directory.join(format!("p22a-{phase}-server.bin")))?;
            let outgoing = std::fs::read(directory.join(format!("p22a-{phase}-commands.bin")))?;
            let admission = Admission {
                schema_revision: 1,
                character_id: CharacterId::decode(&character).map_err(|e| format!("{e:?}"))?,
                // The replay compares all bytes following ClientBootstrap. No credentials are saved.
                admission_material: b"p22a-wire-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: &capabilities,
                appearance_items: None,
                deadline: Duration::from_secs(2),
            };
            replay_production_path(&incoming, &outgoing, admission, async |session| {
                let (link, mut commands, outbox) = play_channel();
                let mut held = Vec::new();
                publish_replay_play(session, &outbox, &mut held);
                let mut app = keyboard_app();
                let position = session.world_spatial().actor_position;
                let view = PlayView::new(
                    oteryn_renderer::TileCoord::new(position.x, position.y),
                    position.floor,
                    &[],
                )?;
                install_window(|_| {}, &mut app, ActivePlay { view, link })?;
                install_keyboard_font(&mut app);
                {
                    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                    let play = owner.play.as_mut().ok_or("missing active play")?;
                    // The recorded journey starts with tracker commands. Present the
                    // captured scope before arming unrelated native startup queries.
                    play.view
                        .tick(&play.link)
                        .map_err(|_| "initial scope presentation failed")?;
                }
                initialize_replay_play(session, &outbox)?;
                publish_replay_play(session, &outbox, &mut held);
                let mut visible_rat = phase == 2;
                for (index, &(boss, intent, key, rat)) in expected.iter().enumerate() {
                    eprintln!(
                        "P22a replay phase={phase} index={index} boss={boss} intent={intent:?}"
                    );
                    if index < 2 {
                        toolbar(
                            &mut app,
                            if boss {
                                "bosstiary_tracker"
                            } else {
                                "bestiary_tracker"
                            },
                        )?;
                    } else {
                        let action = match intent {
                            Intent::Read => Action::Refresh,
                            Intent::Remove => Action::Stop(key.into()),
                            Intent::Add => {
                                type_key(&mut app, key)?;
                                Action::Track
                            }
                        };
                        assert!(!control_disabled(&mut app, boss, &action)?);
                        {
                            let owner = app.world().non_send::<HostOwner>();
                            let play = owner.play.as_ref().ok_or("missing active play")?;
                            assert!(!owner.modal_active(), "modal is blocking tracker control");
                            assert!(
                                !play.view.gameplay_input_blocked(&play.link),
                                "gameplay is blocking tracker control"
                            );
                        }
                        press_tracker_button(&mut app, boss, &action)?;
                    }
                    let request = command(&mut commands).map_err(|error| {
                        let state = app.world().resource::<State>();
                        format!("tracker control phase={phase} index={index} did not send: request_queued={} detail={error}", state.request.is_some())
                    })?;
                    assert_window(&mut app, boss, !boss && visible_rat, false, true);
                    assert_eq!(request.kind, if boss { 384 } else { 383 });
                    assert!(commands.try_recv().is_err());

                    let reply = exchange_tracker(session, &request, &outbox, &mut held).await?;
                    let refused = key == UNKNOWN;
                    if refused {
                        assert_eq!(reply.status, CommandStatus::Rejected);
                        assert_eq!(
                            decode_refusal(&reply.payload),
                            Some(TrackerRefusal::UnknownCreature)
                        );
                    } else {
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        let expected = TrackerSnapshot {
                            boss,
                            entries: (!boss && rat)
                                .then(|| TrackerEntry {
                                    creature_key: RAT.into(),
                                    kill_count: 0,
                                    thresholds: [10, 100, 250],
                                    completed: false,
                                })
                                .into_iter()
                                .collect(),
                        };
                        assert_eq!(
                            oteryn_client_runtime::cyclopedia_tracker::decode_snapshot(
                                &reply.payload
                            ),
                            Some(expected)
                        );
                    }
                    app.update();
                    assert_window(&mut app, false, rat, refused, false);
                    visible_rat = rat;
                    if index > 0 {
                        assert_window(&mut app, true, false, false, false);
                    }
                    assert!(commands.try_recv().is_err());
                }
                let logout = session.logout().await?;
                assert_eq!(logout.status, CommandStatus::Accepted);
                assert_eq!(logout.result, Some(LogoutResult::Accepted));
                session.drain_through_logout(logout).await?;
                Ok(())
            })
            .await?;
        }
        Ok(())
    })
}

fn assert_window(app: &mut App, boss: bool, rat: bool, refused: bool, pending: bool) {
    let world = app.world();
    let shown = &world.resource::<State>().shown[usize::from(boss)];
    let mut ancestor = shown.as_ref().map(|window| window.root);
    let row_nodes = shown
        .as_ref()
        .and_then(|window| world.get::<Children>(window.rows));
    assert_eq!(
        row_nodes.map_or(0, |children| children.len()),
        1 + usize::from(pending || refused),
        "boss={boss} rat={rat} pending={pending} refused={refused}"
    );
    while let Some(entity) = ancestor {
        assert!(
            world
                .get::<Node>(entity)
                .is_none_or(|node| node.display != Display::None)
        );
        ancestor = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    let texts = window_texts(app, boss);
    let count = |expected| {
        texts
            .iter()
            .filter(|text| text.as_str() == expected)
            .count()
    };
    assert_eq!(
        count(if boss {
            "Bosstiary Tracker"
        } else {
            "Bestiary Tracker"
        }),
        1
    );
    assert_eq!(count("Waiting for the server"), usize::from(pending));
    assert_eq!(count("No tracked creatures"), usize::from(!rat));
    assert_eq!(
        count("The server refused the tracker action"),
        usize::from(refused)
    );
    let rows: Vec<_> = texts
        .iter()
        .filter(|text| text.contains(" kills"))
        .collect();
    let expected: &[&str] = if rat { &["rat: 0/250 kills"] } else { &[] };
    assert_eq!(rows, expected);

    assert_eq!(count("Track"), usize::from(!boss));
    assert_eq!(count("Refresh"), 1);
    assert_eq!(count("Stop tracking"), usize::from(rat));
}
