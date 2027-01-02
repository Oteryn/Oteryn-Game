//! The player gives up a sign-in that waits for the browser and signs in again.
use super::*;

const TOKEN: &str = "POST /oauth/token ";

fn dismiss_alert(app: &mut App) -> Option<Entity> {
    control(app, |control| matches!(control, LoginControl::DismissAlert))
}

/// Closes the messages of the ended sign-in and clicks Login until a new sign-in runs.
fn login_again(client: &mut Client) -> TestResult {
    let end = Instant::now() + DEADLINE;
    loop {
        client.app.update();
        let form = &client.app.world().non_send::<HostOwner>().login.form;
        if form.pending() {
            return Ok(());
        }
        let alert = form.alert().is_some();
        // The sign-out of the device ends by itself and can open its message over the button.
        let clicked = if alert {
            client.click("Zamknij", dismiss_alert)
        } else {
            click_login(client)
        };
        if Instant::now() >= end {
            return Err(format!("no second sign-in: {clicked:?}").into());
        }
    }
}

#[test]
fn a_cancelled_browser_sign_in_ignores_its_late_answer_and_login_works_again() -> TestResult {
    with_player_system(
        |root, client| {
            client.env("XDG_CONFIG_HOME", root);
            Ok(())
        },
        |root| {
            let stack = Stack::start_training()?;
            let mut client = login_screen(root, &settings(&stack, &stack))?;
            click_login(&mut client)?;
            let cancelled = sign_in_page(&mut client, root)?;
            client.click("Anuluj logowanie", |app| {
                control(app, |control| matches!(control, LoginControl::Cancel))
            })?;
            client.wait("the end of the cancelled sign-in", |app| {
                let owner = app.world().non_send::<HostOwner>();
                owner.phase == Phase::Offline && !owner.login.form.pending()
            })?;

            login_again(&mut client)?;
            let page = sign_in_page(&mut client, root)?;
            assert_ne!(page, cancelled);
            // The first browser tab is still open and answers now. Nothing may listen to it, so
            // a refused connection is a good end too.
            let _ = answer_sign_in(&cancelled, "code=code-1");
            client.app.update();
            assert_eq!(count(&stack, TOKEN), 0, "the cancelled sign-in went on");
            let owner = client.app.world().non_send::<HostOwner>();
            assert_eq!(owner.phase, Phase::Entering, "{}", owner.status);

            answer_sign_in(&page, "code=code-1")?;
            wait_playing(&mut client)?;
            assert_eq!(count(&stack, TOKEN), 1);
            assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 1));
            client.app.world_mut().non_send_mut::<HostOwner>().close();
            stack.finish();
            Ok(())
        },
    )
}
