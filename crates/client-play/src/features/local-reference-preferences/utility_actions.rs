//! Utility actions a player can assign to a custom hotkey. Each runs an existing client behaviour.
use super::{
    CustomAction, PreferenceBinding, PreferenceError, ReferencePreferences, SettingsPage,
    SettingsState,
};
use crate::play::PlayLink;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UtilityAction {
    ToggleCreatureHuds,
    ToggleFpsLagIndicator,
    ToggleDiagnosticsOverlay,
    ToggleSound,
    ToggleFullscreen,
    NextHotkeyPreset,
    ClearOldestMessage,
    ShowIgnoreList,
    ToggleServerMessages,
    ChangeCharacter,
    BugReport,
    QuickLootArea,
    CloseCurrentChannel,
    NextChannel,
    OpenChannelList,
    OpenHelpChannel,
    PreviousChannel,
    ToggleLensHelp,
    ShowPrey,
    ToggleVipWidget,
    ToggleSkillsWidget,
    ShowOptionsHotkeys,
    ToggleManualSortMode,
}

impl UtilityAction {
    pub const ALL: [Self; 23] = [
        Self::ToggleCreatureHuds,
        Self::ToggleFpsLagIndicator,
        Self::ToggleDiagnosticsOverlay,
        Self::ToggleSound,
        Self::ToggleFullscreen,
        Self::NextHotkeyPreset,
        Self::ClearOldestMessage,
        Self::ShowIgnoreList,
        Self::ToggleServerMessages,
        Self::ChangeCharacter,
        Self::BugReport,
        Self::QuickLootArea,
        Self::CloseCurrentChannel,
        Self::NextChannel,
        Self::OpenChannelList,
        Self::OpenHelpChannel,
        Self::PreviousChannel,
        Self::ToggleLensHelp,
        Self::ShowPrey,
        Self::ToggleVipWidget,
        Self::ToggleSkillsWidget,
        Self::ShowOptionsHotkeys,
        Self::ToggleManualSortMode,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleCreatureHuds => "Utility: show or hide creature names and health bars",
            Self::ToggleFpsLagIndicator => "Utility: show or hide the FPS and lag indicator",
            Self::ToggleDiagnosticsOverlay => "Utility: show or hide the diagnostics overlay",
            Self::ToggleSound => "Utility: turn sound on or off",
            Self::ToggleFullscreen => "Utility: switch between fullscreen and a window",
            Self::NextHotkeyPreset => "Utility: next hotkey preset",
            Self::ClearOldestMessage => "Utility: clear the oldest chat message",
            Self::ShowIgnoreList => "Utility: show the ignore, whitelist and blacklist",
            Self::ToggleServerMessages => "Utility: show or hide server messages in the console",
            Self::ChangeCharacter => "Utility: log out to change character",
            Self::BugReport => "Utility: open the bug report",
            Self::QuickLootArea => "Utility: quick loot around the player",
            Self::CloseCurrentChannel => "Utility: close the current chat channel",
            Self::NextChannel => "Utility: next chat channel",
            Self::OpenChannelList => "Utility: show the chat channel list",
            Self::OpenHelpChannel => "Utility: open the Help channel",
            Self::PreviousChannel => "Utility: previous chat channel",
            Self::ToggleLensHelp => "Utility: show or hide the lens help",
            Self::ShowPrey => "Utility: show the Prey dialog",
            Self::ToggleVipWidget => "Utility: show or hide the VIP list",
            Self::ToggleSkillsWidget => "Utility: show or hide the skills window",
            Self::ShowOptionsHotkeys => "Utility: show the hotkey options",
            Self::ToggleManualSortMode => "Utility: use or stop manual container sort mode",
        }
    }
}

impl UtilityAction {
    /// The id of the action's row on the hotkey page.
    pub fn binding_id(self) -> &'static str {
        match self {
            Self::ToggleCreatureHuds => "utility-toggle-creature-huds",
            Self::ToggleFpsLagIndicator => "utility-toggle-fps-lag-indicator",
            Self::ToggleDiagnosticsOverlay => "utility-toggle-diagnostics-overlay",
            Self::ToggleSound => "utility-toggle-sound",
            Self::ToggleFullscreen => "utility-toggle-fullscreen",
            Self::NextHotkeyPreset => "utility-next-hotkey-preset",
            Self::ClearOldestMessage => "utility-clear-oldest-message",
            Self::ShowIgnoreList => "utility-show-ignore-list",
            Self::ToggleServerMessages => "utility-toggle-server-messages",
            Self::ChangeCharacter => "utility-change-character",
            Self::BugReport => "utility-bug-report",
            Self::QuickLootArea => "utility-quick-loot-area",
            Self::CloseCurrentChannel => "utility-close-current-channel",
            Self::NextChannel => "utility-next-channel",
            Self::OpenChannelList => "utility-open-channel-list",
            Self::OpenHelpChannel => "utility-open-help-channel",
            Self::PreviousChannel => "utility-previous-channel",
            Self::ToggleLensHelp => "utility-toggle-lens-help",
            Self::ShowPrey => "utility-show-prey",
            Self::ToggleVipWidget => "utility-toggle-vip-widget",
            Self::ToggleSkillsWidget => "utility-toggle-skills-widget",
            Self::ShowOptionsHotkeys => "utility-show-options-hotkeys",
            Self::ToggleManualSortMode => "utility-toggle-manual-sort-mode",
        }
    }

    pub(super) fn of_binding(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.binding_id() == id)
    }

    /// The rows have no registered chord: their first key is a custom hotkey.
    pub(super) fn bindings() -> impl Iterator<Item = PreferenceBinding> {
        Self::ALL.into_iter().map(|action| PreferenceBinding {
            id: action.binding_id(),
            default_chord: "",
        })
    }
}

impl PreferenceBinding {
    /// The first key a utility action has on a fresh profile, empty for none. `None` when the
    /// row is not a utility action.
    pub fn utility_default(&self) -> Option<String> {
        let action = CustomAction::Utility {
            action: UtilityAction::of_binding(self.id)?,
        };
        Some(
            super::default_custom_hotkeys()
                .into_iter()
                .find_map(|(chord, bound)| (bound == action).then_some(chord))
                .unwrap_or_default(),
        )
    }
}

impl ReferencePreferences {
    pub(super) fn utility_chord(&self, action: UtilityAction) -> &str {
        self.custom_hotkeys
            .iter()
            .find_map(|(chord, bound)| {
                matches!(bound, CustomAction::Utility { action: bound } if *bound == action)
                    .then_some(chord.as_str())
            })
            .unwrap_or("")
    }

    /// Gives the action this first key alone; an empty chord leaves it without one.
    pub(super) fn rebind_utility(
        &mut self,
        action: UtilityAction,
        chord: &str,
    ) -> Result<(), PreferenceError> {
        let action = CustomAction::Utility { action };
        let mut candidate = self.clone();
        candidate.custom_hotkeys.retain(|_, bound| *bound != action);
        if chord.trim().is_empty() {
            candidate.validate_bindings()?;
        } else {
            candidate.assign_custom_hotkey(chord, action)?;
        }
        *self = candidate;
        Ok(())
    }

    /// Every utility action gets its default first key back, unless another action holds it.
    pub fn restore_utility_keys(&mut self) {
        let own: Vec<_> = self
            .custom_hotkeys
            .iter()
            .filter(|(_, action)| matches!(action, CustomAction::Utility { .. }))
            .map(|(chord, action)| (chord.clone(), action.clone()))
            .collect();
        self.custom_hotkeys
            .retain(|_, action| !matches!(action, CustomAction::Utility { .. }));
        for (chord, action) in super::default_custom_hotkeys() {
            // Another hotkey preset may use the default key; the action then keeps its own key.
            if self.assign_custom_hotkey(&chord, action.clone()).is_err() {
                for (chord, _) in own.iter().filter(|(_, known)| *known == action) {
                    let _ = self.assign_custom_hotkey(chord, action.clone());
                }
            }
        }
    }

    pub fn toggle_creature_huds(&mut self) {
        self.creature_bars = !self.creature_bars;
        self.hud_names.fill(self.creature_bars);
        if let Some(show) = &mut self.hud_npc_names {
            *show = self.creature_bars;
        }
    }

    /// One switch for both readouts: any visible readout hides them, otherwise both show.
    pub fn toggle_fps_lag_indicator(&mut self) {
        let mut performance = self.render_performance();
        let show = !(performance.show_fps || performance.show_latency);
        performance.show_fps = show;
        performance.show_latency = show;
        self.foreground_fps = performance.foreground_fps;
        self.background_fps = performance.background_fps;
        self.frames = performance.into();
        self.performance = performance;
    }

    /// Select the next preset by name, wrapping after the last.
    pub fn next_hotkey_preset(&mut self) -> Result<(), PreferenceError> {
        let names: Vec<String> = self.hotkey_contexts.presets.keys().cloned().collect();
        let position = names
            .iter()
            .position(|name| *name == self.hotkey_contexts.selected)
            .ok_or(PreferenceError)?;
        let next = names
            .get((position + 1) % names.len())
            .ok_or(PreferenceError)?
            .clone();
        self.switch_hotkey_preset(&next)
    }

    /// Another preset, with the player's own choice about automatic chat switching kept.
    pub fn switch_hotkey_preset(&mut self, name: &str) -> Result<(), PreferenceError> {
        let manual = self.manual_hotkey_profile;
        self.select_hotkey_profile(name)?;
        self.manual_hotkey_profile = manual;
        Ok(())
    }
}

impl SettingsState {
    #[cfg(bevy_shell)]
    pub fn take_skills_toggles(&mut self, link: &PlayLink) -> usize {
        self.skills_toggles
            .drain(..)
            .filter(|session| session.as_ptr() == std::sync::Arc::as_ptr(&link.mailbox))
            .count()
    }

    /// Preference actions edit and persist the settings; the rest use the live session.
    pub fn run_utility(&mut self, link: &PlayLink, action: UtilityAction) -> bool {
        let mut preferences = self.preferences.clone();
        match action {
            UtilityAction::ToggleCreatureHuds => preferences.toggle_creature_huds(),
            UtilityAction::ToggleFpsLagIndicator => preferences.toggle_fps_lag_indicator(),
            UtilityAction::ToggleDiagnosticsOverlay => {
                preferences.diagnostics.overlay = !preferences.diagnostics.overlay;
            }
            UtilityAction::ToggleSound => preferences.audio.muted = !preferences.audio.muted,
            UtilityAction::ToggleFullscreen => {
                preferences.graphics.fullscreen = !preferences.graphics.fullscreen;
            }
            UtilityAction::NextHotkeyPreset => {
                if preferences.next_hotkey_preset().is_err() {
                    return false;
                }
            }
            UtilityAction::ShowOptionsHotkeys => {
                self.request_page(SettingsPage::Hotkeys);
                return true;
            }
            #[cfg(bevy_shell)]
            UtilityAction::ToggleSkillsWidget if link.uses_shared_frontend() => {
                self.skills_toggles
                    .push(std::sync::Arc::downgrade(&link.mailbox));
                return true;
            }
            UtilityAction::ToggleVipWidget => {
                if preferences.panel_visible("vip") || link.vip_is_open() {
                    preferences.visible_panels.retain(|panel| panel != "vip");
                    link.vip_close();
                } else {
                    preferences.visible_panels.push("vip".into());
                    link.utility_action(action);
                }
            }
            _ => return link.utility_action(action),
        }
        self.apply(preferences);
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
mod audit_tests {
    use super::*;
    #[test]
    fn indicator_toggle_and_basic_editor_update_rendered_performance()
    -> Result<(), Box<dyn std::error::Error>> {
        let (link, _, _) = crate::play::play_channel();
        let mut state = SettingsState::new(None);
        state.preferences.frames.foreground = 144;
        assert!(state.run_utility(&link, UtilityAction::ToggleFpsLagIndicator));
        let rendered = state.preferences.render_performance();
        assert!(!rendered.show_fps && !rendered.show_latency);
        assert_eq!(rendered.foreground_fps, 144);
        assert!(state.run_utility(&link, UtilityAction::ToggleFpsLagIndicator));
        assert!(state.preferences.render_performance().show_fps);
        state.preferences = ReferencePreferences::default();
        state.preferences.frames.show_fps = false;
        state.preferences.foreground_fps = 144;
        assert!(state.run_utility(&link, UtilityAction::ToggleFpsLagIndicator));
        assert_eq!(state.preferences.render_performance().foreground_fps, 0);
        state.preferences = ReferencePreferences::default();
        state.preferences.performance.foreground_fps = 240;
        state.preferences.performance.show_latency = false;
        let basic = super::super::BasicOptions::from(&state.preferences);
        state.apply_basic(&basic)?;
        assert_eq!(
            state.preferences.render_performance().foreground_fps,
            basic.foreground_fps
        );
        assert!(state.preferences.render_performance().show_latency);
        Ok(())
    }
}
