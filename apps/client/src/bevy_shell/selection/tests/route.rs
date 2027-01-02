use super::super::route::PingCell;
use super::*;

#[test]
fn world_channel_back_filter_and_late_ping_preserve_selection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::character_selection::{ChannelChoice, CharacterRow};
    let key = |code, logical| bevy::input::keyboard::KeyboardInput {
        key_code: code,
        logical_key: logical,
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    };
    let (bridge, callback) = SelectionBridge::new();
    let mut owner = HostOwner::new(None)?;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        bevy::ui_widgets::ButtonPlugin,
    ))
    .add_message::<bevy::input::keyboard::KeyboardInput>()
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, setup)
    .add_systems(Update, (poll, keyboard, project).chain());
    let channel = |id: &str| ChannelChoice {
        id: id.into(),
        name: id.into(),
        region: "NA".into(),
        pvp_type: oteryn_platform_contracts::DirectoryPvpType::OpenPvp,
        ping: Default::default(),
    };
    let east = channel("east");
    let ping = east.ping.clone();
    let west = channel("west");
    let row = |id: &str, world: &str, channels| CharacterRow {
        character: OwnerCharacter {
            level: None,
            vocation: None,
            character_id: id.into(),
            name: id.into(),
            world_id: world.into(),
            availability: CharacterAvailability::Available,
        },
        world_name: world.into(),
        channels,
        available: true,
    };
    let rows = vec![
        row("other", "A", vec![west.clone()]),
        row("one", "B", vec![east.clone(), west.clone()]),
        row("two", "B", vec![west, east]),
    ];
    let worker = thread::spawn(move || callback(&rows, "two", CancellationToken::new()));
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .get_non_send::<HostOwner>()
        .is_some_and(|o| o.selection.pending().is_none())
        && Instant::now() < deadline
    {
        app.update();
        thread::yield_now();
    }
    app.update();
    assert_eq!(
        app.world().resource::<PickerState>().route.stage,
        Stage::Worlds
    );
    assert_eq!(app.world().resource::<PickerState>().route.worlds.len(), 2);
    let ping_cell = app
        .world_mut()
        .query::<(Entity, &PingCell)>()
        .iter(app.world())
        .find_map(|(e, c)| (c.channel == 0).then_some(e))
        .ok_or("ping")?;
    assert_eq!(
        app.world().get::<Text>(ping_cell).ok_or("ping text")?.0,
        "—"
    );
    let initial_focus = app.world().resource::<InputFocus>().get();
    ping.set(42).map_err(|_| "pre-populated ping")?;
    app.update();
    assert_eq!(
        app.world().get::<Text>(ping_cell).ok_or("ping text")?.0,
        "42 ms"
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), initial_focus);
    press_picker(&mut app, "selection.channel.1")?;
    let focused = app
        .world()
        .resource::<InputFocus>()
        .get()
        .ok_or("world focus")?;
    app.world_mut()
        .trigger(bevy::input_focus::FocusedInput::new(
            focused,
            key(KeyCode::Enter, bevy::input::keyboard::Key::Enter),
            Entity::PLACEHOLDER,
        ));
    app.update();
    assert_eq!(
        app.world().resource::<PickerState>().route.stage,
        Stage::Characters
    );
    app.world_mut()
        .write_message(key(KeyCode::Escape, bevy::input::keyboard::Key::Escape));
    app.update();
    assert_eq!(
        app.world().resource::<PickerState>().route.stage,
        Stage::Channels
    );
    press_picker(&mut app, "selection.world.1")?;
    press_picker(&mut app, "selection.channel.1")?;
    press_picker(&mut app, "selection.next")?;
    assert_eq!(
        app.world().resource::<PickerState>().route.stage,
        Stage::Characters
    );
    assert_eq!(app.world().resource::<PickerState>().order, vec![1, 2]);
    assert_eq!(app.world().resource::<PickerState>().selected, Some(2));
    press_picker(&mut app, "selection.row.1")?;
    press_picker(&mut app, "selection.row.2")?;
    press_picker(&mut app, "selection.play")?;
    assert_eq!(
        worker.join().map_err(|_| "selection worker")?,
        SelectionAction::Play {
            character_id: "two".into(),
            channel_id: Some("east".into())
        }
    );
    Ok(())
}

#[test]
fn an_automatic_run_walks_the_world_picker_to_the_wanted_channel() {
    let mut state = PickerState {
        request: Some(7),
        ..Default::default()
    };
    state.route.worlds = vec![Entry::World(0), Entry::World(1)];
    state.route.world_row = Some(0);
    state.route.channels = vec![Entry::Channel(0, 0)];
    let step = |state: &PickerState| state.directory_step(7, 1, 1);
    assert_eq!(step(&state).as_deref(), Some("selection.world.1"));
    state.route.world_row = Some(1);
    state.route.channels = vec![Entry::Channel(1, 0), Entry::Channel(1, 1)];
    assert_eq!(step(&state).as_deref(), Some("selection.channel.1"));
    state.route.channel_cursor = 1;
    assert_eq!(step(&state).as_deref(), Some("selection.next"));
    assert_eq!(state.directory_step(8, 1, 1), None);
    assert_eq!(state.directory_step(7, 1, 2), None);
}

#[test]
fn a_directory_chosen_before_sign_in_is_left_with_escape() -> Result<(), Box<dyn std::error::Error>>
{
    fixed_list(None, SelectionAction::Cancel)
}

#[test]
fn the_list_of_one_world_leads_back_to_the_world_chooser() -> Result<(), Box<dyn std::error::Error>>
{
    fixed_list(Some("selection.back"), SelectionAction::Worlds)
}

/// Opens the list of an already chosen World and Channel, then presses this control or Escape.
fn fixed_list(
    pressed: Option<&str>,
    answer: SelectionAction,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::character_selection::{ChannelChoice, CharacterRow};
    let (mut bridge, callback) = SelectionBridge::new();
    bridge.chosen_directory = true;
    let mut owner = HostOwner::new(None)?;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, setup)
        .add_systems(Update, (poll, keyboard, project).chain());
    let rows = [CharacterRow {
        character: OwnerCharacter {
            level: None,
            vocation: None,
            character_id: "one".into(),
            name: "one".into(),
            world_id: "A".into(),
            availability: CharacterAvailability::Available,
        },
        world_name: "A".into(),
        channels: vec![ChannelChoice {
            id: "east".into(),
            name: "east".into(),
            region: "NA".into(),
            pvp_type: oteryn_platform_contracts::DirectoryPvpType::OpenPvp,
            ping: Default::default(),
        }],
        available: true,
    }];
    let worker = thread::spawn(move || callback(&rows, "one", CancellationToken::new()));
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .non_send::<HostOwner>()
        .selection
        .pending()
        .is_none()
    {
        assert!(
            Instant::now() < deadline,
            "character picker was not reached"
        );
        app.update();
        thread::yield_now();
    }
    app.update();
    assert_eq!(
        app.world().resource::<PickerState>().route.stage,
        Stage::Characters
    );
    let ids: Vec<_> = app
        .world_mut()
        .query::<&PickerControl>()
        .iter(app.world())
        .map(|control| control.id.clone())
        .collect();
    let shown = |id: &str| ids.iter().any(|shown| shown == id);
    assert!(
        !shown("selection.channel"),
        "the list holds no other channel"
    );
    for offered in ["selection.play", "selection.cancel", "selection.back"] {
        assert!(shown(offered), "{offered} absent");
    }

    if let Some(control) = pressed {
        press_picker(&mut app, control)?;
    } else {
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code: KeyCode::Escape,
                logical_key: bevy::input::keyboard::Key::Escape,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        app.update();
    }
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .selection
            .pending()
            .is_none(),
        "the list stays open"
    );
    assert_eq!(worker.join().map_err(|_| "selection worker")?, answer);
    Ok(())
}
