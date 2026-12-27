use super::*;

#[test]
fn launcher_starts_real_submission_once_or_offers_connection_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let args = [
        OsString::from("--smoke"),
        "--ui-assets".into(),
        dir.path().join("assets").into(),
        "--preferences".into(),
        dir.path().join("preferences.json").into(),
        "--login-settings".into(),
        dir.path().join("login.json").into(),
        "--start-login".into(),
    ];
    let (options, screen) = Options::parse_startup(args.clone())?;
    assert!(matches!(screen, StartupScreen::StartLogin));
    for complete in [true, false] {
        let mut owner = startup_owner(&options, screen)?;
        owner.configure_login(options.login_settings.clone(), |name| {
            let value = match name {
                "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" if complete => "http://127.0.0.1",
                "OTERYN_OAUTH_CLIENT_ID" if complete => "launcher-test",
                _ => "",
            };
            Some(value.to_owned())
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .add_systems(PreStartup, start_launcher_login);
        app.update();
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert!(owner.login.visible);
        assert!(!owner.selection.preview_active());
        assert!(!owner.login.advanced);
        assert_eq!(owner.login.launcher_needs_configuration, !complete);
        assert_eq!(owner.login.save_pending(), complete);
        owner.login.cancel_save();
        app.update();
        assert!(!app.world().non_send::<HostOwner>().login.save_pending());
    }

    for other in ["--open-options", "--preview-selection"] {
        assert!(Options::parse_startup(args.clone().into_iter().chain([other.into()])).is_err());
    }
    Ok(())
}

#[test]
fn launcher_options_flag_opens_the_existing_settings_before_login()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut args = vec![
        OsString::from("--smoke"),
        "--ui-assets".into(),
        dir.path().join("assets").into(),
        "--preferences".into(),
        dir.path().join("preferences.json").into(),
        "--login-settings".into(),
        dir.path().join("login.json").into(),
    ];
    for requested in [false, true] {
        if requested {
            args.push("--open-options".into());
        }
        let (options, open) = Options::parse_startup(args.clone())?;
        let mut owner = startup_owner(&options, open)?;
        assert_eq!(owner.preferences_draft().is_some(), requested);
        assert_eq!(owner.settings.open, requested);
        assert_eq!(owner.login.visible, !requested);
        assert!(owner.play.is_none());
        owner.cancel();
        owner.request_login();
        assert!(owner.login.visible);
    }
    Ok(())
}
