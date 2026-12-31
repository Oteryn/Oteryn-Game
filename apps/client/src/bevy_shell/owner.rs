//! The main-thread owner of the existing runtime, admitted play and preference store.
mod device_sign_out;
mod local_saves;
mod play_end;
mod reconnect;
mod remembered;
#[cfg(test)]
pub(crate) use play_end::offline_training_logout_status;
mod options_draft;
mod web_link;

use crate::{
    ClientBootstrap,
    native_login::error_text,
    play::{PlayEnd, PlayLink, PlayView, ReferencePreferences, SettingsState},
    reentry::Reentry,
};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Offline,
    Entering,
    Playing,
    Closed,
}

/// Public UI values only. No login configuration or session material belongs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct GraphicsDraft {
    pub fullscreen: bool,
    pub vsync: bool,
    pub integer_scaling: bool,
}
impl From<&ReferencePreferences> for GraphicsDraft {
    fn from(p: &ReferencePreferences) -> Self {
        Self {
            fullscreen: p.graphics.fullscreen,
            vsync: p.graphics.vsync,
            integer_scaling: p.graphics.integer_scaling,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scope {
    character: Option<[u8; 16]>,
    generation: u64,
}
struct Draft {
    scope: Scope,
    values: ReferencePreferences,
    baseline: ReferencePreferences,
    /// The values changed since the last apply.
    edited: bool,
}
pub(super) struct ActivePlay {
    pub view: PlayView,
    pub link: PlayLink,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(in crate::bevy_shell) enum BossTab {
    #[default]
    Catalogue,
    Encounter,
    Slots,
}

/// Inserted with `insert_non_send_resource`: Reentry is intentionally not Sync.
/// Dropping this owner first drops active play, then consumes its one runtime exactly once.
pub(super) struct HostOwner {
    pub(super) automation_trace: Option<crate::automation::trace::Trace>,
    entry: Option<Reentry>,
    pub(super) controls: super::controls::Controls,
    pub play: Option<ActivePlay>,
    pub(super) view_mode: super::game_ui::viewport::ViewMode,
    retired_minimaps: Vec<crate::play::MinimapSaves>,
    pub settings: SettingsState,
    preferences_path: Option<PathBuf>,
    remembered: remembered::Remembered,
    draft: Option<Draft>,
    web_link: Option<(
        oteryn_foundation::CancellationToken,
        std::sync::mpsc::Receiver<bool>,
    )>,
    forget_intent: Option<device_sign_out::PendingIntent>,
    device_sign_out: Option<tokio::sync::watch::Receiver<Option<bool>>>,
    /// The toolbar asked for the boss slots while another boss request was pending.
    pub(in crate::bevy_shell) boss_slots_due: bool,
    pub(in crate::bevy_shell) boss_tab: BossTab,
    /// The session that shows the task tracker in the sidebar.
    pub(in crate::bevy_shell) task_tracker: Option<u64>,
    scope: Scope,
    pub phase: Phase,
    reconnect: reconnect::Schedule,
    pub status: String,
    pub(super) bulletin: crate::bulletin::Browser,
    pub(super) login: super::login_state::LoginState,
    pub(super) selection: super::selection_bridge::SelectionBridge,
    selector: crate::character_selection::CharacterSelector,
    pub(super) services: super::account_bridge::Services,
    pub(super) dialogs: super::gameplay_dialogs::Dialogs,
    /// chsw: the target Channel's row, shown as the arrival line after the fresh admission.
    arrival: Option<oteryn_client_ui::channel_switch::ChannelRow>,
    arrival_advice: String,
    /// Counts ShowOptionsHotkeys requests; the options window turns to its hotkey page on a new one.
    pub(super) hotkey_options: u64,
}
impl HostOwner {
    /// The news of the latest admission with the events of today and tomorrow.
    pub(in crate::bevy_shell) fn news_text(&self) -> String {
        use oteryn_client_ui::localization::{Language, current};
        let now = std::time::SystemTime::now();
        if current() == Language::Pl {
            self.bulletin.admission_news_pl(now)
        } else {
            self.bulletin.admission_news(now)
        }
    }
    /// Window layouts are saved beside the client preferences file.
    pub(in crate::bevy_shell) fn window_layouts_path(&self) -> Option<PathBuf> {
        self.preferences_path
            .as_ref()
            .map(|path| path.with_extension("windows.json"))
    }
    /// The dock layout is saved per character beside the client preferences file.
    pub(in crate::bevy_shell) fn dock_layout_path(&self) -> Option<PathBuf> {
        let character = self.scope.character?;
        let hex: String = character.iter().map(|byte| format!("{byte:02x}")).collect();
        self.preferences_path
            .as_ref()
            .map(|path| path.with_extension(format!("dock.{hex}.json")))
    }
    #[cfg(test)]
    pub(in crate::bevy_shell) fn enter_character(&mut self, character: Option<[u8; 16]>) {
        self.change_scope(character);
    }
    pub fn new(path: Option<PathBuf>) -> Result<Self, Box<dyn std::error::Error>> {
        let client = ClientBootstrap::new()?.with_shared_frontend();
        let (selection, selector) = super::selection_bridge::SelectionBridge::new();
        Ok(Self {
            automation_trace: None,
            entry: Some(Reentry::new(client)),
            controls: super::controls::Controls::new()?,
            play: None,
            view_mode: Default::default(),
            retired_minimaps: Vec::new(),
            settings: SettingsState::new(path.clone()),
            preferences_path: path,
            remembered: Default::default(),
            draft: None,
            web_link: None,
            forget_intent: None,
            device_sign_out: None,
            boss_slots_due: false,
            boss_tab: BossTab::Catalogue,
            task_tracker: None,
            scope: Scope {
                character: None,
                generation: 0,
            },
            phase: Phase::Offline,
            reconnect: Default::default(),
            status: offline_message().into(),
            bulletin: Default::default(),
            login: Default::default(),
            selection,
            selector,
            services: super::account_bridge::Services::new(),
            dialogs: Default::default(),
            arrival: None,
            arrival_advice: String::new(),
            hotkey_options: 0,
        })
    }
    pub fn accepted(&self) -> GraphicsDraft {
        (&self.settings.preferences).into()
    }
    pub fn draft(&self) -> Option<GraphicsDraft> {
        self.draft.as_ref().map(|d| (&d.values).into())
    }
    pub fn generation(&self) -> u64 {
        self.scope.generation
    }
    fn change_scope(&mut self, character: Option<[u8; 16]>) {
        self.cancel();
        self.selection.cancel();
        self.services.cancel();
        self.dialogs.clear();
        self.boss_slots_due = false;
        self.boss_tab = BossTab::Catalogue;
        self.scope = Scope {
            character,
            generation: self.scope.generation.saturating_add(1),
        };
        self.settings.select_character(character);
        if character.is_none() {
            self.selection.clear_known_worlds();
        }
    }
    #[cfg(feature = "live-ui")]
    pub(super) fn preview_hud(&mut self, link: PlayLink) -> Result<(), Box<dyn std::error::Error>> {
        if self.phase != Phase::Offline || self.preferences_path.is_some() {
            return Err("HUD preview needs a fresh, profile-free owner".into());
        }
        if let Some(entry) = self.entry.take() {
            entry.shutdown();
        }
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        link.use_shared_frontend();
        self.settings.preferences.graphics.fullscreen = false;
        self.settings.preferences.graphics.vsync = true;
        self.settings.preferences.classic_status_bars = true;
        self.settings.preferences.toolbar_order =
            Some(super::preview_mode::COMPACT.map(str::to_owned).to_vec());
        // The reference window has 215 physical pixels per 176px sidebar.
        self.settings.preferences.interface_scale = std::env::var("OTERYN_PREVIEW_SCALE")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v| (90..=130).contains(v))
            .unwrap_or(122);
        if !self.settings.preferences.panel_visible("vip") {
            self.settings.preferences.visible_panels.push("vip".into());
        }
        self.settings.preferences.miscellaneous.interface_theme =
            crate::play::InterfaceTheme::Classic;
        self.settings.preferences.miscellaneous.confirm_exit = false;
        self.play = Some(ActivePlay { view, link });
        self.phase = Phase::Playing;
        self.login.visible = false;
        self.status = "HUD offline".into();
        Ok(())
    }
    fn install_play(&mut self, mut view: PlayView, link: PlayLink) -> bool {
        let Some(character) = view.preference_character() else {
            bevy::log::warn!(target: "oteryn_client::entry", "stage=install class=missing_character");
            // Never substitute a login hint, display name or invented identity.
            drop((view, link));
            let mut message = "Admission did not provide a character identity.".to_owned();
            append_play_advice(&mut message, &self.arrival_advice);
            self.leave(&message);
            return false;
        };
        self.retire_play();
        self.change_scope(Some(character));
        view.use_shared_frontend();
        view.enable_background_minimap_save();
        link.use_shared_frontend();
        self.settings.bind_pvp_screenshot_session(&link);
        if let Some(row) = self.arrival.take() {
            view.announce_channel_arrival(&row);
        }
        view.announce_channel_switch_advice(&std::mem::take(&mut self.arrival_advice));
        self.play = Some(ActivePlay { view, link });
        self.phase = Phase::Playing;
        self.automation_mark(crate::automation::trace::Milestone::SnapshotCommitted);
        self.status = "Connected to Oteryn.".into();
        true
    }
    pub(super) fn leave(&mut self, message: &str) {
        self.arrival = None;
        self.arrival_advice.clear();
        self.retire_play();
        self.change_scope(None);
        self.phase = Phase::Offline;
        self.status = format!("Offline — {message}");
        if let Some(entry) = &mut self.entry {
            entry.leave_play();
        }
        self.login.form.offline();
        self.login.form.feedback(self.status.clone());
    }
    pub fn configure_login(
        &mut self,
        path: Option<PathBuf>,
        lookup: impl Fn(&str) -> Option<String>,
    ) {
        self.login.load(path, lookup);
    }
    pub(super) fn login_dialog_visible(&self) -> bool {
        self.login.visible && self.phase != Phase::Playing
    }

    pub fn modal_active(&self) -> bool {
        self.draft.is_some() || self.input_locked()
    }
    /// What takes the whole input. The open options are an ordinary window: the player walks
    /// and uses hotkeys beside them, but no other owner dialog opens over the draft. A window
    /// that a hotkey opens beside them asks this for its own controls; `ModalGuard` fences the
    /// windows behind the options.
    pub fn input_locked(&self) -> bool {
        self.forget_intent.is_some()
            || self.login_dialog_visible()
            || self.login.bulletin.visible
            || self.selection.pending().is_some()
            || self.selection.topology_pending().is_some()
            || self.services.pending().is_some()
            || self.dialogs.active()
            || self
                .play
                .as_ref()
                .is_some_and(|play| play.link.server_modal_active())
    }
    pub fn request_login(&mut self) {
        if self.phase != Phase::Offline {
            return;
        }
        self.cancel();
        self.login.show();
    }
    pub fn submit_login(&mut self) {
        self.submit_login_with_assets(|| std::env::var_os(crate::map::ASSET_DIR_ENV));
    }
    pub(super) fn submit_login_with_assets(
        &mut self,
        lookup: impl FnOnce() -> Option<std::ffi::OsString>,
    ) {
        if self.phase != Phase::Offline
            || !self.login.visible
            || self.forget_intent.is_some()
            || self.selection.preview_active()
        {
            return;
        }
        if self.login.save_pending() {
            return;
        }
        self.login.start_save();
        if self.login.save_pending() {
            self.login.set_pending_assets(lookup());
        }
    }

    fn start_saved_login(
        &mut self,
        mut config: crate::NativeLoginConfig,
        assets: Option<std::ffi::OsString>,
    ) {
        if let Err(message) = super::live_assets::preflight(assets) {
            self.login
                .form
                .finish(Err(crate::GameplayEntryError::InvalidConfiguration));
            self.login.form.offline();
            self.login.form.feedback(message);
            return;
        }
        config.preference_path.clone_from(&self.preferences_path);
        config.session_options = Some(self.settings.preferences.miscellaneous);
        config.select_character = self.selector.clone();
        config.select_topology = Some(self.selection.topology_selector());
        let explicit_character = !config.character_id.is_empty();
        let explicit_character = if let Some(trace) = &self.automation_trace {
            // Qualification exercises OAuth and the ordinary Play button on each run.
            config.automation_trace = Some(trace.clone());
            if !super::login_state::keeps_sign_in() {
                config.device_sessions = Default::default();
            }
            false
        } else {
            explicit_character
        };
        self.services.configure(&mut config);
        self.selection.cancel();
        self.services.cancel();
        if self
            .entry
            .as_mut()
            .is_some_and(|entry| entry.configure(config) && entry.request())
        {
            if explicit_character {
                self.selection.submit_preselection_on_login();
            }
            self.cancel();
            self.phase = Phase::Entering;
            self.status = "Signing in — waiting for native admission.".into();
            self.automation_mark(crate::automation::trace::Milestone::LoginStarted);
        } else {
            self.login
                .form
                .finish(Err(crate::GameplayEntryError::Rejected(
                    oteryn_platform_client::native_login::PublicClass::SessionUnavailable,
                )));
        }
    }
    pub fn poll(&mut self, viewport: [u32; 2]) {
        self.poll_with_notices(viewport, &crate::atomic_file::MALFORMED_NOTICES);
    }

    fn poll_with_notices(
        &mut self,
        viewport: [u32; 2],
        recovery: &crate::atomic_file::MalformedNotices,
    ) {
        if self.phase == Phase::Closed {
            if self.entry.is_some() && !self.forget_worker_running() {
                self.finish_close();
            }
            return;
        }
        if self.phase == Phase::Offline
            && let Some((config, assets)) = self.login.poll_save()
        {
            self.start_saved_login(config, assets);
        }
        self.poll_web_link();
        self.poll_device_sign_out();
        self.poll_boss_slots();
        self.poll_retired_minimaps();
        let completion = self.settings.poll_background_save();
        if completion.replaced {
            self.rebase_transferred_preferences();
        }
        if let Some(error) = &completion.error {
            self.status.clone_from(error);
            if self.login.visible {
                self.login.form.feedback(error.clone());
            }
        }
        let mut notices = recovery.take();
        if !notices.is_empty() {
            if let Some(error) = completion.error {
                notices.insert(0, error);
            }
            let message = notices.join("\n");
            self.settings.feedback.clone_from(&message);
            self.status.clone_from(&message);
            if let Some(play) = &self.play {
                play.link.local_persistence_notice(message);
            } else {
                self.login.form.feedback(message);
                if self.phase == Phase::Offline && !self.login.visible {
                    self.login.show();
                }
            }
        }
        self.poll_reconnect(std::time::Instant::now());
        if self.entry.as_ref().is_some_and(Reentry::is_entering) {
            self.phase = Phase::Entering;
        }
        if let Some(message) = self.entry.as_mut().and_then(|entry| {
            let mut message = entry.poll_wait(std::time::Instant::now())?;
            if let Some(info) = entry.world_info_text() {
                message.push('\n');
                message.push_str(&info);
            }
            Some(message)
        }) {
            self.status.clone_from(&message);
            self.login.form.feedback(message);
        }
        self.login
            .form
            .refresh_gate_message(std::time::Instant::now());
        self.poll_admission(std::time::Instant::now());
        if self.phase == Phase::Closed {
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some(entry) = &self.entry
            && entry.take_storage_notice()
        {
            let message = tr!(
                "Secure credential storage is unavailable. You will stay signed in only while Oteryn is running."
            );
            self.settings.feedback = message.into();
            if let Some(play) = &self.play {
                play.link.local_persistence_notice(message.into());
            } else if self.login.form.pending() {
                self.login.form.feedback(message.into());
            }
        }
        let mut end = None;
        let mut switch = None;
        if let Some(play) = &mut self.play {
            // The same owner projects accepted graphics, zoom, bindings and chat context.
            self.settings.sync_skills_layout(&play.link);
            self.settings.sync_item_hotkeys(&play.link);
            self.settings.sync_bar_actions(&play.link);
            self.settings.sync_spellbook_filter(&play.link);
            self.settings.sync_stash_preferences(&play.link);
            self.settings.sync_archive_bindings(&play.link);
            self.settings.refresh_custom_choices(&play.link);
            self.settings.sync_presentation(&play.link);
            self.settings.sync_battle_lists(&play.link);
            self.settings.sync_chat_context(&play.link);
            self.settings.sync_combat_modes(&play.link);
            if let Err(error) = self.settings.restore(&mut play.view, viewport) {
                self.settings.feedback = error.to_string();
            }
            self.settings.sync_local_preferences(&play.link);
            if let Some(result) = play.view.poll_background_minimap_save() {
                self.settings.feedback = match result {
                    Ok(()) => tr!("Minimap transfer saved").into(),
                    Err(error) => lfmt!("Minimap transfer failed: {error}", error = error),
                };
            }
            end = play.view.tick(&play.link).err();
            if end.is_none() {
                if play.link.take_multi_training_offer()
                    && let Some(entry) = &self.entry
                {
                    let (rows, preselect) = entry.training_roster();
                    self.selection.open_training(rows, preselect);
                }
                if let Some(batch) = self.selection.take_training()
                    && self
                        .entry
                        .as_ref()
                        .is_some_and(|entry| entry.accepts_training_batch(&batch))
                {
                    play.link.request_training_logout(batch);
                }
            }
            if end.is_some() {
                switch = play
                    .link
                    .terminal_report()
                    .and_then(|report| report.switch)
                    .map(|target| (target, play.link.terminal_outcomes()));
            }
        }
        if let Some((target, advice)) = switch {
            let mut status = oteryn_client_ui::channel_switch::wait_text().to_owned();
            append_play_advice(&mut status, &advice);
            self.leave(&status);
            self.arrival = target.row;
            self.arrival_advice = advice;
            if self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(self.settings.preferences.miscellaneous);
                entry.request_switch(target.character_id, target.channel_id)
            }) {
                self.phase = Phase::Entering;
                self.status = status;
            } else {
                self.arrival = None;
                self.arrival_advice.clear();
                self.login.show();
            }
            return;
        }
        if let Some(end) = end {
            if let PlayEnd::Ended(class) = end {
                crate::native_entry::report_stage(
                    "play",
                    &crate::GameplayEntryError::Rejected(class),
                );
            }
            self.finish_play(end);
        }
    }
    fn poll_admission(&mut self, now: std::time::Instant) {
        if self.forget_intent.is_none()
            && let Some(result) = self.entry.as_mut().and_then(Reentry::poll)
        {
            let bulletin = self.entry.as_mut().and_then(Reentry::take_bulletin);
            let world_info = self.entry.as_mut().and_then(Reentry::take_world_info);
            if let Err(error) = &result
                && self.retry_reconnect(error, now)
            {
                return;
            }
            self.finish_admission(result, bulletin);
            if let Some(info) = world_info {
                if let Some(play) = &self.play {
                    play.link.world_login_notice(info);
                } else if self.phase == Phase::Offline {
                    self.login
                        .form
                        .feedback(format!("{}\n{}", self.status, info));
                }
            }
        }
    }
    fn finish_admission(
        &mut self,
        result: Result<(PlayView, PlayLink), crate::GameplayEntryError>,
        bulletin: Option<String>,
    ) {
        self.reconnect.stop();
        if let Err(error) = &result {
            // The player sees only the localized message; the log names the class.
            crate::native_entry::report_stage("finish", error);
            if let Some(trace) = &self.automation_trace {
                trace.fail_admission(error.class());
            }
        }
        if matches!(
            &result,
            Err(crate::GameplayEntryError::ClientUpdateRequired {
                updater_started: true,
                ..
            })
        ) {
            self.close();
            return;
        }
        self.login.form.finish_with_advice(
            result.as_ref().map(|_| ()).map_err(Clone::clone),
            if result.is_err() {
                self.arrival_advice.clone()
            } else {
                String::new()
            },
        );
        if result.is_ok() {
            self.login.visible = false;
        }
        if let Some(document) = &bulletin
            && let Err(error) = self.login.bulletin.receive(document)
        {
            self.login.form.feedback(error);
        }
        match result {
            Ok((view, link)) => {
                let installed = self.install_play(view, link);
                if installed && let Some(entry) = &self.entry {
                    self.selection.set_known_worlds(entry.world_names());
                }
                if installed && let Some(document) = bulletin {
                    match self.bulletin.replace(&document) {
                        Ok(()) => {
                            self.status.push_str("\n\n");
                            self.status.push_str(&self.bulletin.news());
                        }
                        Err(error) => self
                            .status
                            .push_str(&format!("\nBulletin unavailable: {error}")),
                    }
                }
            }
            Err(error) => {
                let mut message = error_text(error);
                append_play_advice(&mut message, &self.arrival_advice);
                self.leave(&message);
                if !self.login.visible {
                    self.login.show();
                }
            }
        }
    }
    fn reset_input(&mut self) {
        self.route_input(
            &[oteryn_input_actions::NormalizedInputEvent::DeviceLost],
            true,
        );
    }
    pub fn close(&mut self) {
        if let Some(entry) = &self.entry {
            entry.close_browser_epoch();
        }
        if self.phase == Phase::Closed {
            return;
        }
        self.cancel();
        self.selection.cancel();
        self.services.cancel();
        self.selection.clear_known_worlds();
        self.dialogs.clear();
        self.login.visible = false;
        self.login.bulletin.visible = false;
        self.phase = Phase::Closed;
        if !self.forget_worker_running() {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.finish_forget_intent();
        self.flush_local_saves();
        // An explicit device revocation has already recorded its intent on disk.
        if let Some(mut entry) = self.entry.take() {
            entry.cancel_entry();
            entry.shutdown();
        }
    }

    pub(super) fn automation_mark(&self, milestone: crate::automation::trace::Milestone) {
        if let Some(trace) = &self.automation_trace {
            trace.mark(milestone);
        }
    }
}
impl Drop for HostOwner {
    fn drop(&mut self) {
        self.close();
        if self.forget_intent.is_some() {
            self.finish_close();
        }
    }
}
fn offline_message() -> &'static str {
    "Offline — no admitted character or world. Use Sign in for connection settings and character selection."
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "live_assets/tests.rs"]
mod live_asset_tests;

#[cfg(test)]
mod selection_return_tests;

#[cfg(test)]
#[path = "owner/options_revoke_tests.rs"]
mod options_revoke_tests;

#[cfg(test)]
#[path = "owner/admission_tests.rs"]
mod admission_tests;

#[cfg(test)]
mod batch26_channels;
#[cfg(test)]
mod reconnect_tests;

#[cfg(test)]
mod session_end_click_tests;

#[cfg(test)]
mod reentry_tests;

pub(super) fn append_play_advice(message: &mut String, advice: &str) {
    if !advice.is_empty() {
        message.push('\n');
        message.push_str(advice);
    }
}
