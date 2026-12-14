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
