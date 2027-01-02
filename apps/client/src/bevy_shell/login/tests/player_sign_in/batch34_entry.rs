//! Every entry around the login form: the bottom bar, the help windows, the quick settings and
//! the links to the pages of the Platform. The form is free again after each of them.
use super::*;
use crate::play::{ReferencePreferences, SettingsState};
use bevy::window::{MonitorSelection, WindowMode};
use oteryn_client_ui::localization::Language;

pub(super) fn visible(world: &World, entity: Entity) -> bool {
    world
        .get::<InheritedVisibility>(entity)
        .is_some_and(|visibility| visibility.get())
        && world
            .get::<ComputedNode>(entity)
            .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
}

/// The visible control of this name; the character page has a header and a bar of its own.
fn bar(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    let found: Vec<Entity> = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .filter_map(|(entity, found)| (found.as_str() == name).then_some(entity))
        .collect();
    found.into_iter().find(|entity| visible(world, *entity))
}

/// The layers of the change history and of the small help and settings window.
const HISTORY_LAYER: i32 = 205;
const POPUP_LAYER: i32 = 280;

/// The button with this caption in the window of the layer; the page under it has buttons with
/// the same captions.
fn layered(app: &mut App, layer: i32, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter_map(|(entity, text)| (text.0 == caption).then_some(entity))
        .collect();
    texts
        .into_iter()
        .filter(|text| visible(world, *text))
        .filter_map(|text| Some(world.get::<ChildOf>(text)?.parent()))
        .find(|button| {
            let mut current = Some(*button);
            while let Some(entity) = current {
                if world
                    .get::<GlobalZIndex>(entity)
                    .is_some_and(|index| index.0 == layer)
                {
                    return world.get::<bevy::ui_widgets::Button>(*button).is_some();
                }
                current = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
}

pub(super) fn popup(app: &mut App, caption: &str) -> Option<Entity> {
    layered(app, POPUP_LAYER, caption)
}

fn close_history(client: &mut Client) -> TestResult {
    client.click("the cross of the change history", |app| {
        layered(app, HISTORY_LAYER, "×")
    })
}

pub(super) fn reads(client: &mut Client, part: &str) -> TestResult {
    client.wait(&format!("the text {part:?}"), |app| {
        let world = app.world_mut();
        let texts: Vec<Entity> = world
            .query::<(Entity, &Text)>()
            .iter(world)
            .filter_map(|(entity, text)| text.0.contains(part).then_some(entity))
            .collect();
        texts.into_iter().any(|text| visible(world, text))
    })
}

fn press_bar(client: &mut Client, name: &str) -> TestResult {
    client.click(name, |app| bar(app, name))
}

pub(super) fn press_popup(client: &mut Client, caption: &str) -> TestResult {
    client.click(caption, |app| popup(app, caption))
}

/// Login is enabled, in sight and on top.
fn login_is_free(client: &mut Client, after: &str) -> TestResult {
    client.reach(&format!("Login after {after}"), |app| {
        control(app, |control| matches!(control, LoginControl::Submit))
    })?;
    Ok(())
}

fn dismiss_alert(client: &mut Client) -> TestResult {
    client.click("Zamknij", |app| {
        control(app, |control| matches!(control, LoginControl::DismissAlert))
    })
}

pub(super) fn open_help(client: &mut Client) -> TestResult {
    press_bar(client, "login.toggle_top_bar")
}

/// Opens the list with the account, support and policy entries.
fn open_menu(client: &mut Client) -> TestResult {
    open_help(client)?;
    press_popup(client, "O kliencie")?;
    press_popup(client, "Pomoc techniczna i konto")
}

fn pick_language(client: &mut Client, name: &str, login: &str) -> TestResult {
    press_bar(client, "Język")?;
    press_bar(client, name)?;
    client.shown(login, |app| button_captioned(app, login))?;
    Ok(())
}

fn preferences(client: &Client) -> &ReferencePreferences {
    let owner = client.app.world().non_send::<HostOwner>();
    &owner.settings.preferences
}

#[test]
fn each_entry_of_the_login_page_opens_closes_and_leaves_login_free() -> TestResult {
    with_recorded_browser(|root| {
        const HISTORY: &str = "Kompaktowe okno";
        let stack = Stack::start_training()?;
        let mut client = entry_screen(root, &settings(&stack, &stack))?;
        login_is_free(&mut client, "the start")?;

        press_bar(&mut client, "Historia zmian")?;
        reads(&mut client, HISTORY)?;
        reads(&mut client, concat!("v", env!("CARGO_PKG_VERSION")))?;
        close_history(&mut client)?;
        login_is_free(&mut client, "the change history")?;
        press_bar(&mut client, "Historia zmian")?;
        reads(&mut client, HISTORY)?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Escape, Key::Escape, state)?;
        }
        login_is_free(&mut client, "Escape in the change history")?;

        let anthem = preferences(&client).audio.anthem;
        for wanted in [!anthem, anthem] {
            press_bar(&mut client, "Muzyka")?;
            client.wait("the switched music", |app| {
                let owner = app.world().non_send::<HostOwner>();
                owner.settings.preferences.audio.anthem == wanted
            })?;
        }
        pick_language(&mut client, "English", "Sign in")?;
        login_is_free(&mut client, "the choice of English")?;
        pick_language(&mut client, "Polski", "Zaloguj się")?;
        login_is_free(&mut client, "the choice of Polish")?;

        for (entry, text) in [
            (
                "Jak wejść do gry",
                "Podgląd korzysta z danych przykładowych.",
            ),
            ("Sterowanie oknem", "Esc zamyka okno dialogowe."),
            ("O kliencie", "Konto, światy i postacie w jednym oknie."),
        ] {
            open_help(&mut client)?;
            press_popup(&mut client, entry)?;
            reads(&mut client, text)?;
            press_popup(&mut client, "×")?;
            // The cross leads back to the list of the help entries first.
            client.shown("the help entries", |app| popup(app, "Utwórz konto"))?;
            press_popup(&mut client, "×")?;
            login_is_free(&mut client, entry)?;
        }
        open_help(&mut client)?;
        press_popup(&mut client, "Historia zmian")?;
        reads(&mut client, HISTORY)?;
        close_history(&mut client)?;
        login_is_free(&mut client, "the change history of the help")?;

        open_menu(&mut client)?;
        client.click("Aktualności", |app| {
            control(app, |control| matches!(control, LoginControl::News))
        })?;
        reads(
            &mut client,
            "Zaloguj się, aby zobaczyć aktualności i zapowiedzi wydarzeń.",
        )?;
        let close = "Zamknij  ·  Esc";
        client.click(close, |app| button_captioned(app, close))?;
        login_is_free(&mut client, "the news")?;

        open_menu(&mut client)?;
        client.click("O kliencie", |app| {
            control(app, |control| matches!(control, LoginControl::About))
        })?;
        reads(&mut client, "Licencja MPL-2.0")?;
        dismiss_alert(&mut client)?;
        login_is_free(&mut client, "the version and the licence")?;

        open_menu(&mut client)?;
        client.click("Wyloguj urządzenie", |app| {
            control(app, |control| matches!(control, LoginControl::ForgetDevice))
        })?;
        reads(&mut client, "Wylogować urządzenie?")?;
        dismiss_alert(&mut client)?;
        login_is_free(&mut client, "the refused sign-out")?;

        open_menu(&mut client)?;
        client.click("the end of the list", |app| {
            control(app, |control| matches!(control, LoginControl::CloseHelp))
        })?;
        login_is_free(&mut client, "the list")?;

        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}

/// The address that the last click opened in the browser.
fn opened(client: &mut Client, root: &Path, what: &str) -> TestResult<String> {
    let page = root.join("page");
    client.wait(what, |_| page.exists())?;
    let address = std::fs::read_to_string(&page)?;
    std::fs::remove_file(&page)?;
    login_is_free(client, what)?;
    let owner = client.app.world().non_send::<HostOwner>();
    assert!(owner.login.form.alert().is_none(), "a notice after {what}");
    Ok(address)
}

#[test]
fn register_support_and_cookies_open_their_pages_of_the_configured_platform() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let saved = settings(&stack, &stack);
        let base = saved.platform_url.trim_end_matches('/');
        let mut client = entry_screen(root, &saved)?;

        client.click("Utwórz konto", |app| button_captioned(app, "Utwórz konto"))?;
        assert_eq!(
            opened(&mut client, root, "the register button")?,
            format!("{base}/pl/register")
        );
        open_help(&mut client)?;
        press_popup(&mut client, "Utwórz konto")?;
        assert_eq!(
            opened(&mut client, root, "the register entry of the help")?,
            format!("{base}/pl/register")
        );
        open_menu(&mut client)?;
        client.click("Pomoc techniczna", |app| {
            control(app, |control| matches!(control, LoginControl::Support))
        })?;
        assert_eq!(
            opened(&mut client, root, "the support entry")?,
            format!("{base}/pl/support/tickets")
        );
        open_menu(&mut client)?;
        client.click("Polityka plików cookie", |app| {
            control(app, |control| matches!(control, LoginControl::Cookies))
        })?;
        assert_eq!(
            opened(&mut client, root, "the cookie entry")?,
            format!("{base}/pl/legal/cookies")
        );

        pick_language(&mut client, "English", "Sign in")?;
        client.click("Create account", |app| {
            button_captioned(app, "Create account")
        })?;
        assert_eq!(
            opened(&mut client, root, "the register button in English")?,
            format!("{base}/en/register")
        );
        // No page of these is a sign-in.
        assert_eq!(count(&stack, TICKET), 0);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}

/// The login screen of a client that reads this settings file.
fn started(root: &Path, file: &Path, login: &LoginSettings) -> TestResult<Client> {
    let mut client = Client::with_entry_bars(SIZES[0], |owner, _| {
        owner.settings = SettingsState::new(Some(file.into()));
        Ok(())
    })?;
    show_login(&mut client, root, login)?;
    login_is_free(&mut client, "the start")?;
    Ok(client)
}

fn saved_settings(client: &mut Client) -> TestResult {
    client.wait("the settings saved", |app| {
        let owner = app.world().non_send::<HostOwner>();
        !owner.settings.open && !owner.settings.preference_save_pending()
    })
}

fn mode(app: &mut App) -> Option<WindowMode> {
    let world = app.world_mut();
    world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()
        .map(|window| window.mode)
}

#[test]
fn sound_window_and_language_of_the_login_page_stay_after_a_restart() -> TestResult {
    with_recorded_browser(|root| {
        const FULL: WindowMode = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
        let stack = Stack::start_training()?;
        let login = settings(&stack, &stack);
        let file = root.join("preferences.json");
        let mut client = started(root, &file, &login)?;
        let account = std::fs::read_to_string(root.join("login.json"))?;
        assert_eq!(mode(&mut client.app), Some(WindowMode::Windowed));
        let (volume, anthem) = {
            let audio = preferences(&client).audio;
            (audio.channel_volumes[0], audio.anthem)
        };
        assert!(volume >= 10, "{volume}");

        press_bar(&mut client, "entry.settings")?;
        press_popup(&mut client, "Dźwięk")?;
        press_popup(&mut client, "-")?;
        reads(&mut client, &format!("{}%", volume - 5))?;
        // Cancel keeps the old volume.
        press_popup(&mut client, "Anuluj")?;
        login_is_free(&mut client, "the cancelled settings")?;
        assert_eq!(preferences(&client).audio.channel_volumes[0], volume);

        press_bar(&mut client, "entry.settings")?;
        press_popup(&mut client, "Dźwięk")?;
        for step in 1..=2 {
            press_popup(&mut client, "-")?;
            reads(&mut client, &format!("{}%", volume - 5 * step))?;
        }
        press_popup(&mut client, if anthem { "Włączona" } else { "Wyciszona" })?;
        reads(&mut client, if anthem { "Wyciszona" } else { "Włączona" })?;
        press_popup(&mut client, "Zastosuj")?;
        saved_settings(&mut client)?;
        login_is_free(&mut client, "the quick settings")?;

        press_bar(&mut client, "entry.settings")?;
        press_popup(&mut client, "Więcej")?;
        for name in [
            "options.advanced",
            "options.page.Graphics",
            "graphics.fullscreen",
            "options.ok",
        ] {
            client.option_click(name)?;
        }
        client.wait("the full screen", |app| mode(app) == Some(FULL))?;
        saved_settings(&mut client)?;
        login_is_free(&mut client, "the Options window")?;

        pick_language(&mut client, "English", "Sign in")?;
        saved_settings(&mut client)?;
        assert_eq!(std::fs::read_to_string(root.join("login.json"))?, account);
        {
            let owner = client.app.world().non_send::<HostOwner>();
            assert!(owner.login.form.settings == login, "the account form");
        }
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);

        let mut client = started(root, &file, &login)?;
        client.shown("the English login page", |app| {
            button_captioned(app, "Sign in")
        })?;
        client.wait("the full screen after the restart", |app| {
            mode(app) == Some(FULL)
        })?;
        let kept = preferences(&client);
        assert_eq!(kept.language(), Language::En);
        assert!(kept.graphics.fullscreen);
        assert_eq!(kept.audio.channel_volumes[0], volume - 10);
        assert_eq!(kept.audio.anthem, !anthem);
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!(page.starts_with(&login.platform_url), "{page}");
        assert!(page.contains(&login.oauth_client_id), "{page}");
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
