
use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn device_choice_applies_saves_and_reaches_the_audio_preferences() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-device.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Sound, Some(path.clone()))?;
        assert_eq!(
            choices("Headset", vec![]).first().map(String::as_str),
            Some("")
        );
        assert!(
            choices("Headset", vec![])
                .iter()
                .any(|name| name == "Headset")
        );
        let button = app
            .world_mut()
            .spawn(Device("Headset".into()))
            .observe(select)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner.preferences_draft().ok_or("draft")?.audio_device,
            "Headset"
        );
        assert!(owner.settings.preferences.audio_device.is_empty());
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(owner.settings.preferences.audio_device, "Headset");
        let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
        assert_eq!(stored.audio_device, "Headset");
        // The audio driver opens the device named by the play view's preferences.
        let names = vec!["Speakers".to_owned(), "Headset".to_owned()];
        assert_eq!(
            crate::play::select_audio_device(&stored.audio_device, &names),
            Ok(Some(1))
        );
        Ok(())
    })();
    fixture.close()?;
    result
}
