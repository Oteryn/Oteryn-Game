//! The map options whose defaults follow OTClient (`data_options.lua`, `uimap.cpp`).
use super::ReferencePreferences;

impl ReferencePreferences {
    /// One-time upgrade of a file written before `schema_version` 2. Such a file holds every
    /// default of its time, so a value equal to the old default is not a choice and takes the
    /// new one. Any other value stays. A chosen zoom only shows on a map that is not fitted.
    pub(super) fn take_map_defaults(&mut self) {
        let new = Self::default();
        self.game_window.combat_frames = new.game_window.combat_frames;
        self.highlight_mouse_target = new.highlight_mouse_target;
        self.cursor_crosshair = new.cursor_crosshair;
        if self.graphics.separator == 0 {
            self.graphics.separator = new.graphics.separator;
        }
        if self.ui_scale == new.ui_scale {
            self.graphics.fit_viewport = new.graphics.fit_viewport;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use crate::play::{PreferenceStore, ReferencePreferences};
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A file as version 1 wrote it, with every default of its time.
    fn version_1() -> Result<serde_json::Value, serde_json::Error> {
        let mut file = serde_json::to_value(ReferencePreferences::default())?;
        file["schema_version"] = 1.into();
        file["highlight_mouse_target"] = false.into();
        file["cursor_crosshair"] = false.into();
        file["game_window"]["combat_frames"] = false.into();
        file["graphics"]["fit_viewport"] = false.into();
        file["graphics"]["separator"] = 0.into();
        Ok(file)
    }

    /// Loads the file as the client does at its start.
    fn load(file: &serde_json::Value) -> Result<ReferencePreferences, Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        std::fs::write(&path, serde_json::to_vec(file)?)?;
        Ok(PreferenceStore::load(path)?.preferences().clone())
    }

    #[test]
    fn a_new_player_gets_the_map_options_of_otclient() {
        let new = ReferencePreferences::default();
        assert!(new.highlight_mouse_target);
        assert!(new.cursor_crosshair);
        assert!(new.game_window.combat_frames);
        assert!(new.graphics.fit_viewport);
        assert_eq!(new.graphics.separator, 70);
    }

    #[test]
    fn a_saved_old_default_does_not_hide_the_new_one() -> TestResult {
        assert_eq!(load(&version_1()?)?, ReferencePreferences::default());
        Ok(())
    }

    #[test]
    fn a_choice_of_the_player_survives_the_upgrade() -> TestResult {
        let mut file = version_1()?;
        file["graphics"]["separator"] = 40.into();
        file["ui_scale"] = 150.into();
        let loaded = load(&file)?;
        assert_eq!(loaded.graphics.separator, 40);
        assert_eq!(loaded.ui_scale, 150);
        assert!(!loaded.graphics.fit_viewport, "the zoom must stay visible");
        Ok(())
    }

    /// The upgrade runs once, so an option that is turned off again stays off, and a chord of
    /// version 1 that the player removed does not come back.
    #[test]
    fn a_choice_after_the_upgrade_is_kept() -> TestResult {
        let mut file = version_1()?;
        if let Some(chords) = file["custom_hotkeys"].as_object_mut() {
            chords.remove("CTRL+P");
        }
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        std::fs::write(&path, serde_json::to_vec(&file)?)?;
        let mut store = PreferenceStore::load(path.clone())?;
        let mut chosen = store.preferences().clone();
        assert!(!chosen.custom_hotkeys.contains_key("CTRL+P"));
        chosen.highlight_mouse_target = false;
        chosen.cursor_crosshair = false;
        chosen.game_window.combat_frames = false;
        chosen.graphics.fit_viewport = false;
        chosen.graphics.separator = 0;
        store.apply(chosen.clone())?;
        assert_eq!(PreferenceStore::load(path)?.preferences(), &chosen);
        Ok(())
    }
}
