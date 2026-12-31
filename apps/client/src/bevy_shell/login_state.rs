//! What the login screen holds between frames, and the saving of its settings.
use crate::native_login::{LoginForm, LoginSettings};
use bevy::prelude::Entity;
use std::path::PathBuf;
mod persistence;

/// A submission that waits for the fields to finish their edits.
#[derive(Clone)]
pub(in crate::bevy_shell) struct Pending {
    pub(in crate::bevy_shell) generation: u64,
    pub(in crate::bevy_shell) revision: u64,
    pub(in crate::bevy_shell) fields: Vec<Entity>,
}

pub(in crate::bevy_shell) struct LoginState {
    pub form: LoginForm,
    pub bulletin: Bulletin,
    pub visible: bool,
    /// Shows the developer connection fields; off by default.
    pub advanced: bool,
    pub(in crate::bevy_shell) launcher_needs_configuration: bool,
    pub revision: u64,
    pub(in crate::bevy_shell) path: Option<PathBuf>,
    pub(in crate::bevy_shell) shown_settings: LoginSettings,
    pub(in crate::bevy_shell) edited_fields: [bool; 6],
    pub(in crate::bevy_shell) env_fallback: [bool; 6],
    pub(in crate::bevy_shell) pending_submit: Option<Pending>,
    pub(in crate::bevy_shell) saving: Option<persistence::PendingSave>,
}

impl Default for LoginState {
    fn default() -> Self {
        Self {
            form: LoginForm::new(LoginSettings::default()),
            bulletin: Default::default(),
            visible: false,
            advanced: false,
            launcher_needs_configuration: false,
            revision: 0,
            path: None,
            shown_settings: LoginSettings::default(),
            edited_fields: [false; 6],
            env_fallback: [false; 6],
            pending_submit: None,
            saving: None,
        }
    }
}

impl LoginState {
    pub fn load(&mut self, path: Option<PathBuf>, lookup: impl Fn(&str) -> Option<String>) {
        let loaded = path
            .as_ref()
            .map_or_else(|| Ok(LoginSettings::default()), |p| LoginSettings::load(p));
        let error = loaded.as_ref().err().cloned();
        (self.shown_settings, self.env_fallback) =
            loaded.unwrap_or_default().with_env_fields(lookup);
        self.form = LoginForm::new(self.shown_settings.clone());
        self.edited_fields.fill(false);
        if let Some(error) = error {
            self.form.feedback(error);
        }
        self.path = path;
        self.revision = self.revision.saturating_add(1);
    }
    /// A client without a saved or supplied server signs in to the test server.
    pub(in crate::bevy_shell) fn use_test_server_when_unconfigured(&mut self) {
        // A file that could not be read keeps its error, and is never replaced by defaults.
        if self.form.settings != LoginSettings::default() || self.form.alert().is_some() {
            return;
        }
        if let Some(settings) = LoginSettings::test_server() {
            self.shown_settings = settings.clone();
            self.form.settings = settings;
            self.revision = self.revision.saturating_add(1);
        }
    }
    pub(in crate::bevy_shell) fn record_edits(&mut self) {
        // Once edited, a field belongs to this form until reload, even after a revert or failed save.
        for ((edited, shown), current) in self
            .edited_fields
            .iter_mut()
            .zip(self.shown_settings.values())
            .zip(self.form.settings.values())
        {
            *edited |= shown != current;
        }
    }

    pub fn show(&mut self) {
        self.visible = true;
        self.revision = self.revision.saturating_add(1);
    }
}

/// The news and calendar the login screen shows.
#[derive(Default)]
pub(in crate::bevy_shell) struct Bulletin {
    pub(in crate::bevy_shell) browser: Option<crate::bulletin::Browser>,
    pub visible: bool,
    pub(in crate::bevy_shell) calendar: bool,
    pub(in crate::bevy_shell) body: String,
    pub(in crate::bevy_shell) news_day: Option<u64>,
}

impl Bulletin {
    pub fn receive(&mut self, document: &str) -> Result<(), String> {
        let mut browser = crate::bulletin::Browser::default();
        browser.replace(document)?;
        self.browser = Some(browser);
        self.calendar = false;
        self.visible = true;
        self.refresh();
        Ok(())
    }
    pub(in crate::bevy_shell) fn text(&self) -> &str {
        if self.body.is_empty() {
            if self.calendar {
                "Zaloguj się, aby zobaczyć kalendarz wydarzeń."
            } else {
                "Zaloguj się, aby zobaczyć aktualności i zapowiedzi wydarzeń."
            }
        } else {
            &self.body
        }
    }
    pub(in crate::bevy_shell) fn refresh(&mut self) {
        if let Some(browser) = &self.browser {
            let now = std::time::SystemTime::now();
            self.news_day = Some(day_number(now));
            self.body = if self.calendar {
                browser.month_pl()
            } else {
                browser.admission_news_pl(now)
            };
        }
    }
}

pub(in crate::bevy_shell) fn day_number(now: std::time::SystemTime) -> u64 {
    now.duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400
}

/// `OTERYN_SCENARIO_KEEP_SIGN_IN=1` lets a run use the profile's remembered sign-in, so repeated
/// runs of the live tester need no browser. Off by default: qualification exercises OAuth.
pub(in crate::bevy_shell) fn keeps_sign_in() -> bool {
    std::env::var_os("OTERYN_SCENARIO_KEEP_SIGN_IN").is_some_and(|value| value == "1")
}
