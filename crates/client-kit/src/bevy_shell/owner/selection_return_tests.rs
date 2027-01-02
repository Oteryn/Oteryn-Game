use super::*;

#[test]
fn confirmed_logout_restarts_admission_but_disconnect_does_not()
-> Result<(), Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.finish_play(PlayEnd::Ended(
        oteryn_platform_client::native_login::PublicClass::SessionUnavailable,
    ));
    assert_eq!(owner.phase, Phase::Offline);
    owner.finish_play(PlayEnd::LoggedOut);
    assert_eq!(owner.phase, Phase::Entering);
    assert!(owner.entry.as_ref().is_some_and(Reentry::is_entering));
    // A sign-in that waits for the browser has its window, not an empty screen.
    assert!(owner.login_dialog_visible());
    owner.close();
    Ok(())
}

#[test]
fn logout_reaches_the_picker_even_when_quick_login_has_a_valid_selection()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        use crate::character_selection::SelectionAction;
        use crate::native_entry::test_support::{Stack, channel_node::CHANNEL_B};
        use std::sync::Arc;

        let run = || -> Result<(), Box<dyn std::error::Error>> {
            let stack = Stack::start_two_channels()?;
            let folder = tempfile::tempdir()?;
            let mut config = stack.config();
            config.channel_ref = CHANNEL_B.into();
            let preferences = folder.path().join("preferences.json");
            crate::play::MiscellaneousPreferences {
                stay_logged_in: true,
                quick_login: true,
                ..Default::default()
            }.save(&preferences.with_extension("session-options.json"))?;
            config.preference_path = Some(preferences);
            config.device_sessions = Arc::new(crate::device_login::DeviceLogin::test_fixture(
                folder.path().to_path_buf(),
            ));
            std::fs::write(folder.path().join("last-character.json"), serde_json::to_vec(
                &serde_json::json!({ "character": &config.character_id, "channel": CHANNEL_B }),
            )?)?;
            let (calls, observed) = std::sync::mpsc::channel();
            let character = config.character_id.clone();
            config.select_character = Arc::new(move |rows, _, _| {
                let available = rows.iter().any(|row| {
                    row.available && row.character.character_id == character
                        && row.channels.iter().any(|channel| channel.id == CHANNEL_B)
                });
                let _ = calls.send(available);
                SelectionAction::Cancel
            });
            let mut owner = HostOwner::new(None)?;
            assert!(owner.entry.as_mut().ok_or("entry")?.configure(config));
            owner.finish_play(PlayEnd::LoggedOut);
            assert_eq!(owner.phase, Phase::Entering);
            assert!(observed.recv_timeout(std::time::Duration::from_secs(10))?);
            owner.close();
            stack.finish();
            Ok(())
        };
        run().map_err(|error| error.to_string())
    })?.join().map_err(|_| "logout picker scenario panicked")?.map_err(Into::into)
}

#[test]
fn a_failed_quick_entry_shows_the_chooser_on_the_next_request()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            use crate::native_entry::test_support::{Stack, channel_node::CHANNEL_B};
            use std::sync::Arc;
            use std::sync::atomic::{AtomicUsize, Ordering};

            let run = || -> Result<(), Box<dyn std::error::Error>> {
                let stack = Stack::start_two_channels()?;
                let folder = tempfile::tempdir()?;
                let mut config = stack.config();
                let preferences = folder.path().join("preferences.json");
                crate::play::MiscellaneousPreferences {
                    stay_logged_in: true,
                    quick_login: true,
                    ..Default::default()
                }
                .save(&preferences.with_extension("session-options.json"))?;
                config.preference_path = Some(preferences);
                config.session_options = None;
                config.device_sessions = Arc::new(crate::device_login::DeviceLogin::test_fixture(
                    folder.path().to_path_buf(),
                ));
                // A preselected character would ask for the picker by itself.
                let character = std::mem::take(&mut config.character_id);
                std::fs::write(
                    folder.path().join("last-character.json"),
                    serde_json::to_vec(&serde_json::json!({
                        "character": character,
                        "world": &config.world_ref,
                        "channel": CHANNEL_B,
                    }))?,
                )?;
                // The sign-in fails after the saved World and Channel are restored.
                config.open_browser = Arc::new(|_| false);
                let topologies = Arc::new(AtomicUsize::new(0));
                let shown = topologies.clone();
                config.select_topology = Some(Arc::new(move |_, _, _, _| {
                    shown.fetch_add(1, Ordering::SeqCst);
                    None
                }));
                let mut owner = HostOwner::new(None)?;
                let entry = owner.entry.as_mut().ok_or("entry")?;
                assert!(entry.configure(config));
                for chooser_shown in [0, 1] {
                    assert!(entry.request());
                    let started = std::time::Instant::now();
                    let result = loop {
                        if let Some(result) = entry.poll() {
                            break result;
                        }
                        assert!(started.elapsed() < std::time::Duration::from_secs(10));
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    };
                    assert!(result.is_err());
                    assert_eq!(topologies.load(Ordering::SeqCst), chooser_shown);
                }
                owner.close();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "failed quick entry scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn an_admission_names_the_directory_worlds() -> crate::account_services::test_server::TestResult {
    crate::account_services::test_server::test_thread(|| {
        use crate::native_entry::test_support::Stack;

        let stack = Stack::start_two_channels()?;
        let folder = tempfile::tempdir()?;
        let mut config = stack.config();
        config.device_sessions = std::sync::Arc::new(
            crate::device_login::DeviceLogin::test_fixture(folder.path().to_owned()),
        );
        let world = config.world_ref.clone();
        let mut owner = HostOwner::new(None)?;
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.configure(config));
        assert!(entry.request());
        entry.wait_for_ready_admission()?;
        owner.phase = Phase::Entering;
        // No picker named any World: the character was chosen without it.
        assert!(owner.selection.known_worlds().is_empty());
        owner.poll([800, 600]);
        assert!(owner.play.is_some());
        assert!(
            owner
                .selection
                .known_worlds()
                .iter()
                .any(|(id, _)| *id == world)
        );
        owner.close();
        stack.finish();
        Ok(())
    })
}
