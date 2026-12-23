use super::HostOwner;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn turning_remember_device_off_forgets_the_device_and_logs_the_character_out() -> TestResult {
    use std::sync::Arc;
    let temp = tempfile::tempdir()?;
    let mut host = HostOwner::new(Some(temp.path().join("preferences.json")))?;
    let config =
        super::Reentry::device_test_config(temp.path().join("device"), "https://localhost:1")?;
    let device = Arc::clone(&config.device_sessions);
    // Holding the device session keeps a scheduled revocation task (and its owner) alive.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let held_session = runtime.block_on(device.hold_session_for_reentry_test());
    assert!(host.entry.as_mut().ok_or("entry")?.configure(config));
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.set_preference_character([7; 16]);
    let (link, mut commands, _events) = crate::play::play_channel();
    assert!(host.install_play(view, link));
    let mut preferences = host.settings.preferences.clone();
    preferences.miscellaneous.remember_device = true;
    host.settings.apply(preferences);
    let owners = Arc::strong_count(&device);
    host.open_graphics();
    host.edit_preferences(|preferences| preferences.miscellaneous.remember_device = false);
    host.apply(true);
    host.finish_forget_intent();
    assert!(!host.settings.preferences.miscellaneous.remember_device);
    assert_eq!(
        Arc::strong_count(&device),
        owners + 1,
        "turning remember-device off must schedule the device revocation"
    );
    let play = host.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|end| format!("unexpected end {end:?}"))?;
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, crate::combat_input::PlayCommand::Logout))
    );
    drop(held_session);
    host.close();
    Ok(())
}

/// The opt-out is written while the character leaves: its other edits stay in its own file.
#[test]
fn an_opt_out_that_outlives_its_character_changes_only_the_session_options() -> TestResult {
    let temp = tempfile::tempdir()?;
    let mut host = HostOwner::new(Some(temp.path().join("preferences.json")))?;
    let config =
        super::Reentry::device_test_config(temp.path().join("device"), "https://localhost:1")?;
    assert!(host.entry.as_mut().ok_or("entry")?.configure(config));
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.set_preference_character([7; 16]);
    let (link, _commands, _events) = crate::play::play_channel();
    assert!(host.install_play(view, link));
    host.settings.preferences.miscellaneous.remember_device = true;
    host.open_graphics();
    host.edit_preferences(|preferences| {
        preferences.miscellaneous.remember_device = false;
        preferences.graphics.fullscreen = !preferences.graphics.fullscreen;
    });
    host.apply(true);
    assert!(host.forget_intent.is_some());
    host.leave("The session ended.");
    let fullscreen = host.settings.preferences.graphics.fullscreen;
    host.finish_forget_intent();
    assert_eq!(host.settings.preferences.graphics.fullscreen, fullscreen);
    assert!(!host.settings.preferences.miscellaneous.remember_device);
    host.close();
    Ok(())
}
