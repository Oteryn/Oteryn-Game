use super::*;

impl SettingsState {
    pub fn character_scope(&self) -> Option<[u8; 16]> {
        self.character
    }
    pub fn scope_label(&self) -> &'static str {
        if self.character.is_some() {
            "Character settings"
        } else {
            "Local defaults for new characters"
        }
    }

    /// Pins a character to the top of the picker, or releases it. A full list drops its
    /// oldest pin.
    #[cfg(bevy_shell)]
    pub fn toggle_pinned_character(&mut self, character: &str) {
        let mut preferences = self.preferences.clone();
        let pins = &mut preferences.pinned_characters;
        if let Some(at) = pins.iter().position(|id| id == character) {
            pins.remove(at);
        } else {
            if pins.len() >= ReferencePreferences::MAX_PINNED_CHARACTERS {
                pins.remove(0);
            }
            pins.push(character.to_owned());
        }
        self.apply(preferences);
    }

    /// Saves the "Auto Reconnect" choice of the character list. The character that enters next
    /// takes it over its own saved one.
    #[cfg(bevy_shell)]
    pub fn pick_auto_reconnect(&mut self, value: bool) {
        self.picked_reconnect = Some(value);
        self.set_auto_reconnect(value);
    }

    #[cfg(bevy_shell)]
    fn set_auto_reconnect(&mut self, value: bool) {
        let mut preferences = self.preferences.clone();
        preferences.game_window.auto_reconnect = value;
        self.apply(preferences);
    }

    /// Gives the picked choice to the character whose own options are read.
    #[cfg(bevy_shell)]
    pub(super) fn take_picked_reconnect(&mut self) {
        if self.character.is_some()
            && let Some(value) = self.picked_reconnect.take()
            && self.preferences.game_window.auto_reconnect != value
        {
            self.set_auto_reconnect(value);
        }
    }

    /// The admitted actor identity selects a local character namespace; no account identity
    /// or credential is inferred from a window title or a character name.
    pub fn select_character(&mut self, character: Option<[u8; 16]>) {
        #[cfg(bevy_shell)]
        {
            let loading = self.store.as_ref().is_some_and(PreferenceStore::loading);
            // The character has the choice already, or leaves before its options were read.
            if self.character.is_some() && (character == self.character) != loading {
                self.picked_reconnect = None;
            }
        }
        if character == self.character {
            return;
        }
        let Some(base) = self.base_path.as_ref() else {
            return;
        };
        let path = character.map_or_else(
            || base.clone(),
            |id| PreferenceStore::character_path(base, id),
        );
        #[cfg(bevy_shell)]
        if self.background_preferences {
            let selected = self
                .outgoing_stores
                .iter()
                .position(|store| store.at_path(&path))
                .map(|index| self.outgoing_stores.swap_remove(index))
                .unwrap_or_else(|| {
                    PreferenceStore::load_in_background(
                        path.clone(),
                        character.map(|_| base.clone()),
                    )
                });
            let mut selected = selected;
            let mut preferences = selected.preferences().clone();
            let loading = selected.loading();
            if loading {
                // The window, the sound and the controls stay as they are until the saved
                // options arrive, instead of passing through the factory ones.
                preferences.keep_presentation(&self.preferences);
                selected.show_while_loading(preferences.clone());
            }
            preferences.miscellaneous = self.preferences.miscellaneous;
            if let Some(engine) = self.preferences.miscellaneous.startup_engine {
                preferences.graphics.engine = engine;
            }
            if let Some(store) = self.store.replace(selected).filter(PreferenceStore::saving) {
                self.outgoing_stores.push(store);
            }
            self.help_report_pending = false;
            self.character = character;
            self.chat_mode_seen = None;
            self.combat_modes_seen = None;
            self.feedback.clear();
            self.accept_replaced(preferences);
            if !loading {
                self.take_picked_reconnect();
            }
            return;
        }
        let missing = !path.exists();
        let mut selected = Self::new(Some(path.clone()));
        #[cfg(bevy_shell)]
        let missing = match self
            .outgoing_stores
            .iter()
            .position(|store| store.at_path(&path))
        {
            Some(index) => {
                let store = self.outgoing_stores.swap_remove(index);
                selected.preferences = store.preferences().clone();
                selected.store = Some(store);
                selected.feedback.clear();
                false
            }
            None => missing,
        };
        #[cfg(bevy_shell)]
        if let Some(store) = self.store.take().filter(PreferenceStore::saving) {
            self.outgoing_stores.push(store);
        }
        // Session choices remain under the original local base across actor namespaces.
        selected.base_path = Some(base.clone());
        selected.session_baseline = self.session_baseline.clone();
        #[cfg(bevy_shell)]
        {
            selected.remember_epoch = self.remember_epoch.clone();
        }
        selected.preferences.miscellaneous = self.preferences.miscellaneous;
        if let Some(engine) = self.preferences.miscellaneous.startup_engine {
            selected.preferences.graphics.engine = engine;
        }
        if character.is_some() && missing {
            match PreferenceStore::load(base.clone()) {
                Ok(template) => {
                    let mut inherited = template.preferences().clone();
                    inherited.miscellaneous = self.preferences.miscellaneous;
                    if let Some(engine) = self.preferences.miscellaneous.startup_engine {
                        inherited.graphics.engine = engine;
                    }
                    selected.apply(inherited);
                }
                Err(error) => {
                    selected.feedback =
                        format!("Character defaults loaded; could not read local template: {error}")
                }
            }
        }
        self.help_report_pending = false;
        self.store = selected.store;
        self.preferences = selected.preferences;
        self.feedback = selected.feedback;
        self.character = character;
        // The next play frame restores this character's saved chat mode.
        self.chat_mode_seen = None;
        self.combat_modes_seen = None;
        self.battle_edit = crate::play::feature_0017_attack::view::next_edit();
        self.skills_edit = self.battle_edit;
        self.item_hotkeys_edit = self.battle_edit;
        self.bar_actions_edit = self.battle_edit;
        self.minimap_edit = self.battle_edit;
        self.hud_edit = self.battle_edit;
        self.spellbook_edit = self.battle_edit;
        self.stash_preferences_edit = self.battle_edit;
        self.archive_edit = self.battle_edit;
        #[cfg(bevy_shell)]
        self.take_picked_reconnect();
    }
}

#[cfg(bevy_shell)]
impl ReferencePreferences {
    /// Takes over how the client looks, sounds and is steered.
    pub(super) fn keep_presentation(&mut self, shown: &Self) {
        self.graphics = shown.graphics;
        self.game_window = shown.game_window;
        self.performance = shown.performance;
        self.frames = shown.frames;
        self.foreground_fps = shown.foreground_fps;
        self.background_fps = shown.background_fps;
        self.ui_scale = shown.ui_scale;
        self.interface_scale = shown.interface_scale;
        self.creature_info_scale = shown.creature_info_scale;
        self.speech_scale = shown.speech_scale;
        self.value_scale = shown.value_scale;
        self.audio = shown.audio;
        self.audio_device.clone_from(&shown.audio_device);
        self.language_code.clone_from(&shown.language_code);
        self.english = shown.english;
        self.controls.clone_from(&shown.controls);
        self.rotation_modifier.clone_from(&shown.rotation_modifier);
        self.swap_mouse_buttons = shown.swap_mouse_buttons;
        self.keyboard_delay_ms = shown.keyboard_delay_ms;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_character_whose_options_load_keeps_the_window_as_it_is()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let finish = |settings: &mut SettingsState| -> Result<(), Box<dyn std::error::Error>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while settings.local_preference_writes_pending() {
            if Instant::now() >= deadline {
                return Err("character options did not load".into());
            }
            let _ = settings.poll_background_save();
            std::thread::yield_now();
        }
        Ok(())
    };
    let folder = tempfile::tempdir()?;
    let base = folder.path().join("preferences.json");
    let mut saved = ReferencePreferences::default();
    saved.graphics.fullscreen = true;
    saved.ui_scale = 125;
    PreferenceStore::export_to(&saved, &base)?;
    let mut settings = SettingsState::new(Some(base.clone()));
    settings.use_background_preferences();
    settings.select_character(Some([1; 16]));
    assert!(settings.preferences.graphics.fullscreen, "no flash");
    assert_eq!(settings.preferences.ui_scale, 125);
    finish(&mut settings)?;
    assert!(settings.preferences.graphics.fullscreen);
    // Another character's own window replaces it once read, and an unreadable file leaves the
    // defaults that its message names.
    let own = PreferenceStore::character_path(&base, [2; 16]);
    PreferenceStore::export_to(&ReferencePreferences::default(), &own)?;
    settings.select_character(Some([2; 16]));
    finish(&mut settings)?;
    assert!(!settings.preferences.graphics.fullscreen);
    settings.select_character(None);
    finish(&mut settings)?;
    std::fs::write(PreferenceStore::character_path(&base, [3; 16]), "{")?;
    settings.select_character(Some([3; 16]));
    finish(&mut settings)?;
    assert!(settings.feedback.contains("defaults are in use"));
    assert!(!settings.preferences.graphics.fullscreen);
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn the_picked_auto_reconnect_outlasts_the_loading_of_a_character()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let finish = |settings: &mut SettingsState| -> Result<(), Box<dyn std::error::Error>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while settings.local_preference_writes_pending() {
            if Instant::now() >= deadline {
                return Err("the options did not settle".into());
            }
            let _ = settings.poll_background_save();
            std::thread::yield_now();
        }
        Ok(())
    };
    let folder = tempfile::tempdir()?;
    let base = folder.path().join("preferences.json");
    let own = PreferenceStore::character_path(&base, [1; 16]);
    PreferenceStore::export_to(&ReferencePreferences::default(), &base)?;
    let mut settings = SettingsState::new(Some(base.clone()));
    settings.select_character(Some([1; 16]));
    settings.select_character(None);
    settings.use_background_preferences();
    settings.pick_auto_reconnect(true);
    finish(&mut settings)?;
    settings.select_character(Some([1; 16]));
    finish(&mut settings)?;
    assert!(settings.preferences.game_window.auto_reconnect);
    let saved = PreferenceStore::read_transfer(&own)?;
    assert!(saved.game_window.auto_reconnect, "and it is saved");
    // An untouched list leaves a character its own choice, whatever the list shows.
    let other = PreferenceStore::character_path(&base, [2; 16]);
    PreferenceStore::export_to(&ReferencePreferences::default(), &other)?;
    settings.select_character(None);
    finish(&mut settings)?;
    assert!(settings.preferences.game_window.auto_reconnect);
    settings.select_character(Some([2; 16]));
    finish(&mut settings)?;
    assert!(!settings.preferences.game_window.auto_reconnect);
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn leaving_character_reports_its_failed_mark_save() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let folder = tempfile::tempdir()?;
    let base = folder.path().join("preferences.json");
    let identity = [1; 16];
    let mut settings = SettingsState::new(Some(base.clone()));
    settings.select_character(Some(identity));
    std::fs::write(PreferenceStore::character_path(&base, identity), "damaged")?;
    settings.apply_minimap_marks_in_background(settings.preferences.clone());
    settings.select_character(None);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = settings.poll_background_save();
        if settings.feedback.contains("could not save") {
            return Ok(());
        }
        std::thread::yield_now();
    }
    Err("the outgoing preference save error was lost".into())
}
