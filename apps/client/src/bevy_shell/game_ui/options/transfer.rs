//! Row 164: the Misc page exports and imports the preferences, restores the last backup or
//! resets to defaults. Export writes the saved options and keeps the open draft's pending edits;
//! the other actions replace the saved options and reload the draft from the result.
use super::*;
use bevy::{text::EditableText, ui_widgets::Activate};
use std::path::Path;

#[derive(Component)]
pub(super) struct PathField;
#[derive(Component, Clone, Copy)]
pub(super) enum Action {
    Export,
    Import,
    Restore,
    Defaults,
}

/// The export file next to the preferences file.
fn default_path() -> String {
    crate::play::PreferenceStore::path()
        .map(|path| path.with_extension("export.json").display().to_string())
        .unwrap_or_default()
}

pub(super) fn build(commands: &mut Commands, parent: Entity, skins: &Skins) {
    section::label(
        commands,
        parent,
        skins,
        "Options Transfer: file to export to or import from",
    );
    let field = section::field(
        commands,
        parent,
        skins,
        "misc.transfer.path",
        &default_path(),
    );
    commands.entity(field).insert(PathField);
    let bar = section::bar(commands, parent);
    for (caption, action, id) in [
        ("Export", Action::Export, "misc.transfer.export"),
        ("Import", Action::Import, "misc.transfer.import"),
        ("Restore Backup", Action::Restore, "misc.transfer.restore"),
        (
            "Reset to Defaults",
            Action::Defaults,
            "misc.transfer.defaults",
        ),
    ] {
        let button = section::action(commands, bar, skins, caption, 140., id, false);
        commands.entity(button).insert(action).observe(activate);
    }
}

fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<&EditableText, With<PathField>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Misc) {
        return;
    }
    let Ok(&action) = actions.get(event.entity) else {
        return;
    };
    let path = fields
        .iter()
        .next()
        .map(|field| field.value().to_string().trim().to_owned())
        .unwrap_or_default();
    let result = (|| {
        if !matches!(action, Action::Export)
            && let Some(play) = &owner.play
        {
            play.view.require_minimap_preferences_writer()?;
        }
        let settings = &mut owner.settings;
        match action {
            Action::Export | Action::Import if path.is_empty() => {
                Err(std::io::Error::other("Enter a file path"))
            }
            Action::Export => settings.export_to(Path::new(&path)),
            Action::Import => settings.import_from(Path::new(&path)),
            Action::Restore => settings.restore_backup(),
            Action::Defaults => settings.reset_defaults(),
        }
    })();
    match result {
        Ok(()) => {
            if !matches!(action, Action::Export) && !owner.settings.preference_transfer_pending() {
                let saved = owner.settings.preferences.clone();
                owner.edit_preferences(|draft| *draft = saved);
            }
            owner.settings.feedback = if !matches!(action, Action::Export)
                && owner.settings.preference_transfer_pending()
            {
                crate::play::SettingsState::PREFERENCE_TRANSFER_PENDING
            } else {
                match action {
                    Action::Export => "Options exported",
                    Action::Import => "Options imported and saved",
                    Action::Restore => "Backup restored and saved",
                    Action::Defaults => "Defaults restored and saved",
                }
            }
            .into();
        }
        Err(error) => owner.settings.feedback = error.to_string(),
    }
    state.revision = state.revision.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{
        MinimapBinding, PlayView, PreferenceStore, ReferencePreferences, SettingsState,
        play_channel,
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

            let mut app = super::super::tests::app(Page::Misc, Some(base))?;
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
        let root =
            std::env::temp_dir().join(format!("bevy-options-lock-error-{}", std::process::id()));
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

            let mut app = super::super::tests::app(Page::Misc, Some(root.join("settings.json")))?;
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
            let mut app = super::super::tests::app(Page::Misc, Some(path.clone()))?;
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

    fn press_built(app: &mut App, id: &str) -> TestResult {
        let world = app.world_mut();
        let mut query = world.query::<(Entity, &Name)>();
        let mut matches = query
            .iter(world)
            .filter_map(|(entity, name)| (name.as_str() == id).then_some(entity));
        let button = matches.next().ok_or("production transfer button missing")?;
        assert!(
            matches.next().is_none(),
            "duplicate production control {id}"
        );
        world
            .resource_mut::<bevy::input_focus::InputFocus>()
            .set(button, bevy::input_focus::FocusCause::Navigated);
        world.write_message(bevy::input::keyboard::KeyboardInput {
            key_code: KeyCode::Enter,
            logical_key: bevy::input::keyboard::Key::Enter,
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        app.update();
        Ok(())
    }

    fn finish_transfer(app: &mut App) -> TestResult {
        let owner = app.world().non_send::<HostOwner>();
        assert!(owner.settings.preference_transfer_pending());
        assert_eq!(
            owner.settings.feedback,
            SettingsState::PREFERENCE_TRANSFER_PENDING
        );
        wait_for_write(app, |owner| owner.settings.preference_transfer_pending())
    }

    fn wait_for_write(app: &mut App, pending: impl Fn(&HostOwner) -> bool) -> TestResult {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while pending(app.world().non_send::<HostOwner>()) {
            if std::time::Instant::now() >= deadline {
                return Err(
                    "desktop schedule did not complete the background preference write".into(),
                );
            }
            app.update();
            std::thread::yield_now();
        }
        Ok(())
    }

    fn assert_feedback(app: &mut App, expected: &str) -> TestResult {
        app.update();
        let world = app.world_mut();
        let label = world
            .query_filtered::<&Text, With<super::super::Feedback>>()
            .single(world)?;
        assert_eq!(label.0, expected);
        Ok(())
    }

    #[test]
    fn transfer_exports_resets_imports_and_restores_the_saved_options() -> TestResult {
        run_transfer(None)
    }

    #[test]
    #[ignore = "requires live G05 admission"]
    fn captures_live_settings_export() -> TestResult {
        run_transfer(Some("transfer"))
    }

    #[test]
    #[ignore = "requires a fresh live G05 export and admission"]
    fn replays_live_settings_export_after_readmission() -> TestResult {
        run_transfer(Some("reopen"))
    }

    fn run_transfer(required_phase: Option<&str>) -> TestResult {
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
        });
        let fixture = tempfile::tempdir()?;
        let configured = std::env::var_os("OTERYN_G05_SETTINGS_DIR");
        let phase = std::env::var_os("OTERYN_G05_PHASE");
        let identity = std::env::var_os("OTERYN_G05_CHARACTER");
        match (
            configured.is_some(),
            phase.as_deref().and_then(std::ffi::OsStr::to_str),
            identity.is_some(),
        ) {
            (false, None, false) if phase.is_none() => {}
            (true, Some("transfer" | "reopen"), true) => {}
            _ => {
                return Err(
                    "G05 phase, settings directory and character must be supplied together".into(),
                );
            }
        }
        if phase.as_deref().and_then(std::ffi::OsStr::to_str) != required_phase {
            return Err("G05 live test requires its exact admission phase".into());
        }
        let root = configured.as_deref().map_or(fixture.path(), Path::new);
        let character = if configured.is_some() {
            let encoded = std::env::var("OTERYN_G05_CHARACTER")?;
            let mut bytes = [0; 16];
            assert!(encoded.len() == 32 && encoded.is_ascii());
            for (index, byte) in bytes.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&encoded[index * 2..index * 2 + 2], 16)?;
            }
            bytes
        } else {
            [3; 16]
        };
        let path = root.join("preferences.json");
        let export = root.join("export.json");
        let active = PreferenceStore::character_path(&path, character);
        let live = if configured.is_some() {
            let bootstrap = crate::ClientBootstrap::new()?.with_shared_frontend();
            let address = std::env::var("OTERYN_G05_ADDRESS")?.parse()?;
            let certificate = std::env::var_os("NODE_BOOT_GAMEPLAY_CERT")
                .ok_or("missing live desktop trust root")?;
            let material = std::env::var("OTERYN_G05_ADMISSION_MATERIAL")?;
            let admitted =
                bootstrap
                    .runtime
                    .block_on(crate::native_entry::admit_qualification(
                        address,
                        Path::new(&certificate),
                        character,
                        material.as_bytes(),
                        &path,
                        std::env::var("OTERYN_G05_WORLD")?,
                        std::env::var("OTERYN_G05_CHANNEL")?,
                    ))??;
            let snapshot = admitted.qualification_join();
            // The desktop consumes a Global z coordinate. The server map
            // stores the same town tile on signed floor -7.
            assert_eq!(
                (snapshot.0.x, snapshot.0.y, snapshot.0.floor),
                (32369, 32238, 7)
            );
            let (view, link) = bootstrap.start_play(admitted)?;
            Some((bootstrap, view, link, snapshot.1))
        } else {
            None
        };
        let mut app = super::super::tests::app(Page::Basic, Some(path.clone()))?;
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            bevy::window::WindowPlugin::default(),
            bevy::input::InputPlugin,
            bevy::input_focus::InputDispatchPlugin,
            bevy::text::TextPlugin,
            bevy::ui_widgets::TextInputPlugin,
            bevy::ui_widgets::ButtonPlugin,
            source::GlobalUiPlugin,
        ))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .init_resource::<UiScale>()
        .init_resource::<bevy::text::RemSize>()
        .init_resource::<bevy::picking::events::PointerState>()
        .add_message::<bevy::picking::events::PointerRelease>()
        .add_systems(Startup, crate::bevy_shell::ui::setup)
        .add_systems(PostUpdate, bevy::ui::widget::update_editable_text_styles);
        app.init_resource::<crate::bevy_shell::game_ui::viewport::WorldViewport>();
        crate::bevy_shell::install_owner_poll(&mut app);
        super::super::install(&mut app);
        let live = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let live = if let Some((bootstrap, view, link, session)) = live {
                assert!(owner.install_play(view, link));
                assert_eq!(owner.settings.character_scope(), Some(character));
                Some((bootstrap, session))
            } else {
                install_character(&mut owner, character, root)?;
                None
            };
            owner.settings.use_background_preferences();
            owner.open_graphics();
            live
        };
        if required_phase == Some("reopen") {
            let (_bootstrap, session) = live.ok_or("G05 replay requires live admission")?;
            let origin = std::env::var("OTERYN_G05_CAPTURE_ORIGIN")?;
            let (source_session, fingerprints) = origin
                .split_once(':')
                .ok_or("G05 replay is missing capture provenance")?;
            assert_ne!(source_session, session);
            let export_digest = fingerprint(&export)?;
            let active_digest = fingerprint(&active)?;
            assert_eq!(fingerprints, format!("{export_digest}:{active_digest}"));
            let expected = PreferenceStore::read_transfer(&active)?;
            assert_eq!(expected.audio_device, "Desk");
            assert_eq!(expected.audio.master_volume, 81);
            assert_bar(&expected, &format!("Desk {source_session}"), 20, true);
            holds_live(&app, &expected);
            app.update();
            install_options_test_font(&mut app);
            press_built(&mut app, "options.page.Misc")?;
            enter_path(&mut app, &export)?;
            press_built(&mut app, "misc.transfer.import")?;
            finish_transfer(&mut app)?;
            assert_feedback(&mut app, "Applied and saved")?;
            let imported = PreferenceStore::read_transfer(&active)?;
            assert_eq!(imported.audio_device, "Headset");
            assert_eq!(imported.audio.master_volume, 37);
            assert_bar(&imported, &format!("Headset {source_session}"), 9, false);
            assert_eq!(imported, PreferenceStore::read_transfer(&export)?);
            assert_eq!(
                PreferenceStore::read_transfer(&active.with_extension("backup.json"))?,
                expected
            );
            holds_live(&app, &imported);
            assert_eq!(fingerprint(&export)?, export_digest);
            return record_live_logout(&mut app, root, "reopen", &session, fingerprints);
        }
        app.update();
        install_options_test_font(&mut app);
        let bar_text = |device: &str| {
            live.as_ref().map_or_else(
                || device.to_owned(),
                |(_, session)| format!("{device} {session}"),
            )
        };
        save_device(&mut app, "Headset", 37, &bar_text("Headset"))?;
        wait_for_write(&mut app, |owner| owner.settings.preference_save_pending())?;
        let exported = PreferenceStore::read_transfer(&active)?;
        assert_eq!(exported.audio_device, "Headset");
        assert_eq!(exported.audio.master_volume, 37);
        assert_bar(&exported, &bar_text("Headset"), 9, false);
        {
            use oteryn_input_actions::{
                ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
            };
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.cancel();
            let mut adapter = oteryn_input_platform::InputPlatformAdapter::default();
            let _ = adapter.process_window_event(&winit::event::WindowEvent::Focused(true))?;
            crate::bevy_shell::input::route_window_keyboard(
                &mut owner,
                &adapter,
                NormalizedInputEvent::Key {
                    code: KeyCode::new(14)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                },
                false,
                None,
            );
        }
        app.update();
        install_options_test_font(&mut app);

        assert_eq!(app.world().resource::<OptionsState>().page, Page::Controls);
        press_built(&mut app, "options.page.Misc")?;

        assert_eq!(app.world().resource::<OptionsState>().page, Page::Misc);
        enter_text(&mut app, "")?;
        press_built(&mut app, "misc.transfer.export")?;
        assert_feedback(&mut app, "Enter a file path")?;
        assert!(!export.exists());

        enter_path(&mut app, &export)?;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.edit_preferences(|draft| draft.audio_device = "Unsaved draft".into());
        }
        press_built(&mut app, "misc.transfer.export")?;
        assert_feedback(&mut app, "Options exported")?;
        assert_eq!(PreferenceStore::read_transfer(&export)?, exported);
        assert_eq!(device(&app)?, ("Unsaved draft".into(), "Headset".into()));

        let export_bytes = std::fs::read(&export)?;
        let export_digest = fingerprint(&export)?;
        let saved_bytes = std::fs::read(&active)?;
        enter_path(&mut app, &export)?;
        press_built(&mut app, "misc.transfer.export")?;
        let error = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&export)
            .err()
            .ok_or("existing export was unexpectedly absent")?;
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_feedback(&mut app, &error.to_string())?;
        assert_eq!(std::fs::read(&export)?, export_bytes);
        assert_eq!(std::fs::read(&active)?, saved_bytes);
        assert_eq!(device(&app)?, ("Unsaved draft".into(), "Headset".into()));

        save_device(&mut app, "Speakers", 62, &bar_text("Speakers"))?;
        wait_for_write(&mut app, |owner| owner.settings.preference_save_pending())?;
        let reset_backup = PreferenceStore::read_transfer(&active)?;
        assert_ne!(reset_backup, exported);
        let expected_defaults = ReferencePreferences::default();
        press_built(&mut app, "misc.transfer.defaults")?;
        finish_transfer(&mut app)?;
        assert_feedback(&mut app, "Applied and saved")?;
        holds_live(&app, &expected_defaults);
        assert_eq!(PreferenceStore::read_transfer(&active)?, expected_defaults);
        let backup = active.with_extension("backup.json");
        assert_eq!(PreferenceStore::read_transfer(&backup)?, reset_backup);

        // Use a non-default pre-import state whose backup differs from the export.
        press_built(&mut app, "misc.transfer.restore")?;
        finish_transfer(&mut app)?;
        assert_feedback(&mut app, "Applied and saved")?;
        assert_eq!(PreferenceStore::read_transfer(&active)?, reset_backup);
        holds_live(&app, &reset_backup);
        save_device(&mut app, "Desk", 81, &bar_text("Desk"))?;
        wait_for_write(&mut app, |owner| owner.settings.preference_save_pending())?;
        let overwritten = PreferenceStore::read_transfer(&active)?;
        assert_eq!(overwritten.audio_device, "Desk");
        assert_eq!(overwritten.audio.master_volume, 81);
        assert_ne!(overwritten, exported);
        assert_bar(&overwritten, &bar_text("Desk"), 20, true);
        assert_ne!(PreferenceStore::read_transfer(&backup)?, exported);
        let corrupt = root.join("corrupt.json");
        let invalid = b"{";
        std::fs::write(&corrupt, invalid)?;
        println!(
            "FIXTURE G05 corrupt-import path={} bytes=1",
            corrupt.display()
        );
        let active_before = std::fs::read(&active)?;
        let backup_before = std::fs::read(&backup)?;
        enter_path(&mut app, &corrupt)?;
        press_built(&mut app, "misc.transfer.import")?;
        finish_transfer(&mut app)?;
        let decode_error = PreferenceStore::read_transfer(&corrupt)
            .err()
            .ok_or("invalid preferences were decoded")?;
        assert_eq!(decode_error.kind(), std::io::ErrorKind::InvalidData);
        assert_feedback(
            &mut app,
            &format!("Settings transfer failed: {decode_error}"),
        )?;
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(owner.settings.preferences, overwritten);
        assert_eq!(owner.preferences_draft(), Some(&overwritten));
        assert_eq!(std::fs::read(&active)?, active_before);
        assert_eq!(std::fs::read(&backup)?, backup_before);
        assert_eq!(std::fs::read(&corrupt)?, invalid);
        enter_path(&mut app, &export)?;
        press_built(&mut app, "misc.transfer.import")?;
        finish_transfer(&mut app)?;
        assert_feedback(&mut app, "Applied and saved")?;
        assert_eq!(PreferenceStore::read_transfer(&active)?, exported);
        assert_eq!(PreferenceStore::read_transfer(&backup)?, overwritten);
        holds_live(&app, &exported);

        press_built(&mut app, "misc.transfer.restore")?;
        finish_transfer(&mut app)?;
        assert_feedback(&mut app, "Applied and saved")?;
        assert_eq!(PreferenceStore::read_transfer(&active)?, overwritten);
        holds_live(&app, &overwritten);
        if let Some((_bootstrap, session)) = live {
            assert_eq!(fingerprint(&export)?, export_digest);
            let fingerprints = format!("{export_digest}:{}", fingerprint(&active)?);
            return record_live_logout(&mut app, root, "transfer", &session, &fingerprints);
        }
        drop(app);
        let mut reopened = HostOwner::new(Some(path))?;
        reopened.settings.select_character(Some(character));
        assert_eq!(reopened.settings.preferences, overwritten);
        Ok(())
    }

    fn install_options_test_font(app: &mut App) {
        let font = Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/assets/FiraMono-subset.ttf"
            ))
            .to_vec(),
        );
        let font = app.world_mut().resource_mut::<Assets<Font>>().add(font);
        app.world_mut().resource_mut::<Skins>().font = font;
    }

    fn holds_live(app: &App, expected: &ReferencePreferences) {
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            &owner.settings.preferences, expected,
            "effective preferences"
        );
        assert_eq!(owner.preferences_draft(), Some(expected), "live draft");
    }

    fn assert_bar(preferences: &ReferencePreferences, text: &str, count: u8, locked: bool) {
        assert_eq!(preferences.bar_layout.rows[0].count, count);
        assert_eq!(preferences.bar_layout.rows[0].locked, locked);
        assert_eq!(preferences.bar_actions.0.len(), 1);
        assert_eq!(
            preferences.bar_actions.0.get(&0),
            Some(&crate::play::BarAction::Text {
                text: text.into(),
                send_automatically: false,
            })
        );
    }

    fn fingerprint(path: &Path) -> Result<String, std::io::Error> {
        use sha2::{Digest, Sha256};
        Ok(Sha256::digest(std::fs::read(path)?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    fn record_live_logout(
        app: &mut App,
        root: &Path,
        phase: &str,
        session: &str,
        fingerprints: &str,
    ) -> TestResult {
        use std::io::Write;
        {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .ok_or("G05 desktop session ended before logout")?
                .link
                .request_logout();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            app.update();
            let owner = app.world().non_send::<HostOwner>();
            if owner.play.is_none() {
                assert!(
                    owner.status.starts_with("Offline — Logged out."),
                    "{}",
                    owner.status
                );
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err("G05 desktop logout did not finish".into());
            }
            std::thread::yield_now();
        }
        let character = std::env::var("OTERYN_G05_CHARACTER")?;
        let mut marker = std::fs::File::create_new(root.join(format!("verified-{phase}")))?;
        writeln!(marker, "{phase}:{character}:{session}:{fingerprints}")?;
        Ok(())
    }

    fn enter_path(app: &mut App, path: &Path) -> TestResult {
        enter_text(app, path.to_str().ok_or("transfer path")?)
    }

    fn enter_text(app: &mut App, text: &str) -> TestResult {
        use bevy::input::keyboard::{Key, KeyboardInput};
        let world = app.world_mut();
        let field = world
            .query_filtered::<Entity, With<PathField>>()
            .single(world)?;
        world
            .resource_mut::<InputFocus>()
            .set(field, bevy::input_focus::FocusCause::Navigated);
        let (modifier, modifier_code) = if cfg!(target_os = "macos") {
            (Key::Super, KeyCode::SuperLeft)
        } else {
            (Key::Control, KeyCode::ControlLeft)
        };
        let send_key = |app: &mut App, key_code, logical_key, state, text| {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key,
                state,
                text,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
            app.update();
        };
        use bevy::input::ButtonState::{Pressed, Released};
        send_key(app, modifier_code, modifier.clone(), Pressed, None);
        send_key(
            app,
            KeyCode::KeyA,
            Key::Character("a".into()),
            Pressed,
            Some("a".into()),
        );
        send_key(app, modifier_code, modifier, Released, None);
        send_key(app, KeyCode::Backspace, Key::Backspace, Pressed, None);
        if !text.is_empty() {
            send_key(
                app,
                KeyCode::KeyA,
                Key::Character(text.into()),
                Pressed,
                Some(text.into()),
            );
        }
        assert_eq!(
            app.world()
                .get::<EditableText>(field)
                .ok_or("path field")?
                .value()
                .to_string(),
            text
        );
        Ok(())
    }

    fn install_character(owner: &mut HostOwner, character: [u8; 16], root: &Path) -> TestResult {
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
        view.set_preference_character(character);
        view.bind_test_minimap(root.join("maps"));
        let (link, _, _) = play_channel();
        assert!(owner.install_play(view, link));
        assert_eq!(owner.settings.character_scope(), Some(character));
        Ok(())
    }

    fn save_device(app: &mut App, device: &str, volume: u8, text: &str) -> TestResult {
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.edit_preferences(|draft| {
                draft.audio_device = device.into();
                draft.audio.master_volume = volume;
                draft.bar_layout.rows[0].locked = volume >= 80;
                draft.bar_layout.rows[0].count = volume / 4;
                draft.bar_actions.0.insert(
                    0,
                    crate::play::BarAction::Text {
                        text: text.to_owned(),
                        send_automatically: false,
                    },
                );
            });
        }
        println!("FIXTURE G05 preference-draft device={device} volume={volume} bar_text={text:?}");
        press_built(app, "options.apply")
    }
}
