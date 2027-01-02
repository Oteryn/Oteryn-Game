//! Public preference types shared by the native frontends.
pub use super::feature_local_reference_preferences::settings::{
    ArcLayout, ArcPreferences, BASIC_GROUPS, BasicOptions, ChordUse, ControlPreferences,
    CustomAction, FIXED_PIXEL_FONT_PROPERTY, FramePacer, FramePreferences, GraphicsPreferences,
    HelpTopic, HoverTooltip, InterfaceTheme, MiscellaneousPreferences, MousePreset, MouseScheme,
    MovementKeys, ObjectTarget, PerformancePacer, PerformanceSettings, PreferenceBinding,
    PreferenceInput, PreferenceStore, ReferencePreferences, RotationModifier, SHORTCUTS,
    ScreenshotPreferences, SettingsPage, SettingsState, ShortcutEdit, SpecialAction,
    StashFilterPreferences, TooltipTarget, TrackerOrder, TrackerSort, UtilityAction,
    VipListPreferences, VipSort, WINDOW_ACTIONS, default_custom_hotkeys, fit_ui_scale, help,
    help_text, preference_bindings, rescale_ui_rect, scale_ui_rect, screenshot,
};
pub use super::feature_local_spell_action_bar::view::{
    BarAction, BarDock, BarGesture, BarLayout, CursorPlace, ItemUseMode, SpellAim,
};

/// Persisted passive names are stable. Readers map unrecognized names to `Unknown`
/// so the surrounding slot, profile and preferences still load.
pub use super::feature_local_spell_action_bar::view::PassiveAbility;

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn gift_of_life_unknown_passive_preserves_saved_preferences()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("preferences.json");
        let mut record = serde_json::to_value(ReferencePreferences {
            hud_mana: false,
            ..Default::default()
        })?;
        let unknown = serde_json::json!({"kind":"Passive","ability":"SomeFuturePassive"});
        let legacy = serde_json::json!({"kind":"Passive","ability":"Harmony"});
        let chord = serde_json::json!({"kind":"passive_status","ability":"SomeFuturePassive"});
        record["bar_actions"] = serde_json::json!({"0": unknown, "1": legacy});
        record["hotkey_profiles"]["Other"] = record["keybindings"].clone();
        record["bar_action_profiles"] = serde_json::json!({"Other": {"0": unknown, "1": legacy}});
        record["custom_hotkeys"]["SUPER+ALT+F12"] = chord.clone();
        record["custom_hotkey_profiles"] = serde_json::json!({"Other": {"SUPER+ALT+F12": chord}});
        std::fs::write(&path, serde_json::to_vec(&record)?)?;
        let mut store = PreferenceStore::load(path.clone())?;
        let prefs = store.preferences();
        assert!(!prefs.hud_mana);
        let decoded = serde_json::to_value(prefs)?;
        for slots in [
            &decoded["bar_actions"],
            &decoded["bar_action_profiles"]["Other"],
        ] {
            assert_eq!(
                slots["0"],
                serde_json::json!({"kind":"Passive","ability":"Unknown"})
            );
            assert_eq!(slots["1"], legacy);
        }
        for bindings in [
            &decoded["custom_hotkeys"],
            &decoded["custom_hotkey_profiles"]["Other"],
        ] {
            assert_eq!(bindings["SUPER+ALT+F12"]["ability"], "Unknown");
        }
        let mut edited = store.preferences().clone();
        edited.hud_mana = true;
        store.apply(edited)?;
        let reloaded = PreferenceStore::load(path)?;
        let mut expected = decoded;
        expected["hud_mana"] = serde_json::json!(true);
        assert_eq!(serde_json::to_value(reloaded.preferences())?, expected);
        Ok(())
    }

    #[test]
    fn gift_of_life_saved_identity_round_trips_with_legacy_passives()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("export.json");
        let mut record = serde_json::to_value(ReferencePreferences::default())?;
        let slots = serde_json::json!({
            "0":{"kind":"Passive","ability":"GiftOfLife"},
            "1":{"kind":"Passive","ability":"BattleInstinct"},
            "2":{"kind":"Passive","ability":"Harmony"},
            "3":{"kind":"Passive","ability":"Serene"}
        });
        let bindings =
            serde_json::json!({"SUPER+ALT+F12":{"kind":"passive_status","ability":"GiftOfLife"}});
        record["bar_actions"] = slots.clone();
        record["custom_hotkeys"] = bindings.clone();
        record["hotkey_profiles"]["Other"] = record["keybindings"].clone();
        record["bar_action_profiles"] = serde_json::json!({"Other": slots});
        record["custom_hotkey_profiles"] = serde_json::json!({"Other": bindings});
        std::fs::write(&path, serde_json::to_vec(&record)?)?;
        let mut settings = SettingsState::new(Some(dir.path().join("settings.json")));
        settings.import_from(&path)?;
        let exported = dir.path().join("exported.json");
        settings.export_to(&exported)?;
        let decoded = serde_json::to_value(PreferenceStore::load(exported)?.preferences())?;
        for map in [
            "bar_actions",
            "custom_hotkeys",
            "bar_action_profiles",
            "custom_hotkey_profiles",
        ] {
            assert_eq!(decoded[map], record[map]);
        }
        Ok(())
    }
    #[test]
    fn gift_of_life_sync_restart_profiles_character_and_backup()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let mut settings = SettingsState::new(Some(path.clone()));
        let (link, _, _) = super::super::play_channel();
        let gift: BarAction = serde_json::from_str(r#"{"kind":"Passive","ability":"GiftOfLife"}"#)?;
        assert!(link.assign_bar_action(0, gift.clone()));
        settings.sync_bar_actions(&link);
        settings = SettingsState::new(Some(path.clone()));
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        let mut profile = settings.preferences.clone();
        profile.save_hotkey_profile("Gift")?;
        settings.apply(profile);
        link.clear_bar_action(0);
        settings.sync_bar_actions(&link);
        assert!(settings.preferences.bar_actions.0.is_empty());
        assert!(link.assign_bar_action(
            0,
            BarAction::Passive {
                ability: PassiveAbility::Harmony,
            }
        ));
        let mut selected = settings.preferences.clone();
        selected.load_hotkey_profile("Gift")?;
        settings.apply(selected);
        // An accepted profile replacement wins over the earlier dirty slot edit.
        settings.sync_bar_actions(&link);
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        settings.select_character(Some([1; 16]));
        settings.sync_bar_actions(&link);
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        assert!(link.spell_slot_tooltips()[0].contains("Gift of Life"));
        settings.reset_defaults()?;
        settings.sync_bar_actions(&link);
        assert!(settings.preferences.bar_actions.0.is_empty());
        settings.restore_backup()?;
        settings.sync_bar_actions(&link);
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        settings.select_character(None);
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        settings.select_character(Some([1; 16]));
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        Ok(())
    }

    #[test]
    fn gift_of_life_preference_rebase_preserves_other_slot_and_failed_save_reports_error()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let mut writer = PreferenceStore::load(path.clone())?;
        let mut stale = PreferenceStore::load(path.clone())?;
        let gift: BarAction = serde_json::from_str(r#"{"kind":"Passive","ability":"GiftOfLife"}"#)?;
        let mut first = writer.preferences().clone();
        first.bar_actions.0.insert(0, gift.clone());
        writer.apply(first)?;
        let mut other = stale.preferences().clone();
        let harmony = BarAction::Passive {
            ability: PassiveAbility::Harmony,
        };
        other.bar_actions.0.insert(1, harmony.clone());
        stale.apply(other)?;
        let reloaded = PreferenceStore::load(path.clone())?;
        assert_eq!(reloaded.preferences().bar_actions.0.get(&0), Some(&gift));
        assert_eq!(reloaded.preferences().bar_actions.0.get(&1), Some(&harmony));
        let path = path.join("impossible.json");
        let mut settings = SettingsState::new(Some(path));
        let (link, _, _) = super::super::play_channel();
        assert!(link.assign_bar_action(0, gift.clone()));
        settings.sync_bar_actions(&link);
        assert_eq!(settings.preferences.bar_actions.0.get(&0), Some(&gift));
        assert!(
            settings.feedback.contains("could not save"),
            "{}",
            settings.feedback
        );
        Ok(())
    }
}
