//! A diagnostic recording over a whole sign-in, started and stopped with the mouse. The player
//! sends this file to others, so it holds nothing of the account or of the servers.
use super::*;
use crate::bevy_shell::click_harness::options_page::named;

fn console(client: &mut Client) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(KeyCode::ControlLeft, Key::Control, state)?;
        if state == ButtonState::Pressed {
            client.key(KeyCode::AltLeft, Key::Alt, state)?;
        }
        client.key(KeyCode::KeyD, Key::Character("d".into()), state)?;
        if state == ButtonState::Released {
            client.key(KeyCode::AltLeft, Key::Alt, state)?;
        }
    }
    client.wait("the diagnostic console", |app| {
        named(app, "diagnostics.console").is_some()
    })
}

/// The finished recordings in the report folder.
fn recordings(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|file| file.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "zip")
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("record-"))
        })
        .collect()
}

/// Every file in the archive with its text.
fn unpacked(path: &Path) -> TestResult<Vec<(String, String)>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        let name = file.name()?.into_owned();
        files.push((name, std::io::read_to_string(file)?));
    }
    Ok(files)
}

#[test]
fn a_recording_of_a_sign_in_holds_its_events_and_nothing_of_the_account() -> TestResult {
    with_player_system(
        |root, client| {
            client.env("XDG_CONFIG_HOME", root);
            Ok(())
        },
        |root| {
            let stack = Stack::start_training()?;
            let saved = settings(&stack, &stack);
            let reports = root.join("Oteryn/reports");
            let mut client = login_screen(root, &saved)?;
            client.reach("Login", |app| {
                control(app, |control| matches!(control, LoginControl::Submit))
            })?;

            console(&mut client)?;
            client.click("Nagraj", |app| button_captioned(app, "Nagraj"))?;
            client.shown("the running recording", |app| {
                button_captioned(app, "REC / Stop")
            })?;
            client.click("X", |app| button_captioned(app, "X"))?;
            client.wait("the closed console", |app| {
                named(app, "diagnostics.console").is_none()
            })?;
            assert_eq!(recordings(&reports), Vec::<PathBuf>::new());

            click_login(&mut client)?;
            let page = sign_in_page(&mut client, root)?;
            assert!((stack.config().open_browser)(&page));
            wait_playing(&mut client)?;
            client.click("REC / Stop", |app| button_captioned(app, "REC / Stop"))?;
            client.wait("the finished recording", |_| {
                recordings(&reports).len() == 1
            })?;
            client.wait("the badge gone", |app| {
                named(app, "diagnostics.recording").is_none()
            })?;

            // The folder button opens the place of the file.
            console(&mut client)?;
            client.click("Raporty", |app| button_captioned(app, "Raporty"))?;
            let opened = root.join("page");
            client.wait("the report folder in the file browser", |_| opened.exists())?;
            assert_eq!(
                std::fs::read_to_string(&opened)?,
                reports.display().to_string()
            );

            let recorded = recordings(&reports);
            let files = unpacked(recorded.first().ok_or("no recording")?)?;
            let events = files
                .iter()
                .find_map(|(name, text)| (name == "events.jsonl").then_some(text))
                .ok_or("no events")?;
            for wanted in [r#""type":"start""#, r#""to":"playing""#, r#""type":"stop""#] {
                assert!(events.contains(wanted), "{wanted} in {events}");
            }
            let config = stack.config();
            let folder = root.display().to_string();
            let host = |url: &str| -> TestResult<String> {
                let (_, address) = url.split_once("://").ok_or("no scheme")?;
                Ok(address.trim_end_matches('/').to_owned())
            };
            let secrets = [
                CHARACTER.to_owned(),
                CHARACTER.replace('-', ""),
                config.oauth_client_id.clone(),
                "access-1".to_owned(),
                "127.0.0.1".to_owned(),
                "localhost".to_owned(),
                host(&config.platform_url)?,
                host(&config.gateway_url)?,
                folder,
            ];
            for (name, text) in &files {
                for secret in &secrets {
                    assert!(!secret.is_empty());
                    assert!(!text.contains(secret.as_str()), "{secret} in {name}");
                }
                // The name of the character in the account.
                assert!(
                    !text
                        .split(|letter: char| !letter.is_alphanumeric())
                        .any(|word| word == "Bo"),
                    "the character name in {name}"
                );
            }
            client.app.world_mut().non_send_mut::<HostOwner>().close();
            stack.finish();
            Ok(())
        },
    )
}
