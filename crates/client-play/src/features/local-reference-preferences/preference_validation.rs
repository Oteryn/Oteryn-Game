use super::*;
impl ReferencePreferences {
    pub const MOUSE_PRESETS: [&'static str; 2] = ["Right-handed", "Left-handed"];

    /// The most characters the picker keeps pinned.
    pub const MAX_PINNED_CHARACTERS: usize = 256;

    /// More than the sidebar has: every button may be shown at once.
    pub const MAX_TOOLBAR_BUTTONS: usize = 128;

    pub const EFFECT_OPACITY_SLIDERS: [(&'static str, &'static str); 3] = [
        (
            "Own effects opacity %",
            "Opacity of your own effects: 0% hidden, 100% fully visible.",
        ),
        (
            "Other players' effects opacity %",
            "Opacity of other players' effects: 0% hidden, 100% fully visible.",
        ),
        (
            "Monster effects opacity %",
            "Opacity of monster effects: 0% hidden, 100% fully visible.",
        ),
    ];

    pub fn set_effect_opacity_slider(
        &mut self,
        index: usize,
        percent: i32,
    ) -> Result<(), PreferenceError> {
        if !(0..=100).contains(&percent) {
            return Err(PreferenceError);
        }
        let value = self.effect_opacity.get_mut(index).ok_or(PreferenceError)?;
        *value = percent as u8;
        Ok(())
    }

    pub fn set_mouse_preset(&mut self, index: usize) -> Result<(), PreferenceError> {
        if index >= Self::MOUSE_PRESETS.len() {
            return Err(PreferenceError);
        }
        self.swap_mouse_buttons = false;
        self.controls.mouse = if index == 1 {
            MousePreset::LeftHanded
        } else {
            MousePreset::Standard
        };
        Ok(())
    }

    pub fn validate(&self) -> Result<(), PreferenceError> {
        if self.outfit_presets.len() > 64
            || self.outfit_presets.iter().any(|(name, (fields, _))| {
                name.trim().is_empty()
                    || name.len() > 128
                    || name.chars().any(char::is_control)
                    || fields
                        .iter()
                        .any(|field| field.len() > 255 || field.chars().any(char::is_control))
            })
            || self.outfit_familiars.iter().any(|(name, key)| {
                !self.outfit_presets.contains_key(name)
                    || key.len() > 255
                    || key.chars().any(char::is_control)
            })
        {
            return Err(PreferenceError);
        }
        if !self.hud_layout.valid() || !self.graphics.valid() || !self.performance.valid() {
            return Err(PreferenceError);
        }
        if self
            .language_code
            .as_deref()
            .is_some_and(|code| oteryn_client_ui::localization::Language::from_code(code).is_none())
        {
            return Err(PreferenceError);
        }
        if !(1..=1000).contains(&self.console.line_limit) || !self.action_bar.valid() {
            return Err(PreferenceError);
        }
        if self.screenshots.backlog_frames > 10 {
            return Err(PreferenceError);
        }
        if self.active_battle_list >= self.battle_lists.len()
            || !self.bar_actions.valid()
            || !self.bar_layout.valid()
            || !self.action_keys.valid(self)
        {
            return Err(PreferenceError);
        }
        self.validate_bindings()?;
        if [
            &self.stash_filters.search,
            &self.stash_filters.category,
            &self.stash_filters.trader,
        ]
        .into_iter()
        .any(|value| value.len() > 128 || value.chars().any(char::is_control))
        {
            return Err(PreferenceError);
        }
        if !matches!(
            self.minimap_zoom,
            -8 | -4 | -2 | 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128
        ) {
            return Err(PreferenceError);
        }
        if self.boss_area_opacity > 100 {
            return Err(PreferenceError);
        }
        if self.audio_device.len() > 256 || self.audio_device.chars().any(char::is_control) {
            return Err(PreferenceError);
        }
        if self.effect_opacity.iter().any(|opacity| *opacity > 100) {
            return Err(PreferenceError);
        }
        if self.ambient_brightness > 100 {
            return Err(PreferenceError);
        }
        if self.foreground_fps > 500 || !(1..=500).contains(&self.background_fps) {
            return Err(PreferenceError);
        }
        self.validate_profiles()?;
        self.validate_status_order()?;
        if self.toolbar_order.as_ref().is_some_and(|ids| {
            ids.len() > Self::MAX_TOOLBAR_BUTTONS
                || ids
                    .iter()
                    .enumerate()
                    .any(|(i, id)| id.len() > 128 || ids[..i].contains(id))
        }) {
            return Err(PreferenceError);
        }
        let pins = &self.pinned_characters;
        if pins.len() > Self::MAX_PINNED_CHARACTERS
            || pins.iter().enumerate().any(|(i, id)| {
                id.is_empty()
                    || id.len() > 128
                    || id.chars().any(char::is_control)
                    || pins[..i].contains(id)
            })
        {
            return Err(PreferenceError);
        }
        if self.shortcut_order.len() > WINDOW_ACTIONS.len()
            || self.shortcut_order.iter().enumerate().any(|(i, id)| {
                !WINDOW_ACTIONS.iter().any(|(key, _)| key == id)
                    || self.shortcut_order[..i].contains(id)
            })
        {
            return Err(PreferenceError);
        }
        if self.game_window.loot_style > 2
            || self.crosshair_style > 2
            || self.game_window.upper_pane_height > 600
            || self.graphics.monitor > 32
            || self.tooltip_delay_ms > 3000
            || self.arc_opacity > 100
            || self.console.conversations.len() > 128
            || self
                .console
                .conversations
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 120 || s.contains('\0'))
            || !self.console.communication.valid()
            || self.gameplay.loot_click > 3
            || self.miscellaneous.character_sort_column > 4
            || !(10..=32).contains(&self.console_font_px)
            || !crate::play::feature_0017_attack::view::validate_lists(&self.battle_lists)
            || self.arc_distance > 80
            || !(1..=8).contains(&self.arc_size)
            || !(80..=200).contains(&self.interface_scale)
            || [self.creature_info_scale, self.speech_scale, self.value_scale]
                .iter()
                .any(|scale| !(50..=200).contains(scale))
            || !self.spellbook_filter.valid()
            || !self.archive_bindings.valid()
            || !self.frames.valid()
            || !self.screenshots.valid()
            || !self.arcs.valid()
            || !self.minimap.valid()
            || !shortcuts::valid(&self.shortcuts)
            || !self.controls.valid()
            || !self.skills_layout.valid()
            || !matches!(self.rotation_modifier.as_str(), "CTRL" | "ALT" | "SHIFT")
            || self.keyboard_delay_ms > 1000
            || self.hud_bounds[2] < 120
            || self.hud_bounds[3] < 24
            || self.hud_bounds.iter().any(|value| *value > 4096)
            || self.audio.battle_volumes.iter().any(|v| *v > 100)
            || self.audio.channel_volumes.iter().any(|v| *v > 100)
            || self.audio.ambient_volume > 100
            || self.audio.master_volume > 100
            || !(40..=180).contains(&self.ui_scale)
            || self.visible_panels.len() > PANEL_IDS.len()
            || self.visible_panels.iter().enumerate().any(|(index, id)| {
                PANEL_IDS.binary_search(&id.as_str()).is_err()
                    || self.visible_panels[..index].contains(id)
            })
        {
            return Err(PreferenceError);
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
mod audit_tests {
    use super::*;
    #[test]
    fn unlimited_foreground_frames_survive_store_apply_and_reload()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("unlimited-frame-limit.json");
        let mut store = super::super::PreferenceStore::defaults(path.clone());
        let mut preferences = ReferencePreferences::default();
        preferences.frames.foreground = 0;
        preferences.foreground_fps = 0;
        assert!(preferences.frames.valid());
        store.apply(preferences.clone())?;
        let loaded = super::super::PreferenceStore::load(path.clone())?;
        assert_eq!(loaded.preferences(), &preferences);
        assert_eq!(
            loaded.preferences().render_performance().interval(true),
            std::time::Duration::ZERO
        );
        preferences.foreground_fps = 501;
        assert!(store.apply(preferences).is_err());
        std::fs::remove_file(path)?;
        Ok(())
    }
}
