use super::*;

#[test]
fn linux_missing_secret_tool_does_not_leave_cancelled_admission_live()
-> Result<(), Box<dyn std::error::Error>> {
    #[derive(Debug)]
    enum Action {
        Login,
        Picker,
        SignOut,
        Options,
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    for action in [
        Action::Login,
        Action::Picker,
        Action::SignOut,
        Action::Options,
    ] {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("device");
        let preferences = root.path().join("preferences.json");
        let mut config = Reentry::device_test_config(folder.clone(), "https://localhost:1")?;
        config.preference_path = Some(preferences.clone());
        config.device_sessions = std::sync::Arc::new(
            crate::device_login::DeviceLogin::test_fixture_without_secret_tool(folder.clone()),
        );
        let mut owner = HostOwner::new(Some(preferences))?;
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.configure(config));
        entry.arm_cancel_fixture();
        owner.phase = Phase::Entering;
        owner.settings.preferences.miscellaneous.remember_device = true;

        match action {
            Action::Login => owner.cancel_login(),
            Action::Picker => owner.cancel_picker(0),
            Action::SignOut => owner.sign_out_device(),
            Action::Options => {
                owner.open_graphics();
                owner.edit_preferences(|preferences| {
                    preferences.miscellaneous.remember_device = false
                });
                owner.apply(true);
            }
        }
        owner.finish_forget_intent();
        assert!(
            !owner.entry.as_ref().ok_or("entry")?.can_cancel_entry(),
            "{action:?}"
        );
        assert!(
            !owner.settings.preferences.miscellaneous.remember_device,
            "{action:?}"
        );
        let receiver = owner.device_sign_out.as_mut().ok_or("revocation worker")?;
        let completed = runtime.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                receiver.wait_for(Option::is_some),
            )
            .await
        })??;
        assert_eq!(*completed, Some(false), "{action:?}");
        drop(completed);
        owner.poll_device_sign_out();
        assert!(
            owner
                .login
                .form
                .message()
                .contains("Could not finish signing out"),
            "{action:?}"
        );
        assert!(!folder.join("revoke.pending").exists(), "{action:?}");
    }
    Ok(())
}
