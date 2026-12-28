//! C01: local connection settings and the native login form.
use crate::NativeLoginConfig;
use oteryn_platform_client::PlatformClientConfig;
use oteryn_platform_client::native_login::parse_uuid_v7;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;

mod persistence;
mod refusal;
pub use refusal::error_text;
mod test_server;
pub(crate) use test_server::trust_root;
#[cfg(test)]
mod tests;

pub const FIELDS: [(&str, &str); 6] = [
    ("Platform URL", "OTERYN_PLATFORM_URL"),
    ("Gateway URL", "OTERYN_GATEWAY_URL"),
    ("OAuth client ID", "OTERYN_OAUTH_CLIENT_ID"),
    ("World reference (optional)", "OTERYN_WORLD"),
    (
        "Character UUIDv7 (optional preselect)",
        "OTERYN_CHARACTER_ID",
    ),
    ("Trust certificate path (PEM / DER)", "OTERYN_DEV_ROOT"),
];

/// Only public configuration is serializable. OAuth material never enters this type.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginSettings {
    pub platform_url: String,
    pub gateway_url: String,
    pub oauth_client_id: String,
    pub world_ref: String,
    pub character_id: String,
    pub dev_root: String,
}

impl LoginSettings {
    pub fn from_values(values: [String; 6]) -> Self {
        Self::from_stored_values(values.map(|value| value.trim().to_owned()))
    }

    fn from_stored_values(values: [String; 6]) -> Self {
        let [
            platform_url,
            gateway_url,
            oauth_client_id,
            world_ref,
            character_id,
            dev_root,
        ] = values;
        Self {
            platform_url,
            gateway_url,
            oauth_client_id,
            world_ref,
            character_id,
            dev_root,
        }
    }

    pub fn values(&self) -> [&str; 6] {
        [
            &self.platform_url,
            &self.gateway_url,
            &self.oauth_client_id,
            &self.world_ref,
            &self.character_id,
            &self.dev_root,
        ]
    }

    /// Explicit environment values seed/override saved settings, including on first run.
    pub fn with_env(self, lookup: impl Fn(&str) -> Option<String>) -> Self {
        self.with_env_fields(lookup).0
    }

    pub(crate) fn with_env_fields(
        self,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> (Self, [bool; 6]) {
        let mut supplied = [false; 6];
        let settings = Self::from_values(std::array::from_fn(|index| {
            let value = lookup(FIELDS[index].1);
            supplied[index] = value.is_some();
            value.unwrap_or_else(|| self.values()[index].to_owned())
        }));
        (settings, supplied)
    }

    pub fn validate(&self) -> Result<(), String> {
        for (index, value) in self.values().iter().enumerate() {
            Self::validate_field(index, value)?;
        }
        Ok(())
    }

    fn validate_field(index: usize, value: &str) -> Result<(), String> {
        // Gameplay trust is validated after the Gateway grant.
        if index < 5
            && ((value.trim().is_empty() && index < 3)
                || value.contains('\0')
                || value.len() > 4096)
        {
            return Err(lfmt!(
                "Enter a valid {}.",
                oteryn_client_ui::localization::tr(FIELDS[index].0)
            ));
        }
        // URLs are public settings, never a place for credentials or tokens.
        if index < 2
            && (value.contains(['@', '?', '#'])
                || value.chars().any(char::is_whitespace)
                || PlatformClientConfig::new(value).is_err())
        {
            let label = if index == 0 {
                tr!("Platform")
            } else {
                tr!("Gateway")
            };
            return Err(lfmt!(
                "{label} URL: use HTTPS (HTTP only on loopback), without credentials, query or fragment.",
                label = label
            ));
        }
        if index == 4 && !value.is_empty() && parse_uuid_v7(value).is_none() {
            return Err(tr!("Character: enter a canonical lowercase UUIDv7.").into());
        }
        Ok(())
    }

    pub fn config(&self) -> Result<NativeLoginConfig, String> {
        self.validate()?;
        NativeLoginConfig::from_env(|name| {
            FIELDS
                .iter()
                .position(|field| field.1 == name)
                .map(|index| self.values()[index].to_owned())
                .or_else(|| {
                    (name == "OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED")
                        .then(|| {
                            std::env::var(name)
                                .ok()
                                .or_else(|| test_server::remembered_devices(&self.platform_url))
                        })
                        .flatten()
                })
        })
        .map_err(|error| error.to_string())?
        .ok_or_else(|| tr!("Enter the Platform URL.").into())
    }
}

pub fn settings_path() -> Result<PathBuf, String> {
    crate::play::PreferenceStore::configuration_path("native-login.json")
        .ok_or_else(|| tr!("Cannot locate the user configuration directory.").into())
}

enum LoginAlert {
    Status(&'static str),
    Information(&'static str, String),
}

enum SignInGate {
    UpdateRequired,
    Maintenance(Instant),
}

pub struct LoginForm {
    pub settings: LoginSettings,
    connected: bool,
    pending: bool,
    retry: bool,
    gate: Option<SignInGate>,
    message: String,
    admission_advice: String,
    /// Title of the message box that presents `message`, until the player dismisses it.
    alert: Option<LoginAlert>,
}

impl LoginForm {
    pub fn new(settings: LoginSettings) -> Self {
        Self { settings, connected: false, pending: false, retry: false, gate: None, message: tr!("Enter connection settings and choose Save and sign in to select your World and Channel.").into(), alert: None, admission_advice: String::new() }
    }
    /// Action shown after a failed attempt starts a fresh browser admission.
    pub fn submit_caption(&self) -> &'static str {
        if self.retry {
            tr!("Retry sign-in")
        } else {
            tr!("Save and sign in")
        }
    }
    pub fn can_submit(&self) -> bool {
        !self.pending && !self.connected && !self.gate_blocks_sign_in()
    }
    fn gate_blocks_sign_in(&self) -> bool {
        match self.gate {
            Some(SignInGate::UpdateRequired) => true,
            Some(SignInGate::Maintenance(retry_at)) => Instant::now() < retry_at,
            None => false,
        }
    }
    pub fn offline(&mut self) {
        self.connected = false;
    }
    #[cfg(bevy_shell)]
    pub(crate) fn show_status(&self) -> bool {
        self.pending || self.gate_blocks_sign_in()
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    /// Progress while admission runs stays in the form; anything else opens the message box.
    pub fn feedback(&mut self, message: String) {
        if self.gate_blocks_sign_in() {
            return;
        }
        if !self.pending {
            self.alert = Some(LoginAlert::Status("Login"));
        }
        self.message = message;
    }
    /// An automatic reconnect is a pending sign-in: the form offers its Cancel, not a submit.
    #[cfg(bevy_shell)]
    pub(crate) fn start_reconnect(&mut self, message: String) {
        self.pending = true;
        self.alert = None;
        self.message = message;
    }
    /// A message box with its own short title (About, Survey, Login Error).
    pub fn inform(&mut self, title: &'static str, message: String) {
        self.alert = Some(LoginAlert::Information(title, message));
    }
    /// The open message box: its title and text.
    pub fn alert(&self) -> Option<(&'static str, &str)> {
        match self.alert.as_ref()? {
            LoginAlert::Status(title) => Some((title, &self.message)),
            LoginAlert::Information(title, message) => Some((title, message)),
        }
    }
    pub fn dismiss_alert(&mut self) {
        self.alert = None;
    }
    pub fn submit(&mut self) -> Result<NativeLoginConfig, String> {
        self.refresh_gate_message(Instant::now());
        if self.connected {
            return Err("Already connected. Log out before signing in again.".into());
        }
        if self.pending {
            return Err(tr!(
                "Sign-in is already running. Follow the current prompt or wait for it to time out."
            )
            .into());
        }
        if self.gate_blocks_sign_in() {
            return Err(self.message.clone());
        }
        self.gate = None;
        self.admission_advice.clear();
        let config = self.settings.config().inspect_err(|error| {
            self.message = error.clone();
            self.alert = Some(LoginAlert::Status("Login Error"));
        })?;
        self.pending = true;
        self.alert = None;
        self.message = tr!("Signing in. Choose your World and Channel when prompted, then complete browser sign-in if it opens.").into();
        Ok(config)
    }
}
