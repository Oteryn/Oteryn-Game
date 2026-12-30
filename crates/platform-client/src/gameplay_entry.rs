//! Public native entry errors and availability-before-credentials facade.

use crate::native_login::{NativeLoginClient, PublicClass, RetryPacing};
use crate::{PlatformClient, PlatformClientConfig};
use oteryn_foundation::CancellationToken;
use std::fmt::{self, Display, Formatter};
use std::time::{Duration, Instant};

/// The gameplay feature that requires Premium for admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PremiumAdmissionFeature {
    PremiumOnlyChannel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameplayEntryError {
    /// No native login is configured: the pre-native client never requests a route or credential.
    NativeProtocolUnavailable,
    /// The configured native login settings are unusable (URL, character id or dev root).
    InvalidConfiguration,
    /// The default selector requires an available character from the authenticated account.
    PreselectedCharacterUnavailable,
    /// The Platform directory does not list the configured World; nothing was requested.
    WorldUnavailable,
    DirectoryEmpty,
    DirectoryDisabled,
    DirectoryUnavailable,
    DirectoryInvalid,
    DirectoryRequestFailed,
    TopologySelectionRequired,
    TopologyUnavailable,
    CharacterWorldMismatch,
    ChannelFull,
    /// Terminal E1113. Neither an active character nor a transport failure is certain.
    AccountCharacterConflict,
    PremiumRequired {
        feature: Option<PremiumAdmissionFeature>,
    },
    ClientUpdateRequired {
        manual_download_url: String,
        updater_started: bool,
    },
    Maintenance {
        retry_at: Instant,
    },
    /// Login or admission ended with this FND-04A public class.
    Rejected(PublicClass),
}

impl Display for GameplayEntryError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NativeProtocolUnavailable => "native gameplay protocol is not available",
            Self::InvalidConfiguration => "native login configuration is invalid",
            Self::PreselectedCharacterUnavailable => {
                "Set OTERYN_CHARACTER_ID to an available character on this account."
            }
            Self::DirectoryEmpty => "No Worlds or Channels are available. Try signing in again later.",
            Self::DirectoryDisabled => "World and Channel selection is disabled on this Platform.",
            Self::DirectoryUnavailable => "The World and Channel registry is temporarily unavailable. Try signing in again later.",
            Self::DirectoryInvalid => "The Platform returned an invalid World and Channel directory.",
            Self::DirectoryRequestFailed => "The World and Channel directory could not be read. Try signing in again.",
            Self::TopologySelectionRequired => "Select a World and Channel to continue. For headless entry, set OTERYN_WORLD and OTERYN_CHANNEL.",
            Self::TopologyUnavailable => "The selected World or Channel is unavailable. Choose again when signing in.",
            Self::CharacterWorldMismatch => "This account has no available character in the selected World. Choose a different World when signing in.",
            Self::ChannelFull => "This channel is full.",
            Self::AccountCharacterConflict => "Account or character conflict (E1113). Check the selected account and character. If another session is open, log out or wait for it to end, then try again.",
            Self::PremiumRequired {
                feature: Some(PremiumAdmissionFeature::PremiumOnlyChannel),
            } => "Premium is required to enter this channel.",
            Self::PremiumRequired { feature: None } => "Premium is required.",
            Self::ClientUpdateRequired { .. } => "please update the client",
            Self::Maintenance { .. } => "the game is undergoing maintenance",
            Self::WorldUnavailable => "the selected World is not available",
            Self::Rejected(PublicClass::RetryLogin) => "login failed; please try again",
            Self::Rejected(PublicClass::AuthenticationRequired) => "please sign in again",
            Self::Rejected(PublicClass::TemporarilyUnavailable) => {
                "the game is temporarily unavailable; please try again later"
            }
            Self::Rejected(PublicClass::SessionUnavailable) => "the game session is unavailable",
            Self::Rejected(PublicClass::ClientUpdateRequired) => "please update the client",
            Self::Rejected(PublicClass::CharacterAlreadyActive) => {
                "this character is already in game"
            }
        })
    }
}

impl std::error::Error for GameplayEntryError {}

impl GameplayEntryError {
    /// The variant and public class as one stable snake_case name, without any payload (no
    /// URL, time or feature), so diagnostics and automation can name the failure.
    #[must_use]
    pub const fn class(&self) -> &'static str {
        match self {
            Self::NativeProtocolUnavailable => "native_protocol_unavailable",
            Self::InvalidConfiguration => "invalid_configuration",
            Self::PreselectedCharacterUnavailable => "preselected_character_unavailable",
            Self::WorldUnavailable => "world_unavailable",
            Self::DirectoryEmpty => "directory_empty",
            Self::DirectoryDisabled => "directory_disabled",
            Self::DirectoryUnavailable => "directory_unavailable",
            Self::DirectoryInvalid => "directory_invalid",
            Self::DirectoryRequestFailed => "directory_request_failed",
            Self::TopologySelectionRequired => "topology_selection_required",
            Self::TopologyUnavailable => "topology_unavailable",
            Self::CharacterWorldMismatch => "character_world_mismatch",
            Self::ChannelFull => "channel_full",
            // Retain the protocol's public class for diagnostics and automation.
            Self::AccountCharacterConflict => "rejected_session_unavailable",
            Self::PremiumRequired { .. } => "premium_required",
            Self::ClientUpdateRequired { .. } => "client_update_required",
            Self::Maintenance { .. } => "maintenance",
            Self::Rejected(class) => match class {
                PublicClass::RetryLogin => "rejected_retry_login",
                PublicClass::AuthenticationRequired => "rejected_authentication_required",
                PublicClass::TemporarilyUnavailable => "rejected_temporarily_unavailable",
                PublicClass::SessionUnavailable => "rejected_session_unavailable",
                PublicClass::ClientUpdateRequired => "rejected_client_update_required",
                PublicClass::CharacterAlreadyActive => "rejected_character_already_active",
            },
        }
    }
}

/// Checks the selected World before the composition root requests any credential.
pub async fn check_world(
    platform: &PlatformClientConfig,
    world_ref: &str,
    cancellation: CancellationToken,
) -> Result<(), GameplayEntryError> {
    let directory = PlatformClient::new(platform.clone())
        .map_err(|_error| GameplayEntryError::InvalidConfiguration)?
        .fetch_directory(cancellation)
        .await
        .map_err(|_error| GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable))?;
    if !directory
        .worlds
        .iter()
        .any(|world| world.world_ref.as_str() == world_ref)
    {
        return Err(GameplayEntryError::WorldUnavailable);
    }
    Ok(())
}

/// Builds the native admission facade with the configured retry pacing.
pub fn login_client(
    platform: &PlatformClientConfig,
    gateway: &PlatformClientConfig,
    oauth_client_id: &str,
    retry_unit: Duration,
) -> Result<NativeLoginClient, GameplayEntryError> {
    NativeLoginClient::new(platform, gateway, oauth_client_id)
        .map_err(|_error| GameplayEntryError::InvalidConfiguration)
        .map(|client| {
            client.with_pacing(RetryPacing {
                unit: retry_unit,
                ..RetryPacing::CONTRACT
            })
        })
}

#[cfg(test)]
mod class_tests {
    use super::*;

    #[test]
    fn class_names_the_variant_and_public_class_without_payload() {
        assert_eq!(
            GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable).class(),
            "rejected_temporarily_unavailable"
        );
        assert_eq!(
            GameplayEntryError::ClientUpdateRequired {
                manual_download_url: "https://example.invalid/secret-path".to_owned(),
                updater_started: false,
            }
            .class(),
            "client_update_required"
        );
        assert_eq!(
            GameplayEntryError::TopologyUnavailable.class(),
            "topology_unavailable"
        );
    }
}
