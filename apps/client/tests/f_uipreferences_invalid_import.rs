use oteryn_client::play::{PreferenceStore, ReferencePreferences, SettingsState};
use std::{fs, io};

#[test]
fn invalid_import_preserves_live_and_saved_preferences() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let active_path = fixture.path().join("preferences.json");
    let import_path = fixture.path().join("invalid-import.json");
    let saved = ReferencePreferences {
        ui_scale: 125,
        ..ReferencePreferences::default()
    };
    PreferenceStore::defaults(active_path.clone()).apply(saved.clone())?;
    let mut settings = SettingsState::new(Some(active_path.clone()));
    assert_eq!(settings.preferences, saved);
    let original_bytes = fs::read(&active_path)?;

    let mut invalid = serde_json::to_value(&saved)?;
    invalid["ui_scale"] = serde_json::json!(181);
    fs::write(&import_path, serde_json::to_vec(&invalid)?)?;

    let result = settings.import_from(&import_path);

    assert_eq!(settings.preferences, saved);
    assert_eq!(fs::read(&active_path)?, original_bytes);
    assert_eq!(
        result.map_err(|error| error.kind()),
        Err(io::ErrorKind::InvalidData)
    );
    Ok(())
}
