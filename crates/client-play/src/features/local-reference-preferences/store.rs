//! Validated, atomic replacement of the native client's local preferences.
use super::ReferencePreferences;
use std::{
    io,
    path::{Path, PathBuf},
};

#[cfg(bevy_shell)]
type SaveResult = io::Result<Option<ReferencePreferences>>;
#[cfg(bevy_shell)]
type Save = Box<dyn FnOnce(PathBuf, bool) -> SaveResult + Send>;
#[cfg(bevy_shell)]
type Complete = Box<dyn FnOnce(bool) + Send>;
/// The newest write that waits while the writer is full; a later one supersedes it and takes
/// over its completions and its request to recover a malformed file.
#[cfg(bevy_shell)]
type NewestSave = std::sync::Arc<std::sync::Mutex<Option<(Save, bool, Vec<Complete>)>>>;
#[cfg(bevy_shell)]
#[path = "store/background.rs"]
mod background;
#[path = "store/item_keys.rs"]
mod item_keys;
#[path = "store/publication.rs"]
mod publication;
#[path = "store/rebase.rs"]
mod rebase;

pub(super) enum Replacement {
    Import(PathBuf),
    Set(Box<ReferencePreferences>),
    Restore,
}

pub struct PreferenceStore {
    path: PathBuf,
    preferences: ReferencePreferences,
    #[cfg(bevy_shell)]
    save_task: Option<bevy_tasks::Task<Vec<SaveResult>>>,
    #[cfg(bevy_shell)]
    replacing: bool,
    #[cfg(bevy_shell)]
    queued: usize,
    #[cfg(bevy_shell)]
    newest: NewestSave,
    /// The pending task reads these options; it has not applied any yet.
    #[cfg(bevy_shell)]
    loading: bool,
    #[cfg(bevy_shell)]
    deferred_impact_records: Option<[u32; 2]>,
    #[cfg(bevy_shell)]
    retry_impact_at: Option<std::time::Instant>,
    #[cfg(bevy_shell)]
    io_baseline: Option<std::sync::Arc<std::sync::Mutex<ReferencePreferences>>>,
}

impl PreferenceStore {
    pub fn character_path(base: &Path, identity: [u8; 16]) -> PathBuf {
        let name: String = identity.iter().map(|byte| format!("{byte:02x}")).collect();
        base.with_extension("characters")
            .join(format!("{name}.json"))
    }

    /// Read a portable settings file with the same validation as local storage.
    pub fn read_transfer(path: &Path) -> io::Result<ReferencePreferences> {
        Self::decode_transfer(&Self::transfer_bytes(path)?)
    }

    fn transfer_bytes(path: &Path) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut bytes = Vec::new();
        let read = || {
            std::fs::File::open(path)?
                .take((1 << 20) + 1)
                .read_to_end(&mut bytes)
        };
        #[cfg(bevy_shell)]
        crate::play_trace::timed("settings_read", read)?;
        #[cfg(not(bevy_shell))]
        {
            let mut read = read;
            read()?;
        }
        if bytes.len() > 1 << 20 {
            return Err(io::Error::other(tr!("Settings file exceeds 1 MiB")));
        }
        Ok(bytes)
    }

    fn decode_transfer(bytes: &[u8]) -> io::Result<ReferencePreferences> {
        let mut document: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if let Some(fields) = document.as_object_mut()
            && fields.get("hotkey_profiles").is_some_and(|value| {
                value
                    .get("presets")
                    .is_some_and(serde_json::Value::is_object)
                    && value
                        .get("selected")
                        .is_some_and(serde_json::Value::is_string)
                    && value
                        .get("chat_on")
                        .is_some_and(serde_json::Value::is_boolean)
            })
        {
            if fields.contains_key("hotkey_contexts") {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Conflicting hotkey context formats",
                ));
            }
            if let Some(contexts) = fields.remove("hotkey_profiles") {
                fields.insert("hotkey_contexts".into(), contexts);
            }
        }
        // The single visibility setting in older files applied to both HUD regions.
        if let Some(fields) = document.as_object_mut() {
            match (
                fields.get("status_panel_visible"),
                fields.get("status_bar_visible"),
            ) {
                (Some(panel), None) => {
                    fields.insert("status_bar_visible".into(), panel.clone());
                }
                (None, Some(bar)) => {
                    fields.insert("status_panel_visible".into(), bar.clone());
                }
                _ => {}
            }
        }
        let legacy = document
            .as_object()
            .is_some_and(|fields| !fields.contains_key("custom_hotkeys"));
        if legacy {
            document["custom_hotkeys"] = serde_json::json!({});
        }
        item_keys::Operation::Load.apply(&mut document)?;
        let mut preferences: ReferencePreferences = serde_json::from_value(document)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if legacy {
            for (chord, action) in super::custom_actions::default_custom_hotkeys() {
                let _ = preferences.assign_custom_hotkey(&chord, action);
            }
        }
        preferences.upgrade_schema();
        for list in &mut preferences.battle_lists {
            list.drop_old_filters();
        }
        preferences
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        preferences.reconcile_controls(None);
        Ok(preferences)
    }

    /// Exports never replace existing files, including the active preferences.
    pub fn export_to(preferences: &ReferencePreferences, path: &Path) -> io::Result<()> {
        use std::io::Write;
        let bytes = Self::serialized(preferences)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        let write = || {
            file.write_all(&bytes)
                .and_then(|()| file.sync_all())
                .map(|()| bytes.len())
        };
        #[cfg(bevy_shell)]
        let result = crate::play_trace::timed("settings_write_sync", write);
        #[cfg(not(bevy_shell))]
        let result = {
            let mut write = write;
            write()
        };
        if let Err(error) = result {
            let _ = std::fs::remove_file(path);
            return Err(error);
        }
        Ok(())
    }

    fn serialized(preferences: &ReferencePreferences) -> io::Result<Vec<u8>> {
        preferences.validate().map_err(io::Error::other)?;
        let mut document = serde_json::to_value(preferences).map_err(io::Error::other)?;
        item_keys::Operation::Save.apply(&mut document)?;
        let bytes = serde_json::to_vec_pretty(&document).map_err(io::Error::other)?;
        if bytes.len() > 1 << 20 {
            return Err(io::Error::other(tr!("Settings file exceeds 1 MiB")));
        }
        Ok(bytes)
    }

    pub fn backup_path(&self) -> PathBuf {
        let pending = self.path.with_added_extension("pending-backup");
        if pending.is_file() {
            return pending;
        }
        Self::ordered_snapshots(&self.path)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, path)| path)
            .find(|path| Self::read_transfer(path).is_ok())
            .unwrap_or_else(|| self.path.with_extension("backup.json"))
    }

    pub fn defaults(path: PathBuf) -> Self {
        Self {
            path,
            preferences: ReferencePreferences::default(),
            #[cfg(bevy_shell)]
            save_task: None,
            #[cfg(bevy_shell)]
            replacing: false,
            #[cfg(bevy_shell)]
            queued: 0,
            #[cfg(bevy_shell)]
            newest: Default::default(),
            #[cfg(bevy_shell)]
            loading: false,
            #[cfg(bevy_shell)]
            deferred_impact_records: None,
            #[cfg(bevy_shell)]
            retry_impact_at: None,
            #[cfg(bevy_shell)]
            io_baseline: None,
        }
    }

    pub fn load(path: PathBuf) -> io::Result<Self> {
        let preferences = match Self::read_transfer(&path) {
            Ok(preferences) => preferences,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                ReferencePreferences::default()
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            preferences,
            #[cfg(bevy_shell)]
            save_task: None,
            #[cfg(bevy_shell)]
            replacing: false,
            #[cfg(bevy_shell)]
            queued: 0,
            #[cfg(bevy_shell)]
            newest: Default::default(),
            #[cfg(bevy_shell)]
            loading: false,
            #[cfg(bevy_shell)]
            deferred_impact_records: None,
            #[cfg(bevy_shell)]
            retry_impact_at: None,
            #[cfg(bevy_shell)]
            io_baseline: None,
        })
    }

    /// The file of the character, or the local defaults while the character has none.
    pub(crate) fn load_for_character(base: &Path, identity: [u8; 16]) -> io::Result<Self> {
        let selected = Self::character_path(base, identity);
        Self::load(if selected.exists() {
            selected
        } else {
            base.to_owned()
        })
    }

    pub fn preferences(&self) -> &ReferencePreferences {
        &self.preferences
    }

    pub fn path() -> Option<PathBuf> {
        Self::configuration_path("client-preferences.json")
    }

    /// Shared native configuration location; explicit host paths bypass this default.
    pub(crate) fn configuration_path(filename: &str) -> Option<PathBuf> {
        let platform = if cfg!(windows) {
            ConfigurationPlatform::Windows
        } else if cfg!(target_os = "macos") {
            ConfigurationPlatform::MacOs
        } else {
            ConfigurationPlatform::Unix
        };
        configuration_path_for(
            platform,
            filename,
            |name| std::env::var_os(name),
            |path| {
                // Keep an inaccessible file selected so the loader reports its error.
                path.try_exists().unwrap_or(true)
            },
        )
    }
}

#[cfg(bevy_shell)]
impl Drop for PreferenceStore {
    fn drop(&mut self) {
        // No further submissions can arrive. Chain the one coalesced save before detaching.
        self.queued = 0;
        if let Err(error) = self.flush_impact_records() {
            eprintln!("Could not save impact records: {error}");
        }
        if let Some(task) = self.save_task.take() {
            bevy_tasks::IoTaskPool::get()
                .spawn(async move {
                    for error in task.await.into_iter().filter_map(Result::err) {
                        eprintln!("Could not save preferences: {error}");
                    }
                })
                .detach();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConfigurationPlatform {
    Windows,
    MacOs,
    Unix,
}

fn configuration_path_for(
    platform: ConfigurationPlatform,
    filename: &str,
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let home = || lookup("HOME").map(PathBuf::from);
    let unix_root = || {
        lookup("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|root| root.join(".config")))
    };
    let root = match platform {
        ConfigurationPlatform::Windows => lookup("LOCALAPPDATA").map(PathBuf::from),
        ConfigurationPlatform::MacOs => home().map(|root| root.join("Library/Application Support")),
        ConfigurationPlatform::Unix => unix_root(),
    };
    let preferred = root.map(|root| root.join("Oteryn").join(filename));
    // Existing macOS clients used the Unix path. Prefer the native file once one exists,
    // otherwise retain an existing legacy file without copying or changing its schema.
    if platform == ConfigurationPlatform::MacOs
        && preferred.as_ref().is_none_or(|path| !exists(path))
        && let Some(legacy) = unix_root()
            .map(|root| root.join("Oteryn").join(filename))
            .filter(|path| exists(path))
    {
        return Some(legacy);
    }
    preferred
}

#[cfg(any(test, feature = "test-support"))]
mod merge_compatibility {
    use super::*;
    #[test]
    fn rich_options_profiles_load_after_context_extraction()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("clientgap-profile-merge.json");
        let mut preferences = ReferencePreferences::default();
        preferences.rebind("0009-highscores-open", "ALT+H")?;
        preferences.add_hotkey_profile("Merge compatibility")?;
        let mut old = serde_json::to_value(&preferences)?;
        let fields = old.as_object_mut().ok_or("preference object")?;
        let contexts = fields.remove("hotkey_contexts").ok_or("contexts")?;
        fields.insert("hotkey_profiles".into(), contexts);
        std::fs::write(&path, serde_json::to_vec(&old)?)?;
        assert_eq!(PreferenceStore::read_transfer(&path)?, preferences);
        std::fs::remove_file(path)?;
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
mod legacy_chords {
    use super::*;
    #[test]
    fn legacy_defaults_preserve_primary_secondary_and_action_bar_chords()
    -> Result<(), Box<dyn std::error::Error>> {
        for (field, value, chord) in [
            (
                "keybindings",
                serde_json::json!({"0009-highscores-open":"ALT+H", "local-spell-action-bar-spell-1":"CTRL+H"}),
                "CTRL+H",
            ),
            (
                "secondary_keybindings",
                serde_json::json!({"0009-highscores-open":"CTRL+O"}),
                "CTRL+O",
            ),
            ("action_keys", serde_json::json!({"0":"CTRL+E"}), "CTRL+E"),
        ] {
            let fixture = crate::play::screenshot::TestDir::new()?;
            let path = fixture.join(format!("legacy-chords-{field}.json"));
            let mut doc = serde_json::to_value(ReferencePreferences::default())?;
            doc.as_object_mut()
                .ok_or("object")?
                .remove("custom_hotkeys");
            doc[field] = value.clone();
            std::fs::write(&path, serde_json::to_vec(&doc)?)?;
            let loaded = PreferenceStore::read_transfer(&path);
            std::fs::remove_file(&path)?;
            let loaded = loaded?;
            assert!(!loaded.custom_hotkeys.contains_key(chord));
            assert_eq!(serde_json::to_value(&loaded)?[field], value);
            assert_eq!(loaded.custom_hotkeys.len(), 14);
        }
        Ok(())
    }

    /// The Help channel moves to Ctrl+H, unless the player put something else on these keys; a
    /// player's own Ctrl+B keeps the battle list on its earlier key.
    #[test]
    fn saved_default_chords_follow_otclient_and_the_players_own_stay()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::super::{CustomAction, UtilityAction};
        let utility = |action| CustomAction::Utility { action };
        for own in [false, true] {
            let fixture = crate::play::screenshot::TestDir::new()?;
            let path = fixture.join("chords-before-v2.json");
            let mut doc = serde_json::to_value(ReferencePreferences::default())?;
            doc["schema_version"] = 1.into();
            let hotkeys = doc["custom_hotkeys"].as_object_mut().ok_or("hotkeys")?;
            hotkeys.remove("CTRL+ALT+SHIFT+G");
            hotkeys.insert(
                "CTRL+T".into(),
                serde_json::json!({"kind": "utility", "action": "open_help_channel"}),
            );
            hotkeys.insert(
                "CTRL+H".into(),
                if own {
                    serde_json::json!({"kind": "text", "text": "hi", "send": false})
                } else {
                    serde_json::json!({"kind": "utility", "action": "toggle_lens_help"})
                },
            );
            if own {
                doc["keybindings"] = serde_json::json!({
                    "0151-daily-boost-open": "ALT+H",
                    "0009-highscores-open": "CTRL+B",
                });
            }
            std::fs::write(&path, serde_json::to_vec(&doc)?)?;
            let loaded = PreferenceStore::read_transfer(&path);
            std::fs::remove_file(&path)?;
            let loaded = loaded?;
            let help = utility(UtilityAction::OpenHelpChannel);
            let chord = if own { "CTRL+T" } else { "CTRL+H" };
            assert_eq!(loaded.custom_hotkeys.get(chord), Some(&help), "{chord}");
            assert_eq!(loaded.custom_hotkeys.contains_key("CTRL+T"), own);
            let lens = loaded.custom_hotkeys.get("CTRL+ALT+SHIFT+G");
            assert_eq!(
                lens,
                (!own)
                    .then(|| utility(UtilityAction::ToggleLensHelp))
                    .as_ref()
            );
            let bindings = crate::play::preference_bindings()?;
            let battle = bindings
                .iter()
                .find(|binding| binding.id == "0017-battle-toggle")
                .ok_or("battle")?;
            assert_eq!(
                loaded.binding_chord(battle),
                if own { "ALT+B" } else { "CTRL+B" }
            );
        }
        Ok(())
    }

    /// A profile saved before the Global Prey/VIP/skills/options/server-messages/manual-sort
    /// defaults gains each of those chords once, unless the player already uses the chord.
    #[test]
    fn saved_custom_profiles_gain_unused_global_chords_once_without_overriding_the_player()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::super::{CustomAction, UtilityAction};
        let text = |text: &str| CustomAction::Text {
            text: text.into(),
            send: false,
        };
        let utility = |action| CustomAction::Utility { action };
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("global-chords-upgrade.json");
        let mut doc = serde_json::to_value(ReferencePreferences::default())?;
        let fields = doc.as_object_mut().ok_or("object")?;
        fields.remove("schema_version");
        fields.insert(
            "custom_hotkeys".into(),
            serde_json::json!({
                "CTRL+Y": {"kind": "text", "text": "hi", "send": false},
                "F5": {"kind": "utility", "action": "show_prey"},
            }),
        );
        fields.insert(
            "keybindings".into(),
            serde_json::json!({"0009-highscores-open": "CTRL+K"}),
        );
        // Paladin was saved without a custom map; its own bindings hold Ctrl+K.
        fields.insert(
            "hotkey_profiles".into(),
            serde_json::json!({"Knight": {}, "Paladin": {"0009-highscores-open": "CTRL+K"}}),
        );
        fields.insert(
            "custom_hotkey_profiles".into(),
            serde_json::json!({"Knight": {"CTRL+P": {"kind": "text", "text": "exura", "send": true}}}),
        );
        std::fs::write(&path, serde_json::to_vec(&doc)?)?;
        let mut store = PreferenceStore::load(path.clone());
        let loaded = store
            .as_ref()
            .map(|store| store.preferences().clone())
            .map_err(|error| error.to_string());
        let upgraded = loaded.clone()?;
        let hotkeys = &upgraded.custom_hotkeys;
        assert_eq!(hotkeys.get("CTRL+Y"), Some(&text("hi")));
        assert_eq!(hotkeys.get("F5"), Some(&utility(UtilityAction::ShowPrey)));
        assert!(!hotkeys.contains_key("CTRL+K"));
        for (chord, action) in [
            ("CTRL+M", UtilityAction::ToggleServerMessages),
            ("CTRL+P", UtilityAction::ToggleVipWidget),
            ("ALT+S", UtilityAction::ToggleSkillsWidget),
            ("SHIFT+S", UtilityAction::ToggleManualSortMode),
        ] {
            assert_eq!(hotkeys.get(chord), Some(&utility(action)), "{chord}");
        }
        assert_eq!(hotkeys.len(), 9);
        let knight = upgraded
            .custom_hotkey_profiles
            .get("Knight")
            .ok_or("Knight profile")?;
        assert_eq!(
            knight.get("CTRL+P"),
            Some(&CustomAction::Text {
                text: "exura".into(),
                send: true
            })
        );
        for (chord, action) in [
            ("CTRL+M", UtilityAction::ToggleServerMessages),
            ("CTRL+Y", UtilityAction::ShowPrey),
            ("ALT+S", UtilityAction::ToggleSkillsWidget),
            ("CTRL+K", UtilityAction::ShowOptionsHotkeys),
            ("SHIFT+S", UtilityAction::ToggleManualSortMode),
        ] {
            assert_eq!(knight.get(chord), Some(&utility(action)), "Knight {chord}");
        }
        let mut paladin = upgraded.clone();
        paladin.load_hotkey_profile("Paladin")?;
        for (chord, action) in [
            ("CTRL+M", UtilityAction::ToggleServerMessages),
            ("CTRL+Y", UtilityAction::ShowPrey),
            ("CTRL+P", UtilityAction::ToggleVipWidget),
            ("ALT+S", UtilityAction::ToggleSkillsWidget),
            ("SHIFT+S", UtilityAction::ToggleManualSortMode),
        ] {
            assert_eq!(
                paladin.custom_hotkeys.get(chord),
                Some(&utility(action)),
                "Paladin {chord}"
            );
        }
        assert_eq!(
            paladin.custom_hotkeys.len(),
            8,
            "Ctrl+K stays the profile's"
        );
        // The upgrade runs once: a chord the player removes afterwards stays removed.
        let mut edited = upgraded;
        edited.custom_hotkeys.remove("CTRL+P");
        let saved = store.as_mut().map(|store| store.apply(edited));
        let reloaded = PreferenceStore::load(path.clone()).map(|store| store.preferences().clone());
        std::fs::remove_file(&path)?;
        saved.map_err(|error| error.to_string())??;
        let reloaded = reloaded?;
        assert!(!reloaded.custom_hotkeys.contains_key("CTRL+P"));
        assert_eq!(reloaded.custom_hotkeys.len(), 8);
        Ok(())
    }

    /// Writes the current defaults changed by `edit` as a version 1 file and reads it.
    fn read_version_1(
        edit: impl FnOnce(&mut serde_json::Value),
    ) -> Result<ReferencePreferences, Box<dyn std::error::Error>> {
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("version-1.json");
        let mut doc = serde_json::to_value(ReferencePreferences::default())?;
        doc["schema_version"] = 1.into();
        for (field, old) in [
            ("expiry_containers", false),
            ("expiry_inventory", false),
            ("highlight_mouse_target", false),
            ("animated_cursor", false),
            ("system_cursor", true),
            ("health_circle", false),
        ] {
            doc[field] = old.into();
        }
        doc["status_bar_style"] = 0.into();
        doc["skills_layout"]["combat_groups"] = 0.into();
        doc["arcs"]["health"] = false.into();
        doc["arcs"]["mana"] = false.into();
        doc["arcs"]["opacity"] = 85.into();
        doc["game_window"]["hotkey_messages"] = true.into();
        for row in doc["bar_layout"]["rows"].as_array_mut().ok_or("bar rows")? {
            row["locked"] = true.into();
        }
        edit(&mut doc);
        std::fs::write(&path, serde_json::to_vec(&doc)?)?;
        let loaded = PreferenceStore::read_transfer(&path);
        std::fs::remove_file(&path)?;
        Ok(loaded?)
    }

    #[test]
    fn stored_copies_of_the_old_defaults_get_the_new_ones() -> Result<(), Box<dyn std::error::Error>>
    {
        assert_eq!(read_version_1(|_| ())?, ReferencePreferences::default());
        Ok(())
    }

    #[test]
    fn own_choices_of_an_old_file_stay() -> Result<(), Box<dyn std::error::Error>> {
        let kept = read_version_1(|doc| {
            doc["status_bar_style"] = 2.into();
            doc["system_cursor"] = false.into();
            doc["large_cursor"] = true.into();
            doc["arcs"]["mana"] = true.into();
            doc["arcs"]["opacity"] = 60.into();
            doc["skills_layout"]["combat_groups"] = 2.into();
        })?;
        assert_eq!(kept.status_bar_style, 2);
        assert!(kept.large_cursor && !kept.animated_cursor && !kept.system_cursor);
        assert!(!kept.arcs.health && kept.arcs.mana);
        assert_eq!(kept.arcs.opacity, 60);
        assert_eq!(kept.skills_layout.combat_groups, 2);
        // A choice made after the upgrade is never changed again.
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("version-2.json");
        let mut store = PreferenceStore::defaults(path.clone());
        let mut own = kept;
        own.expiry_inventory = false;
        own.bar_layout.rows[0].locked = true;
        store.apply(own.clone())?;
        let reloaded = PreferenceStore::load(path.clone())?;
        std::fs::remove_file(path)?;
        assert_eq!(reloaded.preferences(), &own);
        Ok(())
    }

    #[test]
    fn an_own_f1_key_keeps_the_old_digit_of_the_first_slot()
    -> Result<(), Box<dyn std::error::Error>> {
        const FIRST: &str = "local-spell-action-bar-spell-1";
        const SECOND: &str = "local-spell-action-bar-spell-2";
        let text = serde_json::json!({"kind": "text", "text": "hi", "send": true});
        for (field, value) in [
            ("custom_hotkeys", serde_json::json!({ "F1": text })),
            ("action_keys", serde_json::json!({"7": "F1"})),
            (
                "keybindings",
                serde_json::json!({"0009-highscores-open": "F1"}),
            ),
        ] {
            let kept = read_version_1(|doc| doc[field] = value.clone())?;
            assert_eq!(
                kept.keybindings.get(FIRST).map(String::as_str),
                Some("1"),
                "{field}"
            );
            assert!(!kept.keybindings.contains_key(SECOND), "{field}");
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
mod native_configuration_path_tests {
    use super::*;
    use std::ffi::OsString;

    fn lookup(name: &str) -> Option<OsString> {
        match name {
            "LOCALAPPDATA" => Some("/windows/local".into()),
            "HOME" => Some("/users/player".into()),
            "XDG_CONFIG_HOME" => Some("/xdg/config".into()),
            _ => None,
        }
    }

    #[test]
    fn default_files_use_the_native_platform_configuration_directory() {
        for (platform, expected) in [
            (
                ConfigurationPlatform::Windows,
                "/windows/local/Oteryn/client-preferences.json",
            ),
            (
                ConfigurationPlatform::MacOs,
                "/users/player/Library/Application Support/Oteryn/client-preferences.json",
            ),
            (
                ConfigurationPlatform::Unix,
                "/xdg/config/Oteryn/client-preferences.json",
            ),
        ] {
            assert_eq!(
                configuration_path_for(platform, "client-preferences.json", lookup, |_| false),
                Some(PathBuf::from(expected))
            );
        }
        assert_eq!(
            configuration_path_for(
                ConfigurationPlatform::Unix,
                "client-preferences.json",
                |name| (name == "HOME").then(|| "/users/player".into()),
                |_| false
            ),
            Some(PathBuf::from(
                "/users/player/.config/Oteryn/client-preferences.json"
            ))
        );
        assert_eq!(
            configuration_path_for(
                ConfigurationPlatform::Unix,
                "client-preferences.json",
                |_| None,
                |_| false
            ),
            None
        );
    }

    #[test]
    fn existing_macos_login_file_is_retained_until_the_native_file_exists() {
        let legacy = PathBuf::from("/xdg/config/Oteryn/native-login.json");
        let native =
            PathBuf::from("/users/player/Library/Application Support/Oteryn/native-login.json");
        assert_eq!(
            configuration_path_for(
                ConfigurationPlatform::MacOs,
                "native-login.json",
                lookup,
                |path| path == legacy
            ),
            Some(legacy.clone())
        );
        assert_eq!(
            configuration_path_for(
                ConfigurationPlatform::MacOs,
                "native-login.json",
                lookup,
                |path| path == legacy || path == native
            ),
            Some(native)
        );
    }
}

include!("store/size_limit_tests.rs");

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[path = "store/background_tests.rs"]
mod background_tests;
