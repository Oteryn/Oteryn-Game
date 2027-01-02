//! The player signs in with the mouse and the keyboard against a local Platform, Gateway and
//! TLS game server. Each test runs itself again with a browser that only records the page asked for.
use super::super::{AlertText, LoginControl, LoginField};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
        owner::{HostOwner, Phase},
        selection::PickerControl,
    },
    native_entry::test_support::Stack,
    native_login::LoginSettings,
};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput, NativeKeyCode},
    },
    prelude::*,
    text::EditableText,
    window::PrimaryWindow,
};
use std::{
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

mod batch18_music;
mod batch27_cancel;
mod batch27_launcher;
mod batch30_list_buttons;
mod batch30_training;
mod batch30_window;
mod batch31_premium;
mod batch31_survey;
mod batch32_links;
mod batch34_diagnostics;
mod batch34_entry;
mod batch35_picker_help;
mod stay_signed_in;

/// The folder of the recorded browser page, set only in the second run.
const ROOT: &str = "OTERYN_PLAYER_SIGN_IN_TEST";
const BROWSER: &str = "#!/bin/sh
printf %s \"$1\" > \"$OTERYN_PLAYER_SIGN_IN_TEST/opening\"
mv \"$OTERYN_PLAYER_SIGN_IN_TEST/opening\" \"$OTERYN_PLAYER_SIGN_IN_TEST/page\"
";
/// Bo, the second character of the account.
const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8060";
/// Sign-in reads the whole asset catalogue, so it may take longer than a click.
const DEADLINE: Duration = Duration::from_secs(60);

fn with_recorded_browser(test: fn(&Path) -> TestResult) -> TestResult {
    with_player_system(|_, _| Ok(()), test)
}

/// Puts a program of the player's system into the folder where the client looks for programs.
fn install(root: &Path, program: &str, script: &str) -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let path = root.join(program);
    std::fs::write(&path, script)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// Runs the test with the recorded browser and with what `prepare` adds to the player's system.
fn with_player_system(
    prepare: fn(&Path, &mut Command) -> TestResult,
    test: fn(&Path) -> TestResult,
) -> TestResult {
    if let Some(root) = std::env::var_os(ROOT) {
        return scenario(move || test(&PathBuf::from(root)));
    }
    let root = tempfile::tempdir()?;
    install(root.path(), "xdg-open", BROWSER)?;
    let name = std::thread::current().name().ok_or("test name")?.to_owned();
    let mut client = Command::new(std::env::current_exe()?);
    client
        .args(["--exact", &name, "--nocapture"])
        .env(ROOT, root.path())
        .env("PATH", format!("{}:/usr/bin:/bin", root.path().display()))
        .env(
            crate::map::ASSET_DIR_ENV,
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .env_remove("OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED");
    prepare(root.path(), &mut client)?;
    let output = client.output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "the sign-in run ended with {}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .into())
    }
}

/// The login screen after a logout, with the saved connection settings.
fn login_screen(root: &Path, settings: &LoginSettings) -> TestResult<Client> {
    let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
    show_login(&mut client, root, settings)?;
    Ok(client)
}

/// As `login_screen`, with the bars above and below the page.
fn entry_screen(root: &Path, settings: &LoginSettings) -> TestResult<Client> {
    let mut client = Client::with_entry_bars(SIZES[0], |_, _| Ok(()))?;
    show_login(&mut client, root, settings)?;
    Ok(client)
}

/// Leaves the game for the login screen, with the saved connection settings.
fn show_login(client: &mut Client, root: &Path, settings: &LoginSettings) -> TestResult {
    let path = root.join("login.json");
    settings.save(&path)?;
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    owner.leave("logged out");
    owner.configure_login(Some(path), |_| None);
    owner.request_login();
    Ok(())
}

/// The settings saved for `platform`, with the game server's certificate from `game`.
fn settings(platform: &Stack, game: &Stack) -> LoginSettings {
    let config = platform.config();
    LoginSettings {
        platform_url: config.platform_url.clone(),
        gateway_url: config.gateway_url.clone(),
        oauth_client_id: config.oauth_client_id.clone(),
        world_ref: config.world_ref.clone(),
        character_id: CHARACTER.into(),
        dev_root: game.config().dev_root.to_string_lossy().into_owned(),
    }
}

fn control(app: &mut App, wanted: fn(&LoginControl) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &LoginControl)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(control).then_some(entity))
}

fn click_login(client: &mut Client) -> TestResult {
    client.click("Login", |app| {
        control(app, |control| matches!(control, LoginControl::Submit))
    })
}

fn gateway_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &LoginField)>()
        .iter(world)
        .find_map(|(entity, field)| (field.id() == "login.gateway_url").then_some(entity))
}

fn press(client: &mut Client, key: &Key, text: Option<&str>) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        let world = client.app.world_mut();
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?;
        world.write_message(KeyboardInput {
            key_code: KeyCode::Unidentified(NativeKeyCode::Unidentified),
            logical_key: key.clone(),
            state,
            text: text
                .filter(|_| state == ButtonState::Pressed)
                .map(Into::into),
            repeat: false,
            window,
        });
        client.app.update();
    }
    Ok(())
}

/// Accepts the World and Channel choice when it is open.
fn choose_topology(client: &mut Client) -> TestResult {
    let owner = client.app.world().non_send::<HostOwner>();
    if owner.selection.topology_pending().is_none() {
        return Ok(());
    }
    client.click("the World and Channel choice", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &PickerControl)>()
            .iter(world)
            .find_map(|(entity, control)| (control.id == "selection.next").then_some(entity))
    })
}

/// Plays the World and Channel choice until the browser is asked for the sign-in page.
fn sign_in_page(client: &mut Client, root: &Path) -> TestResult<String> {
    let page = root.join("page");
    let end = Instant::now() + DEADLINE;
    loop {
        client.app.update();
        if let Ok(url) = std::fs::read_to_string(&page) {
            std::fs::remove_file(&page)?;
            return Ok(url);
        }
        let owner = client.app.world().non_send::<HostOwner>();
        if Instant::now() >= end {
            return Err(format!("no sign-in page: {}", owner.login.form.message()).into());
        }
        choose_topology(client)?;
        std::thread::yield_now();
    }
}

fn wait_playing(client: &mut Client) -> TestResult {
    let end = Instant::now() + DEADLINE;
    loop {
        client.app.update();
        let owner = client.app.world().non_send::<HostOwner>();
        if owner.phase == Phase::Playing {
            return Ok(());
        }
        if Instant::now() >= end {
            return Err(format!("not in the game: {}", owner.status).into());
        }
        std::thread::yield_now();
    }
}

fn count(stack: &Stack, request: &str) -> usize {
    stack
        .requests()
        .iter()
        .filter(|line| line.starts_with(request))
        .count()
}

const TICKET: &str = "POST /api/v1/game-auth/tickets ";
const ADMISSION: &str = "POST /v1/login ";

#[test]
fn typed_gateway_admits_the_player_after_login_is_clicked() -> TestResult {
    with_recorded_browser(|root| {
        let platform = Stack::start_training()?;
        let gateway = Stack::start_training()?;
        // The saved Gateway is the Platform's own server; the player corrects it.
        let saved = settings(&platform, &gateway);
        let typed = gateway.config().gateway_url;
        let mut client = login_screen(root, &saved)?;
        client.click("the help button", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Name)>()
                .iter(world)
                .find_map(|(entity, name)| {
                    (name.as_str() == "login.toggle_top_bar").then_some(entity)
                })
        })?;
        for caption in [
            "O kliencie",
            "Pomoc techniczna i konto",
            "Ustawienia połączenia",
        ] {
            client.click(caption, |app| button_captioned(app, caption))?;
        }
        client.click("the Gateway field", gateway_field)?;
        press(&mut client, &Key::End, None)?;
        for _ in saved.gateway_url.chars() {
            press(&mut client, &Key::Backspace, None)?;
        }
        for character in typed.chars() {
            let text = character.to_string();
            press(
                &mut client,
                &Key::Character(text.as_str().into()),
                Some(&text),
            )?;
        }
        client.wait("the typed Gateway", |app| {
            gateway_field(app)
                .and_then(|field| app.world().get::<EditableText>(field))
                .is_some_and(|text| text.value() == typed.as_str())
        })?;
        client.click("Wróć", |app| button_captioned(app, "Wróć"))?;
        click_login(&mut client)?;

        let page = sign_in_page(&mut client, root)?;
        assert!(page.starts_with(&saved.platform_url), "{page}");
        assert!((platform.config().open_browser)(&page));
        wait_playing(&mut client)?;
        assert_eq!((count(&platform, TICKET), count(&gateway, TICKET)), (1, 0));
        assert_eq!(
            (count(&platform, ADMISSION), count(&gateway, ADMISSION)),
            (0, 1)
        );
        let requests = gateway.requests();
        let admission = requests
            .iter()
            .find(|line| line.starts_with(ADMISSION))
            .ok_or("no admission")?;
        assert!(admission.contains(CHARACTER), "{admission}");
        assert!(
            admission.contains(&gateway.config().channel_ref),
            "{admission}"
        );
        assert_eq!(gateway.admissions.load(Ordering::SeqCst), 1);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        platform.finish();
        gateway.finish();
        Ok(())
    })
}

/// The answer of the sign-in page when the player's account is refused.
fn refuse_sign_in(page: &str) -> TestResult {
    answer_sign_in(page, "error=access_denied")
}

/// The browser returns from the sign-in page to the client with this answer.
fn answer_sign_in(page: &str, answer: &str) -> TestResult {
    let value = |name: &str| {
        page.split(['?', '&'])
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.replace("%3A", ":").replace("%2F", "/"))
    };
    let redirect = value("redirect_uri").ok_or("no redirect address")?;
    let state = value("state").ok_or("no state")?;
    let host = redirect
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix("/callback"))
        .ok_or("the redirect address is not local")?;
    let mut stream = std::net::TcpStream::connect(host)?;
    write!(
        stream,
        "GET /callback?{answer}&state={state} HTTP/1.1\r\nhost: {host}\r\n\r\n"
    )?;
    // The page the browser shows is not under test.
    let _ = stream.read_to_end(&mut Vec::new());
    Ok(())
}

#[test]
fn refused_sign_in_shows_the_reason_and_the_next_login_works() -> TestResult {
    with_recorded_browser(|root| {
        const REASON: &str = "Browser sign-in failed or expired. Check the OAuth client ID and \
             complete a fresh browser sign-in within five minutes.";
        let stack = Stack::start_training()?;
        let mut client = login_screen(root, &settings(&stack, &stack))?;
        click_login(&mut client)?;
        let refused = sign_in_page(&mut client, root)?;
        refuse_sign_in(&refused)?;
        client.shown("the reason of the refusal", |app| {
            let world = app.world_mut();
            world
                .query_filtered::<(Entity, &Text), With<AlertText>>()
                .iter(world)
                .find_map(|(entity, text)| text.0.contains(REASON).then_some(entity))
        })?;
        assert_eq!(count(&stack, TICKET), 0);

        client.click("Zamknij", |app| {
            control(app, |control| matches!(control, LoginControl::DismissAlert))
        })?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert_ne!(page, refused);
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 1));
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
