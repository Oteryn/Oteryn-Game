
use super::*;
use crate::play::{
    MinimapBinding, PlayView, PreferenceStore, ReferencePreferences, SettingsState, play_channel,
};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn press(app: &mut App, action: Action) {
    let button = app.world_mut().spawn(action).observe(activate).id();
    app.world_mut().trigger(Activate { entity: button });
}
fn device(app: &App) -> Result<(String, String), Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok((
        owner
            .preferences_draft()
            .ok_or("draft")?
            .audio_device
            .clone(),
        owner.settings.preferences.audio_device.clone(),
    ))
}

fn read_only_options_transfer(action: Action, name: &str) -> TestResult {
    let root =
        std::env::temp_dir().join(format!("bevy-options-reader-{name}-{}", std::process::id()));
    let result = (|| -> TestResult {
        let base = root.join("settings.json");
        let character = [3; 16];
        let active = PreferenceStore::character_path(&base, character);
        std::fs::create_dir_all(active.parent().ok_or("character settings directory")?)?;
        let mut saved = ReferencePreferences::default();
        saved.minimap.binding = Some(MinimapBinding {
            world: None,
            channel: None,
            generation: [1; 32],
            bundle: [2; 32],
            epoch: 1,
        });
        saved.minimap.tiles.push((100, 200, 7, 55));
        PreferenceStore::export_to(&saved, &active)?;

        let backup = active.with_extension("backup.json");
        let portable = root.join("portable.json");
        let mut incoming = saved.clone();
        incoming.minimap.tiles.push((101, 200, 7, 55));
        PreferenceStore::export_to(&incoming, &backup)?;
        if matches!(action, Action::Import) {
            PreferenceStore::export_to(&incoming, &portable)?;
        }
        let before = std::fs::read(&active)?;
        let backup_before = std::fs::read(&backup)?;

        let mut app = super::super::tests::app(Page::Help, Some(base))?;
        let mut writer = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
        let mut reader = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
        writer.bind_test_minimap(root.join("maps"));
        reader.bind_test_minimap(root.join("maps"));
        let (link, _, _) = play_channel();
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.cancel();
            owner.settings.select_character(Some(character));
            owner.play = Some(crate::bevy_shell::owner::ActivePlay { view: reader, link });
            owner.open_graphics();
        }
        app.world_mut().spawn((
            PathField,
            EditableText::new(portable.to_str().ok_or("portable settings path")?),
        ));

        press(&mut app, action);

        let owner = app.world().non_send::<HostOwner>();
        assert!(
            std::fs::read(&backup)? == backup_before,
            "reader rewrote the backup"
        );
        assert!(
            std::fs::read(&active)? == before,
            "reader rewrote character settings"
        );
        assert_eq!(owner.settings.preferences.minimap, saved.minimap);
        assert_eq!(
            owner.preferences_draft().ok_or("options draft")?.minimap,
            saved.minimap
        );
        if matches!(action, Action::Export) {
            assert_eq!(owner.settings.feedback, "Options exported");
            assert_eq!(
                PreferenceStore::read_transfer(&portable)?.minimap,
                saved.minimap
            );
        } else {
            assert_eq!(
                owner.settings.feedback,
                "The minimap is busy in another client"
            );
        }
        drop(app);
        drop(writer);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(root);
    result
}

#[test]
fn read_only_options_transfer_refuses_import() -> TestResult {
    read_only_options_transfer(Action::Import, "import")
}

#[test]
fn read_only_options_transfer_refuses_restore() -> TestResult {
    read_only_options_transfer(Action::Restore, "restore")
}

#[test]
fn read_only_options_transfer_refuses_reset() -> TestResult {
    read_only_options_transfer(Action::Defaults, "defaults")
}

#[test]
fn read_only_options_transfer_exports_saved_exploration() -> TestResult {
    read_only_options_transfer(Action::Export, "export")
}

#[test]
fn options_transfer_reports_minimap_lock_filesystem_error() -> TestResult {
    let root = std::env::temp_dir().join(format!("bevy-options-lock-error-{}", std::process::id()));
    let result = (|| -> TestResult {
        let maps = root.join("maps");
        let lock = maps
            .join("11111111-1111-4111-8111-111111111111")
            .join(format!("{}-{}-1.lock", "01".repeat(32), "02".repeat(32)));
        // A directory at the lock path prevents opening it even with elevated permissions.
        std::fs::create_dir_all(&lock)?;
        let error = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .err()
            .ok_or("a directory opened as a writable lock file")?;
        let expected = format!("Minimap storage is read-only: {error}");

        let mut app = super::super::tests::app(Page::Help, Some(root.join("settings.json")))?;
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), -7, &[])?;
        view.bind_test_minimap(maps);
        let (link, _, _) = play_channel();
        app.world_mut().non_send_mut::<HostOwner>().play =
            Some(crate::bevy_shell::owner::ActivePlay { view, link });

        for action in [Action::Import, Action::Restore, Action::Defaults] {
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .settings
                .feedback
                .clear();
            press(&mut app, action);
            assert_eq!(
                app.world().non_send::<HostOwner>().settings.feedback,
                expected
            );
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(root);
    result
}

#[test]
fn export_keeps_the_pending_draft_edits() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let export = fixture.path().join("export.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Help, Some(path.clone()))?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .edit_preferences(|draft| draft.audio_device = "Pending".into());
        app.world_mut().spawn((
            PathField,
            EditableText::new(export.to_str().ok_or("export path")?),
        ));
        press(&mut app, Action::Export);
        assert_eq!(
            app.world().non_send::<HostOwner>().settings.feedback,
            "Options exported"
        );
        assert!(
            PreferenceStore::read_transfer(&export)?
                .audio_device
                .is_empty()
        );
        assert_eq!(device(&app)?, ("Pending".into(), String::new()));
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        assert_eq!(
            SettingsState::new(Some(path.clone()))
                .preferences
                .audio_device,
            "Pending"
        );
        Ok(())
    })();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&export);
    result
}

#[test]
fn transfer_exports_resets_imports_and_restores_the_saved_options() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let export = fixture.path().join("export.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Help, Some(path.clone()))?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .edit_preferences(|draft| draft.audio_device = "Headset".into());
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        app.world_mut().non_send_mut::<HostOwner>().open_graphics();
        let field = app
            .world_mut()
            .spawn((PathField, EditableText::new("")))
            .id();
        press(&mut app, Action::Export);
        assert_eq!(
            app.world().non_send::<HostOwner>().settings.feedback,
            "Enter a file path"
        );
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("field")?
            .editor_mut()
            .set_text(export.to_str().ok_or("export path")?);
        press(&mut app, Action::Export);
        assert_eq!(
            PreferenceStore::read_transfer(&export)?.audio_device,
            "Headset"
        );
        press(&mut app, Action::Defaults);
        assert_eq!(device(&app)?, (String::new(), String::new()));
        assert!(
            SettingsState::new(Some(path.clone()))
                .preferences
                .audio_device
                .is_empty()
        );
        press(&mut app, Action::Import);
        assert_eq!(device(&app)?, ("Headset".into(), "Headset".into()));
        assert_eq!(
            SettingsState::new(Some(path.clone()))
                .preferences
                .audio_device,
            "Headset"
        );
        // The backup holds the options the import replaced.
        press(&mut app, Action::Restore);
        assert_eq!(device(&app)?, (String::new(), String::new()));
        assert!(
            SettingsState::new(Some(path.clone()))
                .preferences
                .audio_device
                .is_empty()
        );
        Ok(())
    })();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&export);
    let _ = std::fs::remove_file(path.with_extension("backup.json"));
    result
}
