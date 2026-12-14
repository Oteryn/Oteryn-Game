use oteryn_client::play::{PreferenceStore, ReferencePreferences, SettingsState};
use std::fs;

#[test]
fn applying_a_conflicting_shortcut_reports_an_error_and_preserves_preferences()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let mut saved = ReferencePreferences::default();
    let action = "0009-highscores-open";
    saved.rebind(action, "ALT+H")?;
    PreferenceStore::defaults(path.clone()).apply(saved.clone())?;
    let mut settings = SettingsState::new(Some(path.clone()));
    assert_eq!(settings.preferences, saved);
    let original_bytes = fs::read(&path)?;

    let mut draft = saved.clone();
    // Ctrl+M already belongs to Toggle Server Messages on a default profile.
    draft.keybindings.insert(action.into(), "CTRL+M".into());
    settings.apply(draft);

    assert_eq!(
        settings
            .preferences
            .keybindings
            .get(action)
            .map(String::as_str),
        Some("ALT+H")
    );
    assert_eq!(settings.preferences, saved);
    assert_eq!(fs::read(path)?, original_bytes);
    assert_eq!(
        settings.feedback,
        "Invalid preferences or conflicting key binding"
    );
    Ok(())
}
