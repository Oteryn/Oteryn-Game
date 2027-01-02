//! The World and Channel choice of a sign-in, before the characters are known.
use super::*;
use crate::character_selection::{ChannelChoice, WorldChoice};

#[test]
fn arrows_walk_the_worlds_and_channels_of_the_server() -> Result<(), Box<dyn std::error::Error>> {
    let (bridge, _characters) = SelectionBridge::new();
    let select = bridge.topology_selector();
    let mut owner = HostOwner::new(None)?;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Startup, setup)
        .add_systems(Update, (poll, project, keyboard).chain());
    app.update();
    let worker = thread::spawn(move || {
        let channel = |id: &str| ChannelChoice {
            id: id.into(),
            name: id.into(),
            region: "EU".into(),
            pvp_type: oteryn_platform_contracts::DirectoryPvpType::OpenPvp,
            ping: Default::default(),
        };
        let worlds = ["A", "B"].map(|world| WorldChoice {
            id: world.into(),
            name: world.into(),
            channels: vec![channel("east"), channel("west")],
        });
        select(&worlds, "A", false, CancellationToken::new())
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .non_send::<HostOwner>()
        .selection
        .topology_pending()
        .is_none()
        && Instant::now() < deadline
    {
        app.update();
        thread::yield_now();
    }
    app.update();
    let press = |app: &mut App, key_code| {
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code,
                logical_key: bevy::input::keyboard::Key::Unidentified(
                    bevy::input::keyboard::NativeKey::Unidentified,
                ),
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        app.update();
        app.update();
    };
    let world = |app: &App| app.world().resource::<PickerState>().route.world_row;
    for (key, chosen) in [
        (KeyCode::ArrowDown, 1),
        (KeyCode::ArrowDown, 1),
        (KeyCode::ArrowUp, 0),
        (KeyCode::ArrowDown, 1),
    ] {
        press(&mut app, key);
        assert_eq!(world(&app), Some(chosen));
    }
    press_picker(&mut app, "selection.channel.0")?;
    press(&mut app, KeyCode::ArrowDown);
    app.update();
    press_picker(&mut app, "selection.next")?;
    let chosen = worker
        .join()
        .map_err(|_| "topology worker")?
        .ok_or("no choice")?;
    assert_eq!(
        (chosen.world_id, chosen.channel_id),
        ("B".into(), "west".into())
    );
    Ok(())
}
