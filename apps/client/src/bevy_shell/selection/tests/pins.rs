use super::super::pin::PinTip;
use super::*;
use crate::character_selection::{ChannelChoice, CharacterRow};
use bevy::{
    camera::RenderTarget,
    picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput},
};
use std::path::PathBuf;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn roster(count: usize) -> Vec<CharacterRow> {
    (0..count)
        .map(|index| CharacterRow {
            character: OwnerCharacter {
                level: None,
                vocation: None,
                character_id: format!("character-{index}"),
                world_id: "world".into(),
                name: format!("Player {index:02}"),
                availability: CharacterAvailability::Available,
            },
            world_name: "World".into(),
            channels: vec![ChannelChoice {
                ping: Default::default(),
                id: "channel".into(),
                name: "Channel".into(),
                pvp_type: oteryn_platform_contracts::DirectoryPvpType::OptionalPvp,
                region: "EU".into(),
            }],
            available: true,
        })
        .collect()
}

/// The picker in a laid-out window with a real pointer.
fn picker(owner: HostOwner) -> TestResult<(App, Entity)> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    crate::bevy_shell::ui::window_layout::test_ui_layout(&mut app, UVec2::new(1024, 720));
    app.add_plugins(bevy::ui_widgets::ScrollAreaPlugin)
        .insert_non_send(owner)
        .add_systems(Startup, (setup, crate::bevy_shell::ui::setup))
        .add_systems(Update, (poll, project).chain())
        .add_systems(Update, keyboard.before(project))
        .add_systems(
            PostUpdate,
            reveal_selection.after(bevy::ui::UiSystems::PostLayout),
        );
    crate::bevy_shell::game_ui::modal::install(&mut app);
    crate::bevy_shell::exit::install(&mut app);
    let window = app
        .world_mut()
        .spawn((
            Window {
                resolution: (1024, 720).into(),
                ..default()
            },
            bevy::window::PrimaryWindow,
        ))
        .id();
    app.update();
    // Keep the headless camera from the layout fixture as the sole UI camera.
    let shell_camera = app
        .world_mut()
        .query::<(Entity, &Camera)>()
        .iter(app.world())
        .find_map(|(entity, camera)| (camera.order == 1).then_some(entity))
        .ok_or("shell camera")?;
    app.world_mut().despawn(shell_camera);
    Ok((app, window))
}

/// The login picker over the settings saved at `path`, with its character list open.
fn login(path: PathBuf) -> TestResult<(App, Entity, thread::JoinHandle<SelectionAction>)> {
    login_with(path, roster(12))
}

fn login_with(
    path: PathBuf,
    rows: Vec<CharacterRow>,
) -> TestResult<(App, Entity, thread::JoinHandle<SelectionAction>)> {
    let (bridge, callback) = SelectionBridge::new();
    let mut owner = HostOwner::new(Some(path))?;
    owner.selection = bridge;
    let (mut app, window) = picker(owner)?;
    let worker = thread::spawn(move || callback(&rows, "character-0", CancellationToken::new()));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !waiting(&app) && Instant::now() < deadline {
        app.update();
        thread::yield_now();
    }
    app.update();
    choose_route(&mut app)?;
    settle(&mut app);
    Ok((app, window, worker))
}

fn waiting(app: &App) -> bool {
    let owner = app.world().non_send::<HostOwner>();
    owner.selection.pending().is_some()
}

fn settle(app: &mut App) {
    for _ in 0..3 {
        app.update();
    }
}

fn order(app: &App) -> Vec<usize> {
    app.world().resource::<PickerState>().order.clone()
}

/// The rows as the list shows them, from top to bottom.
fn shown(app: &mut App) -> Vec<usize> {
    let mut rows = app
        .world_mut()
        .query::<(&Target, &UiGlobalTransform)>()
        .iter(app.world())
        .filter_map(|(target, at)| match target.choice {
            Choice::Row(index) => Some((at.translation.y, index)),
            _ => None,
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, index)| index).collect()
}

fn pin_at(app: &mut App, index: usize) -> TestResult<Vec2> {
    control_at(app, format!("selection.pin.{index}"))
}

fn control_at(app: &mut App, id: String) -> TestResult<Vec2> {
    Ok(app
        .world_mut()
        .query::<(&PickerControl, &UiGlobalTransform)>()
        .iter(app.world())
        .find_map(|(control, at)| (control.id == id).then_some(at.translation))
        .ok_or(id)?)
}

fn send(app: &mut App, window: Entity, position: Vec2, action: PointerAction) -> TestResult {
    let target = RenderTarget::default()
        .normalize(Some(window))
        .ok_or("primary target")?;
    app.world_mut().write_message(PointerInput::new(
        PointerId::Mouse,
        Location { target, position },
        action,
    ));
    app.update();
    Ok(())
}

fn hover(app: &mut App, window: Entity, position: Vec2) -> TestResult {
    let delta = Vec2::ZERO;
    send(app, window, position, PointerAction::Move { delta })?;
    app.update();
    Ok(())
}

fn click_pin(app: &mut App, window: Entity, index: usize) -> TestResult {
    let position = pin_at(app, index)?;
    click(app, window, position)
}

fn click(app: &mut App, window: Entity, position: Vec2) -> TestResult {
    hover(app, window, position)?;
    for action in [
        PointerAction::Press(PointerButton::Primary),
        PointerAction::Release(PointerButton::Primary),
    ] {
        send(app, window, position, action)?;
    }
    settle(app);
    Ok(())
}

fn arrow(app: &mut App, window: Entity, key_code: KeyCode) -> Option<usize> {
    app.world_mut()
        .write_message(bevy::input::keyboard::KeyboardInput {
            key_code,
            logical_key: bevy::input::keyboard::Key::Unidentified(
                bevy::input::keyboard::NativeKey::Unidentified,
            ),
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        });
    settle(app);
    app.world().resource::<PickerState>().selected
}

fn tips(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let tips = world
        .query_filtered::<Entity, With<PinTip>>()
        .iter(world)
        .collect::<Vec<_>>();
    world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(_, parent)| tips.contains(&parent.parent()))
        .map(|(text, _)| text.0.clone())
        .collect()
}

fn cancel(app: &mut App, worker: thread::JoinHandle<SelectionAction>) -> TestResult {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let id = owner.selection.pending().ok_or("pending")?.id;
    owner.selection.respond(id, SelectionAction::Cancel);
    let action = worker.join().map_err(|_| "selector worker")?;
    assert_eq!(action, SelectionAction::Cancel);
    Ok(())
}

#[test]
fn a_pinned_character_leads_the_list_and_stays_there_after_a_restart() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let (mut app, window, worker) = login(path.clone())?;
    assert_eq!(shown(&mut app), (0..12).collect::<Vec<_>>());

    // Two quick clicks pin two characters; the rows under them are neither chosen nor played.
    click_pin(&mut app, window, 3)?;
    assert_eq!(shown(&mut app), [3, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
    click_pin(&mut app, window, 2)?;
    assert_eq!(shown(&mut app), [2, 3, 0, 1, 4, 5, 6, 7, 8, 9, 10, 11]);
    assert!(waiting(&app), "a pin press must not enter the game");
    assert_eq!(app.world().resource::<PickerState>().selected, Some(0));

    // The arrow keys walk the list as it is shown.
    assert_eq!(arrow(&mut app, window, KeyCode::ArrowUp), Some(3));
    assert_eq!(arrow(&mut app, window, KeyCode::ArrowDown), Some(0));
    cancel(&mut app, worker)?;
    drop(app);

    let (mut app, window, worker) = login(path)?;
    assert_eq!(shown(&mut app), [2, 3, 0, 1, 4, 5, 6, 7, 8, 9, 10, 11]);
    // A released character returns to its own place.
    click_pin(&mut app, window, 2)?;
    assert_eq!(shown(&mut app), [3, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
    cancel(&mut app, worker)
}

/// The marked column with its direction, as the heading shows it.
fn arrow_name(app: &mut App) -> Option<String> {
    app.world_mut()
        .query::<&Name>()
        .iter(app.world())
        .find(|name| name.starts_with("selection.sort."))
        .map(|name| name.as_str().to_owned())
}

#[test]
fn a_press_on_a_heading_sorts_the_list_and_a_second_one_turns_it() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let rows = || {
        let mut rows = roster(4);
        for (row, level) in rows.iter_mut().zip([Some(30), Some(10), Some(20), None]) {
            row.character.level = level;
        }
        rows[1].character.vocation = Some("Druid".into());
        rows[3].character.vocation = Some("Knight".into());
        rows
    };
    let (mut app, window, worker) = login_with(path.clone(), rows())?;
    click_pin(&mut app, window, 2)?;
    assert_eq!(shown(&mut app), [2, 0, 1, 3]);
    let press = |app: &mut App, column: u8| -> TestResult {
        let at = control_at(app, format!("selection.sort.{column}"))?;
        click(app, window, at)
    };
    // The vocation keeps the pinned character first; equal rows follow the name.
    press(&mut app, 4)?;
    assert_eq!(shown(&mut app), [2, 0, 1, 3]);
    press(&mut app, 4)?;
    assert_eq!(shown(&mut app), [2, 3, 1, 0]);
    // Another heading starts ascending; the level mixes the pinned character in.
    press(&mut app, 3)?;
    assert_eq!(shown(&mut app), [3, 1, 2, 0]);
    assert_eq!(
        arrow_name(&mut app).as_deref(),
        Some("selection.sort.ascending")
    );
    press(&mut app, 3)?;
    assert_eq!(shown(&mut app), [0, 2, 1, 3]);
    assert_eq!(
        arrow_name(&mut app).as_deref(),
        Some("selection.sort.descending")
    );
    assert!(waiting(&app), "a heading must not enter the game");
    cancel(&mut app, worker)?;
    drop(app);

    let (mut app, _, worker) = login_with(path, rows())?;
    assert_eq!(shown(&mut app), [0, 2, 1, 3]);
    cancel(&mut app, worker)
}

#[test]
fn the_emblem_choice_is_back_after_a_restart() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    for wanted in [true, false] {
        let (mut app, _, worker) = login(path.clone())?;
        assert_eq!(app.world().resource::<PickerState>().outfits, !wanted);
        let source = app
            .world_mut()
            .query::<(Entity, &PickerControl)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                (control.id == "selection.show_outfits").then_some(entity)
            })
            .ok_or("emblem choice")?;
        app.world_mut()
            .trigger(bevy::ui_widgets::ValueChange::<bool> {
                source,
                value: wanted,
                is_final: true,
            });
        settle(&mut app);
        assert_eq!(app.world().resource::<PickerState>().outfits, wanted);
        cancel(&mut app, worker)?;
    }
    Ok(())
}

#[test]
fn the_automatic_reconnect_is_turned_on_in_the_character_list_and_stays_on() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    for before in [false, true] {
        let (mut app, _, worker) = login(path.clone())?;
        let control = |app: &mut App| {
            app.world_mut()
                .query::<(Entity, &PickerControl, Has<Checked>)>()
                .iter(app.world())
                .find(|(_, control, _)| control.id == "selection.auto_reconnect")
                .map(|(entity, _, on)| (entity, on))
        };
        let (source, on) = control(&mut app).ok_or("automatic reconnect")?;
        assert_eq!(on, before, "the box shows the saved option");
        app.world_mut()
            .trigger(bevy::ui_widgets::ValueChange::<bool> {
                source,
                value: true,
                is_final: true,
            });
        settle(&mut app);
        assert_eq!(control(&mut app).map(|(_, on)| on), Some(true));
        let owner = app.world().non_send::<HostOwner>();
        assert!(owner.settings.preferences.game_window.auto_reconnect);
        cancel(&mut app, worker)?;
    }
    Ok(())
}

#[test]
fn the_picked_automatic_reconnect_holds_for_the_character_that_enters() -> TestResult {
    let first = Some([1; 16]);
    let second = Some([2; 16]);
    for wanted in [true, false] {
        let folder = tempfile::tempdir()?;
        let (mut app, _, worker) = login(folder.path().join("preferences.json"))?;
        {
            // Both characters played before with the other choice.
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let settings = &mut owner.settings;
            for character in [first, second] {
                settings.select_character(character);
                let mut preferences = settings.preferences.clone();
                preferences.game_window.auto_reconnect = !wanted;
                settings.apply(preferences);
            }
            settings.select_character(None);
        }
        settle(&mut app);
        let source = app
            .world_mut()
            .query::<(Entity, &PickerControl)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                (control.id == "selection.auto_reconnect").then_some(entity)
            })
            .ok_or("automatic reconnect")?;
        app.world_mut()
            .trigger(bevy::ui_widgets::ValueChange::<bool> {
                source,
                value: wanted,
                is_final: true,
            });
        settle(&mut app);
        cancel(&mut app, worker)?;
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.enter_character(first);
        assert_eq!(
            owner.settings.preferences.game_window.auto_reconnect,
            wanted
        );
        // The next character list was not touched: the second character keeps its own choice.
        owner.enter_character(None);
        owner.enter_character(second);
        assert_eq!(
            owner.settings.preferences.game_window.auto_reconnect,
            !wanted
        );
    }
    Ok(())
}

#[test]
fn the_list_follows_the_selected_character_to_its_pinned_place() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (mut app, window, worker) = login(folder.path().join("preferences.json"))?;
    for index in 1..12 {
        assert_eq!(arrow(&mut app, window, KeyCode::ArrowDown), Some(index));
    }
    let scroll = |app: &App| -> TestResult<f32> {
        let list = app.world().resource::<PickerState>().list.ok_or("list")?;
        let scroll = app.world().get::<ScrollPosition>(list).ok_or("scroll")?;
        Ok(scroll.0.y)
    };
    assert!(scroll(&app)? > 0.);
    click_pin(&mut app, window, 11)?;
    assert_eq!(order(&app).first(), Some(&11));
    assert_eq!(app.world().resource::<PickerState>().selected, Some(11));
    assert!(scroll(&app)? < 1., "the pinned selection is in view");
    cancel(&mut app, worker)
}

#[test]
fn the_pin_explains_itself_unless_tooltips_are_off() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (mut app, window, worker) = login(folder.path().join("preferences.json"))?;
    let at = pin_at(&mut app, 1)?;
    hover(&mut app, window, at)?;
    assert_eq!(tips(&mut app), ["Przypnij postać na górze listy"]);
    hover(&mut app, window, Vec2::new(2., 2.))?;
    assert!(tips(&mut app).is_empty());

    click_pin(&mut app, window, 1)?;
    hover(&mut app, window, Vec2::new(2., 2.))?;
    let at = pin_at(&mut app, 1)?;
    hover(&mut app, window, at)?;
    assert_eq!(tips(&mut app), ["Odepnij postać"]);
    hover(&mut app, window, Vec2::new(2., 2.))?;

    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.tooltips_enabled = false;
    hover(&mut app, window, at)?;
    assert!(tips(&mut app).is_empty());
    cancel(&mut app, worker)
}

#[test]
fn the_training_window_offers_no_pins() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    owner.settings.preferences.pinned_characters = vec!["character-3".into()];
    owner.selection.open_training(&roster(5), "character-0");
    let (mut app, _) = picker(owner)?;
    app.update();
    press_picker(&mut app, "selection.channel.0")?;
    press_picker(&mut app, "selection.next")?;
    assert_eq!(order(&app), [0, 1, 2, 3, 4]);
    assert!(pin_at(&mut app, 3).is_err());
    Ok(())
}

#[test]
fn a_full_pin_list_drops_its_oldest_pin() -> TestResult {
    let mut settings = crate::play::SettingsState::new(None);
    let most = crate::play::ReferencePreferences::MAX_PINNED_CHARACTERS;
    for index in 0..=most {
        settings.toggle_pinned_character(&format!("character-{index}"));
    }
    let pins = &settings.preferences.pinned_characters;
    assert_eq!(pins.len(), most);
    assert_eq!(pins.first().map(String::as_str), Some("character-1"));
    // Damaged data is refused as a whole, as for every other setting.
    let mut damaged = settings.preferences.clone();
    damaged.pinned_characters = vec!["same".into(), "same".into()];
    assert!(!settings.accept(damaged));
    Ok(())
}
