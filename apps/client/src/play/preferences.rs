//! Public preference types shared by the native frontends.
pub use super::feature_local_reference_preferences::settings::{
    ArcLayout, ArcPreferences, BASIC_GROUPS, BasicOptions, ControlPreferences, CustomAction,
    FIXED_PIXEL_FONT_PROPERTY, FramePacer, FramePreferences, GraphicsPreferences, HelpTopic,
    HoverTooltip, MiscellaneousPreferences, MousePreset, MouseScheme, MovementKeys, ObjectTarget,
    PerformancePacer, PerformanceSettings, PreferenceBinding, PreferenceInput, PreferenceStore,
    ReferencePreferences, RotationModifier, SHORTCUTS, ScreenshotPreferences, SettingsPage,
    SettingsState, ShortcutEdit, SpecialAction, StashFilterPreferences, TooltipTarget,
    UtilityAction, WINDOW_ACTIONS, default_custom_hotkeys, fit_ui_scale, help, help_text,
    preference_bindings, rescale_ui_rect, scale_ui_rect, screenshot,
};
pub use super::feature_local_spell_action_bar::view::{
    BarAction, BarDock, BarGesture, BarLayout, ItemUseMode, PassiveAbility, SpellAim,
};
