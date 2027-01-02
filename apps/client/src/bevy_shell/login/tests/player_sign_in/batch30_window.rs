//! The window of the entry screen, which has no frame of its own: the language and the answer
//! time of the login server in the bar below, and minimise, maximise and close above.
use super::*;
use crate::bevy_shell::click_harness::options_page::named;
use oteryn_client_ui::localization::Language;

/// Whether the player reads this text now.
fn reads(app: &mut App, wanted: impl Fn(&str) -> bool) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .any(|(text, visible, node)| wanted(&text.0) && visible.get() && node.size().x > 0.)
}

/// A measured time, as "3 ms" or "<1 ms".
fn is_time(text: &str) -> bool {
    text == "<1 ms"
        || text
            .strip_suffix(" ms")
            .is_some_and(|time| time.parse::<u32>().is_ok())
}

/// What the client asked the window system for: minimise and maximise.
fn asked(client: &mut Client) -> TestResult<(Option<bool>, Option<bool>)> {
    let world = client.app.world_mut();
    let mut window = world
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(world)?;
    Ok((
        window.internal.take_minimize_request(),
        window.internal.take_maximize_request(),
    ))
}

fn press_named(client: &mut Client, name: &str) -> TestResult {
    client.click(name, |app| named(app, name))
}

#[test]
fn the_entry_window_changes_language_minimises_maximises_and_asks_before_it_closes() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let mut client = entry_screen(root, &settings(&stack, &stack))?;
        client.wait("the answer time of the login server", |app| {
            reads(app, is_time) && reads(app, |text| text == "Serwer logowania")
        })?;

        press_named(&mut client, "Język")?;
        press_named(&mut client, "Deutsch")?;
        client.wait("the bar in German", |app| {
            reads(app, |text| text == "Änderungen")
                && reads(app, |text| text == "Deutsch")
                && !reads(app, |text| text == "Historia zmian")
        })?;
        assert!(reads(&mut client.app, is_time), "the answer time is gone");
        let language = |client: &Client| {
            let owner = client.app.world().non_send::<HostOwner>();
            owner.settings.preferences.language()
        };
        assert_eq!(language(&client), Language::De);
        press_named(&mut client, "Język")?;
        press_named(&mut client, "Polski")?;
        client.wait("the bar in Polish again", |app| {
            reads(app, |text| text == "Historia zmian")
        })?;
        assert_eq!(language(&client), Language::Pl);

        asked(&mut client)?;
        press_named(&mut client, "Minimalizuj")?;
        assert_eq!(asked(&mut client)?, (Some(true), None));
        press_named(&mut client, "Maksymalizuj lub przywróć")?;
        assert_eq!(asked(&mut client)?, (None, Some(true)));
        assert_eq!(client.app.should_exit(), None);

        client
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .miscellaneous
            .confirm_exit = true;
        press_named(&mut client, "Zamknij")?;
        client.shown("the exit question", |app| named(app, "exit.prompt"))?;
        assert_eq!(client.app.should_exit(), None, "nobody chose to exit yet");
        press_named(&mut client, "exit.no")?;
        client.wait("the closed question", |app| {
            named(app, "exit.panel").is_none()
        })?;
        press_named(&mut client, "Zamknij")?;
        press_named(&mut client, "exit.yes")?;
        client.wait("the end of the client", |app| app.should_exit().is_some())?;
        assert_eq!(client.app.should_exit(), Some(AppExit::Success));
        stack.finish();
        Ok(())
    })
}
