
use super::*;

#[test]
fn page_states_the_backlog_frame_limit() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = super::super::navigation_tests::options_page(Page::Screenshots)?;
    app.update();
    app.update();
    let world = app.world_mut();
    assert!(
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0.contains("64 MiB"))
    );
    Ok(())
}
#[test]
fn folder_action_uses_applied_capture_directory() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let folder = fixture.path().join("captures with spaces");
    let mut app = super::super::navigation_tests::options_page(Page::Screenshots)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .screenshots
        .directory = folder.to_string_lossy().into_owned();
    app.insert_resource(FolderOpener(|directory| {
        use std::io::Write;
        let mut file = std::fs::File::options()
            .append(true)
            .create(true)
            .open(directory.join("opened"))?;
        file.write_all(b"1")?;
        std::thread::sleep(std::time::Duration::from_millis(100));
        Ok(())
    }));
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "screenshots.open-folder").then_some(entity))
        .ok_or("folder button")?;
    app.world_mut().trigger(Activate { entity: button });
    app.world_mut().trigger(Activate { entity: button });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !folder.join("opened").exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert_eq!(std::fs::read(folder.join("opened"))?, b"1");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(folder.metadata()?.permissions().mode() & 0o077, 0);
    }
    Ok(())
}
#[test]
fn destination_uses_draft_cancel_and_persisted_apply() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("gap60-settings");
    let path = root.join("preferences.json");
    let folder = root.join("captures").to_string_lossy().into_owned();
    let mut app = super::super::tests::app(Page::Screenshots, Some(path.clone()))?;
    app.world_mut()
        .spawn((Folder(String::new()), EditableText::new(&folder)));
    let button = app.world_mut().spawn_empty().observe(use_folder).id();
    app.world_mut().trigger(Activate { entity: button });
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        owner
            .preferences_draft()
            .ok_or("draft")?
            .screenshots
            .directory,
        folder
    );
    assert!(owner.settings.preferences.screenshots.directory.is_empty());
    app.world_mut().non_send_mut::<HostOwner>().cancel();
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .ok_or("draft")?
            .screenshots
            .directory
            .is_empty()
    );
    app.world_mut().trigger(Activate { entity: button });
    app.world_mut().non_send_mut::<HostOwner>().apply(true);
    assert_eq!(
        crate::play::SettingsState::new(Some(path))
            .preferences
            .screenshots
            .directory,
        folder
    );
    Ok(())
}
