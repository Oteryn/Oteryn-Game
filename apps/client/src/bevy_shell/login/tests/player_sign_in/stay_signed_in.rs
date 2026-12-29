//! "Remember this device after restart" from the checkbox to the next start of the client, with
//! the player's key ring behind the system's own tools.
use super::*;
use crate::{native_entry::test_support::device_sessions::CLIENT, play::SettingsState};

mod batch26_forget;

mod batch27_reconnect;

/// The certificate of the local Platform, in place of the system's certificates.
const CERTIFICATE: &str = "platform.pem";
/// The key ring's `secret-tool`: one file for each kind and target, empty when cleared.
const SECRET_TOOL: &str = r#"#!/bin/sh
for word; do kind=$target; target=$word; done
item="$OTERYN_PLAYER_SIGN_IN_TEST/secret.$kind.${target##*/}"
case "$1" in
  store) IFS= read -r secret; printf %s "$secret" > "$item" ;;
  clear) : > "$item" ;;
  lookup)
    test -s "$item" || exit 1
    IFS= read -r secret < "$item"
    printf %s "$secret" ;;
  *) exit 2 ;;
esac
"#;
/// The key ring's bus: unlocked, and without an item after a clear.
const BUSCTL: &str = r#"#!/bin/sh
case "$*" in
  *ReadAlias*) echo '{"type":"o","data":["/org/freedesktop/secrets/collection/default"]}' ;;
  *Locked*) echo '{"type":"b","data":false}' ;;
  *SearchItems*) echo '{"type":"aoao","data":[[],[]]}' ;;
  *) exit 2 ;;
esac
"#;
const DEVICES: &str = "POST /api/v1/game-auth/device-sessions";

fn with_key_ring(root: &Path, client: &mut Command) -> TestResult {
    install(root, "secret-tool", SECRET_TOOL)?;
    install(root, "busctl", BUSCTL)?;
    client
        .env("XDG_CONFIG_HOME", root)
        .env("SSL_CERT_FILE", root.join(CERTIFICATE))
        .env_remove("SSL_CERT_DIR")
        .env("OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED", "true");
    Ok(())
}

/// Starts the client with the options that the player saved before.
fn start(root: &Path) -> TestResult<Client> {
    let options = root.join("client-preferences.json");
    Client::new(SIZES[0], move |owner, _| {
        owner.settings = SettingsState::new(Some(options));
        Ok(())
    })
}

/// The settings for the Platform's HTTPS address, whose certificate the system now trusts.
fn https_settings(root: &Path, stack: &Stack) -> TestResult<LoginSettings> {
    let (url, certificate) = stack.serve_https()?;
    std::fs::write(root.join(CERTIFICATE), certificate)?;
    Ok(LoginSettings {
        platform_url: url.clone(),
        gateway_url: url,
        oauth_client_id: CLIENT.into(),
        ..settings(stack, stack)
    })
}

/// Ticks "Remember this device after restart", which also keeps the player signed in.
fn remember_device(client: &mut Client) -> TestResult {
    client.open_options(&[
        "options.advanced",
        "options.page.Misc",
        "misc.remember_device",
    ])?;
    client.close_options()?;
    client.wait("the saved options", |app| {
        let owner = app.world().non_send::<HostOwner>();
        !owner.settings.preference_save_pending()
    })
}

fn device_requests(stack: &Stack) -> Vec<String> {
    let mut requests = stack.requests();
    requests.retain(|line| line.starts_with(DEVICES));
    requests
}

#[test]
fn a_remembered_device_signs_in_after_a_restart_without_the_browser() -> TestResult {
    with_player_system(with_key_ring, |root| {
        let stack = Stack::start_training()?;
        let saved = https_settings(root, &stack)?;

        let mut client = start(root)?;
        remember_device(&mut client)?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        assert_eq!(device_requests(&stack), [format!("{DEVICES} 200")]);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);

        let mut client = start(root)?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let end = Instant::now() + DEADLINE;
        while client.app.world().non_send::<HostOwner>().phase != Phase::Playing {
            client.app.update();
            if root.join("page").exists() {
                return Err("the browser was asked for a sign-in again".into());
            }
            if Instant::now() >= end {
                let owner = client.app.world().non_send::<HostOwner>();
                return Err(format!("not in the game: {}", owner.status).into());
            }
            choose_topology(&mut client)?;
            std::thread::yield_now();
        }
        assert_eq!(
            device_requests(&stack),
            [
                format!("{DEVICES} 200"),
                format!("{DEVICES}/native-characters 200"),
                format!("{DEVICES}/tickets 200"),
            ]
        );
        // One sign-in in the browser, with its one ticket, and two entries into the game.
        assert_eq!(count(&stack, "POST /oauth/token "), 1);
        assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 2));
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
