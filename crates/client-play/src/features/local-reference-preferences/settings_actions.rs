use super::super::store::Replacement;
use super::*;
#[cfg(bevy_shell)]
#[derive(Default)]
pub struct PreferenceSaveCompletion {
    pub replaced: bool,
    pub error: Option<String>,
}

/// Exact equality also catches direct edits to the public preferences field.
pub(super) struct LocalProjection {
    preferences: ReferencePreferences,
    order: Vec<u8>,
    hidden: Vec<u8>,
}

impl SettingsState {
    fn local_projection(&self) -> Option<std::sync::Arc<LocalProjection>> {
        let mut cache = self
            .local_projection
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = cache.as_ref()
            && previous.preferences == self.preferences
        {
            return Some(std::sync::Arc::clone(previous));
        }
        self.preferences.validate().ok()?;
        let order = self
            .preferences
            .ordered_condition_keys()
            .iter()
            .filter_map(|key| {
                (1..=27).find(|icon| oteryn_client_ui::condition_status::icon_key(*icon) == key)
            })
            .collect();
        let hidden = (1..=27)
            .filter(|icon| {
                self.preferences
                    .condition_status_hidden
                    .iter()
                    .any(|key| key == oteryn_client_ui::condition_status::icon_key(*icon))
            })
            .collect();
        let projection = std::sync::Arc::new(LocalProjection {
            preferences: self.preferences.clone(),
            order,
            hidden,
        });
        *cache = Some(std::sync::Arc::clone(&projection));
        Some(projection)
    }

    pub fn request_hud_toggle(&mut self, panel: crate::play::HudPanel) {
        self.hud_toggle = Some(panel);
    }
    pub fn take_hud_toggle(&mut self) -> Option<crate::play::HudPanel> {
        self.hud_toggle.take()
    }
    pub fn take_window_selection(&mut self) -> Option<(&'static str, Vec<NormalizedInputEvent>)> {
        let id = self.window_actions.pop_front()?;
        let raw = super::super::bindings::window_events(&self.preferences, id);
        let (events, _) = self.input(&raw);
        Some((id, events))
    }
    pub fn request_magical_archive(&mut self) {
        self.magical_archive_requested = true;
    }
    pub fn take_magical_archive_request(&mut self) -> bool {
        std::mem::take(&mut self.magical_archive_requested)
    }

    /// Global's ShowOptionsHotkeys: the options window shows `page`, open or not yet open.
    pub fn request_page(&mut self, page: SettingsPage) {
        self.page = page;
        self.page_request = Some(page);
    }
    pub fn take_page_request(&mut self) -> Option<SettingsPage> {
        self.page_request.take()
    }

    pub fn select_page(&mut self, index: usize) -> bool {
        let Some(page) = SettingsPage::ALL.get(index) else {
            return false;
        };
        self.page = *page;
        true
    }

    pub fn sync_local_preferences(&self, link: &crate::play::PlayLink) {
        // An unchanged set still needs to reach new sessions and reset panels.
        let Some(projection) = self.local_projection() else {
            return;
        };
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox
            .skill_progress
            .order
            .clone_from(&self.preferences.skill_order);
        mailbox.condition_status.order.clone_from(&projection.order);
        mailbox
            .condition_status
            .hidden
            .clone_from(&projection.hidden);
        #[cfg(bevy_shell)]
        let scope_ready = !self.preference_transfer_pending();
        #[cfg(not(bevy_shell))]
        let scope_ready = true;
        if scope_ready {
            link.sync_inspection_permission(
                &mut mailbox.discovery.inspection,
                self.preferences.gameplay.allow_inspection,
            );
        }
        mailbox.chat.console.filters.auto_private_tabs = self.preferences.console.auto_private_tabs;
        mailbox.chat.console.filters.join_leave = self.preferences.console.join_leave;
        if mailbox.local_preferences.console.events != self.preferences.console.events {
            mailbox.chat.console.filters.events = self.preferences.console.events;
        }
        if mailbox.local_preferences.console.information != self.preferences.console.information {
            mailbox.chat.console.filters.information = self.preferences.console.information;
        }
        let levels_changed =
            mailbox.local_preferences.console.levels != self.preferences.console.levels;
        if levels_changed {
            mailbox.chat.console.display.levels = self.preferences.console.levels;
        }
        link.refresh_console_levels(&mut mailbox, levels_changed);
        if mailbox.local_preferences.console.seconds != self.preferences.console.seconds {
            mailbox.chat.console.display.seconds = self.preferences.console.seconds;
        }
        if mailbox.local_preferences.console.status != self.preferences.console.status {
            mailbox.chat.console.filters.status = self.preferences.console.status;
        }
        if mailbox.local_preferences.console.others_status != self.preferences.console.others_status
        {
            mailbox.chat.console.filters.others_status = self.preferences.console.others_status;
        }
        if mailbox.local_preferences.console.timestamps != self.preferences.console.timestamps {
            mailbox.chat.console.display.time = self.preferences.console.timestamps;
        }
        if mailbox.local_preferences.console_font_px != self.preferences.console_font_px {
            mailbox.chat.console.display.font_px = self.preferences.console_font_px;
        }
        if mailbox.local_preferences != self.preferences {
            mailbox.local_preferences.clone_from(&self.preferences);
        }
    }

    pub fn refresh_custom_choices(&mut self, link: &crate::play::PlayLink) {
        if self.open
            && self.page == SettingsPage::CustomHotkeys
            && self
                .custom_choices_refreshed
                .is_none_or(|time| time.elapsed() >= std::time::Duration::from_millis(250))
        {
            self.custom_choices = link.custom_hotkey_choices();
            self.custom_choices_refreshed = Some(std::time::Instant::now());
        }
    }
    pub fn take_custom_actions(&mut self) -> Vec<super::super::CustomAction> {
        self.input.take_custom_actions()
    }

    pub fn queue_window(&mut self, id: &str) -> bool {
        let Some((id, _)) = WINDOW_ACTIONS.iter().find(|(key, _)| *key == id) else {
            return false;
        };
        if self.window_actions.len() >= 32 {
            return false;
        }
        self.window_actions.push_back(id);
        true
    }

    pub fn take_window_events(&mut self) -> Vec<NormalizedInputEvent> {
        let preferences = &self.preferences;
        self.window_actions
            .drain(..)
            .flat_map(|id| super::super::bindings::window_events(preferences, id))
            .collect()
    }

    pub fn export_to(&self, path: &Path) -> io::Result<()> {
        PreferenceStore::export_to(&self.preferences, path)
    }

    pub fn import_from(&mut self, path: &Path) -> io::Result<()> {
        self.replace_saved_from(Replacement::Import(path.to_owned()))
    }

    pub fn reset_defaults(&mut self) -> io::Result<()> {
        self.replace_saved_from(Replacement::Set(Box::default()))
    }

    pub fn restore_backup(&mut self) -> io::Result<()> {
        self.replace_saved_from(Replacement::Restore)
    }

    fn replace_saved_from(&mut self, source: Replacement) -> io::Result<()> {
        let store = self
            .store
            .as_mut()
            .ok_or_else(|| io::Error::other(tr!("Preference storage is unavailable")))?;
        #[cfg(bevy_shell)]
        if self.background_preferences || store.saving() {
            return store.replace_in_background(&self.preferences, source);
        }
        let before = store.preferences().clone();
        let result = store.replace_from(&self.preferences, source);
        let restored = store.preferences().clone();
        if result.is_err() && restored == before {
            return result;
        }
        let accepted = self.accept_transferred(restored).map_err(io::Error::other);
        result.and(accepted)
    }

    /// An import, a restore or a reset brings its own rendering engine, and the next start uses
    /// it; the other session options stay.
    pub(super) fn accept_transferred(
        &mut self,
        mut restored: ReferencePreferences,
    ) -> Result<(), String> {
        restored.miscellaneous = self.preferences.miscellaneous;
        let engine = restored.graphics.engine;
        let changed = engine != self.preferences.graphics.engine;
        if changed {
            restored.miscellaneous.startup_engine = Some(engine);
        }
        self.accept_replaced(restored);
        if changed {
            return self.persist_session_options();
        }
        Ok(())
    }

    pub(super) fn accept_replaced(&mut self, preferences: ReferencePreferences) {
        self.chat_mode_seen = None;
        self.restore_closed_rooms = true;
        self.change_screenshot_triggers(preferences.screenshots.triggers());
        self.preferences = preferences;
        self.battle_edit = crate::play::feature_0017_attack::view::next_edit();
        self.skills_edit = self.battle_edit;
        self.item_hotkeys_edit = self.battle_edit;
        self.bar_actions_edit = self.battle_edit;
        self.minimap_edit = self.battle_edit;
        self.hud_edit = self.battle_edit;
        self.spellbook_edit = self.battle_edit;
        self.stash_preferences_edit = self.battle_edit;
        self.archive_edit = self.battle_edit;
    }

    pub fn new(path: Option<PathBuf>) -> Self {
        let base_path = path.clone();
        let (store, feedback) = match path {
            Some(path) => match PreferenceStore::load(path.clone()) {
                Ok(store) => (Some(store), String::new()),
                Err(error) => (
                    Some(PreferenceStore::defaults(path)),
                    lfmt!("Could not load preferences: {error}", error = error),
                ),
            },
            None => (
                None,
                tr!("LOCALAPPDATA is unavailable; preferences cannot be saved").into(),
            ),
        };
        let preferences = store
            .as_ref()
            .map_or_else(ReferencePreferences::default, |s| s.preferences().clone());
        let session_options = base_path
            .as_ref()
            .and_then(|path| {
                super::super::MiscellaneousPreferences::read(
                    &path.with_extension("session-options.json"),
                )
                .ok()
            })
            .unwrap_or_default();
        Self {
            minimap_transfer: None,
            help_report: None,
            screenshot_runtime: Default::default(),
            screenshot_requested: false,
            native_sign_out: false,
            web_link: None,
            #[cfg(bevy_shell)]
            skills_toggles: Vec::new(),
            window_actions: Default::default(),
            custom_choices: Vec::new(),
            custom_choices_refreshed: None,
            pending_chat_mode: None,
            chat_mode_seen: None,
            combat_modes_seen: None,
            room_retry: [None; 8],
            unconfirmed_rooms: [None; 8],
            room_refused: [false; 8],
            restore_closed_rooms: false,
            restore_guild_channel: false,
            guild_channel_session: None,
            chat_context: None,
            help_report_pending: false,
            control_input: super::super::controls::ControlInput::default(),
            chat_keys_walk: false,
            control_epoch: std::time::Instant::now(),
            #[cfg(bevy_shell)]
            remember_epoch: Default::default(),
            session_baseline: std::sync::Arc::new(std::sync::Mutex::new(session_options)),
            base_path: base_path.clone(),
            character: None,
            skills_edit: 0,
            local_projection: Default::default(),
            item_hotkeys_edit: 0,
            bar_actions_edit: 0,
            minimap_edit: 0,
            hud_edit: 0,
            spellbook_edit: 0,
            stash_preferences_edit: 0,
            archive_edit: 0,
            battle_edit: 0,
            store,
            #[cfg(bevy_shell)]
            picked_reconnect: None,
            #[cfg(bevy_shell)]
            outgoing_stores: Vec::new(),
            #[cfg(bevy_shell)]
            background_preferences: false,
            #[cfg(bevy_shell)]
            session_save: None,
            preferences: {
                let mut preferences = preferences;
                preferences.reconcile_controls(None);
                if let Some(engine) = session_options.startup_engine {
                    preferences.graphics.engine = engine;
                }
                preferences.miscellaneous = session_options;
                preferences
            },
            feedback,
            open: false,
            shutdown: false,
            input: PreferenceInput::default(),
            page: SettingsPage::default(),
            hud_toggle: None,
            magical_archive_requested: false,
            page_request: None,
            last_key: Default::default(),
        }
    }

    pub fn request_open(&mut self) -> bool {
        if self.open || self.shutdown {
            return false;
        }
        self.open = true;
        true
    }

    pub fn control_events(
        &mut self,
        events: &[NormalizedInputEvent],
        chat_open: bool,
    ) -> Vec<NormalizedInputEvent> {
        self.control_events_at(events, chat_open, self.control_epoch.elapsed())
    }

    pub fn control_events_at(
        &mut self,
        events: &[NormalizedInputEvent],
        chat_open: bool,
        now: std::time::Duration,
    ) -> Vec<NormalizedInputEvent> {
        let mut controls = self.preferences.controls.clone();
        if self.preferences.swap_mouse_buttons {
            controls.mouse = super::super::MousePreset::LeftHanded;
        }
        if controls.rotation == super::super::RotationModifier::Control {
            controls.rotation = match self.preferences.rotation_modifier.as_str() {
                "ALT" => super::super::RotationModifier::Alt,
                "SHIFT" => super::super::RotationModifier::Shift,
                _ => super::super::RotationModifier::Control,
            };
        }
        // OTClient binds these keys whenever its chat goes off (console.lua, `switchChat`).
        if self.chat_keys_walk {
            controls.movement = super::super::MovementKeys::ArrowsAndWasd;
        }
        controls.keyboard_delay_ms = if controls.default_delay {
            0
        } else {
            controls
                .keyboard_delay_ms
                .max(self.preferences.keyboard_delay_ms)
        };
        let preferences = &self.preferences;
        self.control_input
            .route(&controls, events, chat_open, now, |code, modifiers| {
                preferences.chosen_chord(code, modifiers, chat_open)
                    && !preferences.untouched_default(code, modifiers)
            })
    }

    pub fn input(&mut self, events: &[NormalizedInputEvent]) -> (Vec<NormalizedInputEvent>, bool) {
        self.input_in_context_inner(events, self.preferences.hotkey_contexts.chat_on, false)
    }

    pub fn input_from_play(
        &mut self,
        events: &[NormalizedInputEvent],
        link: &crate::play::PlayLink,
    ) -> (Vec<NormalizedInputEvent>, bool) {
        self.input_in_context(events, link.preference_chat_open())
    }

    pub fn input_in_context(
        &mut self,
        events: &[NormalizedInputEvent],
        chat_on: bool,
    ) -> (Vec<NormalizedInputEvent>, bool) {
        self.input_in_context_inner(events, chat_on, true)
    }

    fn input_in_context_inner(
        &mut self,
        events: &[NormalizedInputEvent],
        chat_on: bool,
        controls_applied: bool,
    ) -> (Vec<NormalizedInputEvent>, bool) {
        let mut routed = self
            .input
            .route_chat(&self.preferences, events, chat_on)
            .unwrap_or_default();
        use oteryn_input_actions::{ButtonState, Modifier, Modifiers};
        let now = std::time::Instant::now();
        routed.retain_mut(|event| {
            if controls_applied
                && let NormalizedInputEvent::Key {
                    code, modifiers, ..
                } = event
                && (79..=82).contains(&code.get())
                && *modifiers == Modifiers::one(Modifier::Control)
            {
                *modifiers = Modifiers::one(match self.preferences.rotation_modifier.as_str() {
                    "ALT" => Modifier::Alt,
                    "SHIFT" => Modifier::Shift,
                    _ => Modifier::Control,
                });
            }
            match event {
                NormalizedInputEvent::MouseButton { button, .. }
                    if !controls_applied
                        && (self.preferences.swap_mouse_buttons
                            || self.preferences.controls.mouse
                                == super::super::MousePreset::LeftHanded) =>
                {
                    *button = super::super::controls::swap_button(*button);
                }
                NormalizedInputEvent::Key {
                    code,
                    state: ButtonState::Pressed,
                    repeat,
                    ..
                } => {
                    if *repeat
                        && !self.preferences.controls.default_delay
                        && self.last_key.get(code).is_some_and(|last| {
                            now.duration_since(*last).as_millis()
                                < u128::from(self.preferences.keyboard_delay_ms)
                        })
                    {
                        return false;
                    }
                    self.last_key.insert(*code, now);
                }
                NormalizedInputEvent::Key {
                    code,
                    state: ButtonState::Released,
                    ..
                } => {
                    self.last_key.remove(code);
                }
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::DeviceLost => self.last_key.clear(),
                _ => {}
            }
            true
        });
        if oteryn_client_ui::reference_preferences::open_key(&routed) {
            (Vec::new(), self.request_open())
        } else {
            (routed, false)
        }
    }

    pub(in crate::play) fn observe_impact_records(
        &mut self,
        facts: crate::screenshots::CombatCaptureFacts,
        previous: crate::screenshots::CombatCaptureFacts,
    ) -> [bool; 2] {
        let reset = facts.record_resets > previous.record_resets;
        let observed = [facts.damage_record, facts.healing_record];
        let prior = if reset {
            [0; 2]
        } else if self.character.is_some() {
            self.preferences.impact_records
        } else {
            [previous.damage_record, previous.healing_record]
        };
        let improved = [observed[0] > prior[0], observed[1] > prior[1]];
        let records = [prior[0].max(observed[0]), prior[1].max(observed[1])];
        #[cfg(bevy_shell)]
        if self.preference_transfer_pending() {
            return [false; 2];
        }
        if self.character.is_some()
            && (records != self.preferences.impact_records
                || self
                    .store
                    .as_ref()
                    .is_some_and(|store| store.preferences().impact_records != records))
        {
            self.preferences.impact_records = records;
            if let Some(store) = &mut self.store {
                #[cfg(bevy_shell)]
                let result = store
                    .save_impact_records(self.preferences.clone(), self.background_preferences);
                #[cfg(not(bevy_shell))]
                let result = store.apply(self.preferences.clone());
                if let Err(error) = result {
                    self.feedback = format!("Could not save impact records: {error}");
                }
            }
        }
        improved
    }

    pub fn apply(&mut self, preferences: ReferencePreferences) {
        self.accept(preferences);
    }

    /// Applies `preferences` and reports whether they were accepted. A refusal is a validation
    /// error; a disk error still accepts the live values.
    pub fn accept(&mut self, mut preferences: ReferencePreferences) -> bool {
        preferences.impact_records = self.preferences.impact_records;
        if let Err(error) = preferences.validate() {
            self.feedback = error.to_string();
            return false;
        }
        preferences.reconcile_controls(Some(&self.preferences));
        // An open draft can still hold the engine from before an import or a reset.
        if preferences
            .miscellaneous
            .startup_engine
            .unwrap_or(self.preferences.graphics.engine)
            != preferences.graphics.engine
        {
            preferences.miscellaneous.startup_engine = Some(preferences.graphics.engine);
        }
        let result = self.persist_preferences(&preferences);
        // A disk error must not disable local controls for this process.
        if self.preferences.bar_actions != preferences.bar_actions {
            self.bar_actions_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.archive_bindings != preferences.archive_bindings {
            self.archive_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.stash_stock_order != preferences.stash_stock_order
            || self.preferences.stash_filters != preferences.stash_filters
        {
            self.stash_preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.spellbook_filter != preferences.spellbook_filter {
            self.spellbook_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.minimap != preferences.minimap {
            self.minimap_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.hud_layout != preferences.hud_layout
            || self.preferences.hud_bounds != preferences.hud_bounds
        {
            self.hud_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.skills_layout != preferences.skills_layout {
            self.skills_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if self.preferences.battle_lists != preferences.battle_lists
            || self.preferences.active_battle_list != preferences.active_battle_list
        {
            self.battle_edit = crate::play::feature_0017_attack::view::next_edit();
        }
        if !preferences.chat_context_hotkeys {
            self.pending_chat_mode = None;
            self.chat_context = None;
        }
        self.change_screenshot_triggers(preferences.screenshots.triggers());
        self.preferences = preferences;
        self.feedback = match result {
            #[cfg(bevy_shell)]
            Ok(()) if self.preference_save_pending() => "Saving preferences…".into(),
            Ok(()) => tr!("Applied and saved").into(),
            Err(error) => lfmt!(
                "Applied for this session; could not save: {error}",
                error = error
            ),
        };
        true
    }

    #[cfg(bevy_shell)]
    pub fn apply_minimap_marks_in_background(&mut self, preferences: ReferencePreferences) {
        self.preferences.minimap = preferences.minimap;
        self.minimap_edit = crate::play::feature_0017_attack::view::next_edit();
        self.feedback = if let Some(store) = &mut self.store {
            store
                .apply_in_background(self.preferences.clone())
                .err()
                .map_or_else(String::new, |error| error.to_string())
        } else {
            tr!("Preference storage is unavailable").into()
        };
    }

    fn capture_hud_layout(&mut self, view: &PlayView) {
        if view.local.hud_edit > self.hud_edit {
            let edit = view.local.hud_edit;
            let mut preferences = self.preferences.clone();
            preferences.hud_layout = view.preferences().hud_layout.clone();
            preferences.hud_bounds = view.preferences().hud_bounds;
            self.apply(preferences);
            self.hud_edit = edit;
        }
    }

    pub fn restore(
        &mut self,
        view: &mut PlayView,
        viewport: [u32; 2],
    ) -> Result<(), PreferenceError> {
        self.capture_hud_layout(view);
        view.local.hud_edit = self.hud_edit;
        if view.local.minimap_edit > self.minimap_edit {
            let edit = view.local.minimap_edit;
            let mut preferences = self.preferences.clone();
            preferences.minimap = view.preferences().minimap.clone();
            self.apply(preferences);
            self.minimap_edit = edit;
        }
        view.local.minimap_edit = self.minimap_edit;
        view.set_world_viewport(viewport)?;
        if view.preferences() != &self.preferences {
            view.set_preferences(self.preferences.clone())?;
        }
        Ok(())
    }

    pub fn capture(&mut self, view: &mut PlayView) -> Result<(), PreferenceError> {
        self.capture_hud_layout(view);
        view.local.hud_edit = self.hud_edit;
        if view.preferences().audio != self.preferences.audio {
            let mut preferences = self.preferences.clone();
            preferences.audio = view.preferences().audio;
            self.apply(preferences);
        }
        // Merge any binding/zoom edit made while the shortcut was being handled.
        if view.preferences() != &self.preferences {
            view.set_preferences(self.preferences.clone())?;
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn unchanged_local_projection_is_reused_and_invalid_edits_are_rejected() -> Result<(), &'static str>
{
    let mut settings = SettingsState::new(None);
    let first = settings.local_projection().ok_or("initial projection")?;
    let same = settings.local_projection().ok_or("second projection")?;
    assert!(std::sync::Arc::ptr_eq(&first, &same));
    settings.preferences.interface_scale = 0;
    assert!(settings.local_projection().is_none());
    settings.preferences.interface_scale = 125;
    let changed = settings.local_projection().ok_or("updated projection")?;
    assert!(!std::sync::Arc::ptr_eq(&first, &changed));
    let (link, _commands, _outbox) = crate::play::play_channel();
    settings.sync_local_preferences(&link);
    assert_eq!(link.condition_status_panel().order, changed.order);
    Ok(())
}
