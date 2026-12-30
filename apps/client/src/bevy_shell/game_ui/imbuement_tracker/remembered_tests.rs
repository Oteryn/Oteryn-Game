//! The duration groups that a player hides, at the next login of the same character.
use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The open tracker of the character over the settings saved at `profile`.
fn login(profile: &std::path::Path, character: u8) -> TestResult<App> {
    let mut owner = HostOwner::new(Some(profile.to_path_buf()))?;
    owner.enter_character(Some([character; 16]));
    let (link, commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    link.open_imbue_tracker();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup)
    .insert_non_send(owner);
    // The session stays open for as long as the app.
    app.insert_non_send((commands, outbox));
    install(&mut app);
    app.update();
    app.update();
    Ok(app)
}

fn hidden(app: &App) -> TestResult<[bool; 4]> {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.link.imbue_panel().tracker_hidden)
}

/// Opens the filter menu, whose groups are hidden and refuse a press until then.
fn open_menu(app: &mut App) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &dock::Toggle)>()
        .iter(world)
        .find_map(|(id, toggle)| matches!(toggle, dock::Toggle::Menu).then_some(id))
        .ok_or("tracker filter menu")?;
    world.trigger(Activate { entity });
    app.update();
    assert!(app.world().resource::<State>().menu);
    Ok(())
}

fn press_group(app: &mut App, group: usize) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(control.kind, Kind::Group(index) if index == group).then_some(entity)
        })
        .ok_or("group")?;
    world.trigger(Activate { entity });
    app.update();
    app.update();
    Ok(())
}

/// Waits until the background save has written the settings of this login.
fn saved(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    while owner.settings.preference_save_pending() {
        assert!(std::time::Instant::now() < deadline, "the save did not end");
        owner.poll([800, 600]);
    }
}

#[test]
fn hidden_imbuement_groups_come_back_at_the_next_login_of_the_character() -> TestResult {
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("client.json");
    let mut first = login(&profile, 1)?;
    open_menu(&mut first)?;
    press_group(&mut first, 0)?;
    press_group(&mut first, 3)?;
    assert_eq!(hidden(&first)?, [true, false, false, true]);
    saved(&mut first);
    drop(first);

    let mut again = login(&profile, 1)?;
    assert_eq!(hidden(&again)?, [true, false, false, true]);
    open_menu(&mut again)?;
    press_group(&mut again, 3)?;
    saved(&mut again);
    drop(again);
    assert_eq!(hidden(&login(&profile, 2)?)?, [false; 4]);
    assert_eq!(hidden(&login(&profile, 1)?)?, [true, false, false, false]);
    Ok(())
}
