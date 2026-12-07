use crate::{EnforcementId, SessionGeneration};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const CHARACTER_RESCUE: &str = "character.rescue.teleport";
pub const CHARACTER_RESCUE_PERMISSION: &str = "game.player.rescue";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CharacterRescueParams {
    pub channel_id: EnforcementId,
    pub expected_location_revision: LocationRevision,
    pub stuck_evidence_ref: EvidenceReference,
    pub safe_destination_id: SafeDestinationId,
    pub destination_policy_revision: SessionGeneration,
    pub expected_session_generation: Option<SessionGeneration>,
    pub preview_digest: Option<RescuePreviewDigest>,
}

impl CharacterRescueParams {
    /// Bind preview and execution to their common intent, before resolving Game state.
    pub fn intent_digest(&self, request: &crate::Request) -> Result<String, crate::WireError> {
        let mut params = serde_json::to_value(self)?;
        params
            .as_object_mut()
            .ok_or("invalid rescue params")?
            .remove("preview_digest");
        crate::digest(&(
            "character.rescue.teleport.intent.v1",
            &request.target,
            &request.actor.admin_id,
            &request.reason,
            params,
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CharacterRescueResult {
    pub prior_location_ref: String,
    pub resolved_destination_id: SafeDestinationId,
    pub location_revision: LocationRevision,
    pub relocation_receipt: EnforcementId,
}

macro_rules! checked_string {
    ($name:ident, $max:literal, $pattern:literal, $validate:expr) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[schemars(!try_from)]
        #[serde(try_from = "String")]
        pub struct $name(#[schemars(length(max = $max), regex(pattern = $pattern))] String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                if value.len() <= $max && ($validate)(&value) {
                    Ok(Self(value))
                } else {
                    Err(concat!("invalid ", stringify!($name)))
                }
            }
        }
    };
}

fn positive_decimal(value: &str) -> bool {
    !value.starts_with(['+', '0']) && value.parse::<u64>().is_ok_and(|n| n != 0)
}

checked_string!(
    LocationRevision,
    41,
    "^[1-9][0-9]{0,19}:[1-9][0-9]{0,19}$",
    |value: &str| value
        .split_once(':')
        .is_some_and(|(lease, sequence)| { positive_decimal(lease) && positive_decimal(sequence) })
);

checked_string!(
    EvidenceReference,
    160,
    "^[A-Za-z0-9][A-Za-z0-9._:/-]*$",
    |value: &str| value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
);

checked_string!(
    SafeDestinationId,
    64,
    "^[a-z][a-z0-9_-]*$",
    |value: &str| value.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
);

checked_string!(
    RescuePreviewDigest,
    43,
    "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$",
    |value: &str| {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        value.len() == 43 && URL_SAFE_NO_PAD.decode(value).is_ok_and(|b| b.len() == 32)
    }
);

/// Include the case in both owner receipt lookup and lost-reply reconciliation.
pub(crate) fn receipt_binding(request: &crate::Request) -> Result<String, crate::WireError> {
    crate::digest(&(
        CHARACTER_RESCUE,
        request.operation_version,
        request.dry_run,
        &request.target,
        &request.actor.admin_id,
        &request.reason,
        &request.params,
    ))
}
