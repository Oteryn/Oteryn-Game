use super::{LoginAlert, LoginForm, SignInGate};
use crate::GameplayEntryError;
use oteryn_platform_client::native_login::PublicClass;
use std::time::Instant;

pub fn error_text(error: GameplayEntryError) -> String {
    match error {
        #[cfg(target_os = "linux")]
        GameplayEntryError::ClientUpdateRequired { manual_download_url, .. } => {
            return lfmt!("Update the Oteryn Linux package at {manual_download_url}, then sign in again.", manual_download_url = manual_download_url);
        }
        GameplayEntryError::NativeProtocolUnavailable => {
            tr!("Enter connection settings and choose Save and sign in.")
        }
        GameplayEntryError::InvalidConfiguration => {
            tr!(
                "Check Platform and Gateway URLs, OAuth client ID, optional character preselect and the trust certificate path, then sign in again."
            )
        }
        #[cfg(not(target_os = "linux"))]
        GameplayEntryError::ClientUpdateRequired { manual_download_url, updater_started } => {
            return if updater_started {
                lfmt!("Update required. Oteryn will restart after the update. Manual download at {manual_download_url}", manual_download_url = manual_download_url)
            } else {
                lfmt!("Update required. Download the current client at {manual_download_url}, then sign in again.", manual_download_url = manual_download_url)
            };
        }
        GameplayEntryError::PreselectedCharacterUnavailable => return error.to_string(),
        GameplayEntryError::Maintenance { .. } => tr!("Sign-in was paused for maintenance."),
        GameplayEntryError::DirectoryEmpty => tr!("No Worlds or Channels are available. Try signing in again later."),
        GameplayEntryError::DirectoryDisabled => tr!("World and Channel selection is disabled on this Platform."),
        GameplayEntryError::DirectoryUnavailable => tr!("The World and Channel registry is temporarily unavailable. Try signing in again later."),
        GameplayEntryError::DirectoryInvalid => tr!("The Platform returned an invalid World and Channel directory."),
        GameplayEntryError::DirectoryRequestFailed => tr!("The World and Channel directory could not be read. Try signing in again."),
        GameplayEntryError::TopologySelectionRequired => tr!("Select a World and Channel to continue. For headless entry, set OTERYN_WORLD and OTERYN_CHANNEL."),
        GameplayEntryError::TopologyUnavailable => tr!("The selected World or Channel is unavailable. Choose again when signing in."),
        GameplayEntryError::CharacterWorldMismatch => tr!("This account has no available character in the selected World. Choose a different World when signing in."),
        GameplayEntryError::ChannelFull => tr!("This channel is full."),
        GameplayEntryError::AccountCharacterConflict => tr!("Account or character conflict (E1113). Check the selected account and character. If another session is open, log out or wait for it to end, then try again."),
        GameplayEntryError::PremiumRequired { .. } => return error.to_string(),
        GameplayEntryError::WorldUnavailable => {
            tr!(
                "World is absent from the Platform directory. Check the World reference and Platform URL, then sign in again."
            )
        }
        GameplayEntryError::Rejected(
            PublicClass::RetryLogin | PublicClass::AuthenticationRequired,
        ) => {
            tr!(
                "Browser sign-in failed or expired. Check the OAuth client ID and complete a fresh browser sign-in within five minutes."
            )
        }
        GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable) => {
            tr!(
                "Connection unavailable. Check your network and the Platform/Gateway URLs; if correct, try again later."
            )
        }
        GameplayEntryError::Rejected(PublicClass::SessionUnavailable) => {
            tr!(
                "Game connection ended or could not be established. Check your network and trust certificate; sign in again. Contact the operator if this repeats."
            )
        }
        GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired) => {
            #[cfg(target_os = "linux")]
            let message = tr!("Update the Oteryn Linux package, then sign in again.");
            #[cfg(not(target_os = "linux"))]
            let message = tr!("Install the current Oteryn client, then sign in again.");
            message
        }
        GameplayEntryError::Rejected(PublicClass::CharacterAlreadyActive) => {
            tr!(
                "Character is already active. Log out its other session or wait for it to end, then sign in again."
            )
        }
    }.into()
}

pub(super) fn maintenance_text(retry_at: Instant, now: Instant) -> String {
    let remaining = retry_at.saturating_duration_since(now);
    if remaining.is_zero() {
        return tr!("The maintenance wait has ended. You can sign in again.").into();
    }
    let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    lfmt!(
        "Oteryn is undergoing maintenance. Try signing in again in {seconds} s.",
        seconds = seconds
    )
}

impl LoginForm {
    pub fn refresh_gate_message(&mut self, now: Instant) {
        if let Some(SignInGate::Maintenance(retry_at)) = self.gate {
            self.message = maintenance_text(retry_at, now);
            self.append_admission_advice();
            if now >= retry_at {
                self.gate = None;
            }
        }
    }

    pub fn finish(&mut self, result: Result<(), GameplayEntryError>) {
        self.finish_with_advice(result, String::new());
    }

    pub(crate) fn finish_with_advice(
        &mut self,
        result: Result<(), GameplayEntryError>,
        advice: String,
    ) {
        self.admission_advice = advice;
        self.pending = false;
        self.connected = result.is_ok();
        self.retry = result.is_err();
        self.alert = result.is_err().then_some(LoginAlert::Status("Login Error"));
        self.gate = match &result {
            Err(
                GameplayEntryError::ClientUpdateRequired { .. }
                | GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired),
            ) => Some(SignInGate::UpdateRequired),
            Err(GameplayEntryError::Maintenance { retry_at }) => {
                Some(SignInGate::Maintenance(*retry_at))
            }
            _ => None,
        };
        self.message = result.map_or_else(error_text, |()| tr!("Connected.").into());
        if matches!(self.gate, Some(SignInGate::Maintenance(_))) {
            self.refresh_gate_message(Instant::now());
        } else {
            self.append_admission_advice();
        }
    }

    fn append_admission_advice(&mut self) {
        if !self.admission_advice.is_empty() {
            self.message.push('\n');
            self.message.push_str(&self.admission_advice);
        }
    }
}
