//! "Wyloguj urządzenie" of the login screen: Cancel keeps the remembered device, Confirm removes
//! it from the key ring and from the Platform, and the next start asks for the browser again.
use super::*;

/// The remembered sign-ins that the player's key ring holds.
fn kept(root: &Path) -> TestResult<usize> {
    let mut count = 0;
    for item in std::fs::read_dir(root)? {
        let item = item?;
        let name = item.file_name();
        if name.to_string_lossy().starts_with("secret.device-session.")
            && item.metadata()?.len() > 0
        {
            count += 1;
        }
    }
    Ok(count)
}

/// Opens the account menu, clicks "Wyloguj urządzenie" and waits for the question.
fn ask_to_forget(client: &mut Client) -> TestResult {
    client.click("the help button", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find_map(|(entity, name)| (name.as_str() == "login.toggle_top_bar").then_some(entity))
    })?;
    for caption in [
        "O kliencie",
        "Pomoc techniczna i konto",
        "Wyloguj urządzenie",
    ] {
        client.click(caption, |app| button_captioned(app, caption))?;
    }
    client.shown("the question", |app| {
        control(app, |control| {
            matches!(control, LoginControl::ConfirmForget)
        })
    })?;
    Ok(())
}

#[test]
fn a_forgotten_device_needs_the_browser_after_a_restart_and_cancel_keeps_it() -> TestResult {
    with_player_system(with_key_ring, |root| {
        let stack = Stack::start_training()?;
        let (url, certificate) = stack.serve_https()?;
        std::fs::write(root.join(CERTIFICATE), certificate)?;
        let saved = LoginSettings {
            platform_url: url.clone(),
            gateway_url: url,
            oauth_client_id: CLIENT.into(),
            ..settings(&stack, &stack)
        };
        let mut client = start(root)?;
        client.open_options(&[
            "options.advanced",
            "options.page.Misc",
            "misc.remember_device",
        ])?;
        client.close_options()?;
        client.wait("the saved options", |app| {
            let owner = app.world().non_send::<HostOwner>();
            !owner.settings.preference_save_pending()
        })?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);
        assert_eq!(kept(root)?, 1, "the key ring holds the remembered device");

        let mut client = start(root)?;
        show_login(&mut client, root, &saved)?;
        ask_to_forget(&mut client)?;
        client.click("Zamknij", |app| {
            control(app, |control| matches!(control, LoginControl::DismissAlert))
        })?;
        client.wait("the question closed", |app| {
            app.world()
                .non_send::<HostOwner>()
                .login
                .form
                .alert()
                .is_none()
        })?;
        assert_eq!(kept(root)?, 1, "Cancel keeps the device");
        assert_eq!(device_requests(&stack), [format!("{DEVICES} 200")]);

        ask_to_forget(&mut client)?;
        client.click("Wyloguj", |app| {
            control(app, |control| {
                matches!(control, LoginControl::ConfirmForget)
            })
        })?;
        let end = Instant::now() + DEADLINE;
        loop {
            client.app.update();
            let owner = client.app.world().non_send::<HostOwner>();
            let message = owner.login.form.message();
            if message.contains("this device is no longer remembered") {
                break;
            }
            if Instant::now() >= end {
                return Err(format!("not signed out: {message}").into());
            }
            std::thread::yield_now();
        }
        assert_eq!(kept(root)?, 0, "Confirm removes the device");
        assert_eq!(
            device_requests(&stack),
            [format!("{DEVICES} 200"), format!("{DEVICES}/revoke 200")]
        );
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);

        let mut client = start(root)?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let next = sign_in_page(&mut client, root)?;
        assert_ne!(next, page, "a new sign-in in the browser");
        assert_eq!(device_requests(&stack).len(), 2, "no device sign-in");
        assert_eq!(count(&stack, "POST /oauth/token "), 1);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
