
use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn language_choice_applies_and_saves_the_client_language() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-language.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Interface, Some(path.clone()))?;
        let button = app
            .world_mut()
            .spawn(Choice(Language::De))
            .observe(select)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner.preferences_draft().ok_or("draft")?.language(),
            Language::De
        );
        assert_ne!(owner.settings.preferences.language(), Language::De);
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
        assert_eq!(stored.language(), Language::De);
        Ok(())
    })();
    fixture.close()?;
    result
}
