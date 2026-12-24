//! `CHARACTER_AUTHENTICATED_BOOTSTRAP_INTENT_V1` consumer data, contract versions 4 and 5.
//!
//! Version 4 requires the creation vocation, bound together with sex in tag 4. Version 5 is
//! version 4 without `requested_vocation`, for a World whose players choose in the game; its
//! binding is the tag 3 layout, so the receipt stores the version beside the binding.
//! The requested name follows naming policy revision 1 ([`CharacterName`]).
//! Versions 1 through 3 are retired and refused.
//!
//! The Platform Account authority owns and authenticates the intent; Game only
//! decodes the exact bounded producer wire and binds it to the Character
//! operation receipt. Only the `OPERATOR_CONTROL_PLANE_BOOTSTRAP` variant is
//! enabled. Outside this crate a [`CharacterBootstrapIntentV1`] is obtained only
//! from [`read_authenticated_intent`], which couples the strict decoder to the
//! purpose-separated TLS 1.3 mTLS reconciliation read and the configured issuer
//! trust; there is no public constructor from caller-supplied bytes or fields.

use crate::domain::appearance::Sex;
use crate::domain::character_name::CharacterName;
use crate::domain::{AccountId, WorldId};
use crate::native_admission_source::{
    QueuePermit, SourceError, descriptor::ProducerDescriptor, read_character_bootstrap_intent,
};
use serde::Deserialize;

/// The contract version of one bootstrap operation, chosen by whoever reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapVersion {
    /// Version 4.
    WithVocation,
    /// Version 5.
    WithoutVocation,
}

impl BootstrapVersion {
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::WithVocation => 4,
            Self::WithoutVocation => 5,
        }
    }
}

pub const VARIANT: &str = "OPERATOR_CONTROL_PLANE_BOOTSTRAP";
pub const ISSUER_AUTHORITY: &str = "OTERYN_PLATFORM_CHARACTER_AUTHORITY";
pub const OPERATION: &str = "INITIAL_CHARACTER_BOOTSTRAP";
pub const AUDIENCE: &str = "OTERYN_GAME_CHARACTER_AUTHORITY";
pub const MAX_RESPONSE_BYTES: usize = 4096;
/// Technical transport/reconciliation bound of the producer contract.
pub const MAX_TTL_SECONDS: i64 = 300;
const MAX_REVISION_BYTES: usize = 128;
/// Binding format tag of the operator variant of the Platform Character authority
/// for the Game Character audience. The constant fields are implied by the tag.
/// Tag 2 is historical. Tag 3 is the layout without a vocation, shared by the
/// retired version 3 and by version 5: the startup integrity check expects it
/// for every root without a creation vocation.
const BINDING_TAG_WITH_VOCATION: u8 = 4;
const BINDING_TAG_WITHOUT_VOCATION: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidIntent;

/// One authenticated, immutable Platform bootstrap decision.
#[derive(Clone, PartialEq, Eq)]
pub struct CharacterBootstrapIntentV1 {
    issuer_decision_id: [u8; 16],
    source_revision: i64,
    operation_id: [u8; 16],
    account_id: AccountId,
    target_world_id: WorldId,
    requested_name: CharacterName,
    requested_sex: Sex,
    /// `None` exactly for contract version 5.
    requested_vocation: Option<String>,
    profile_revision: String,
    ruleset_revision: String,
    content_revision: String,
    starter_template_revision: String,
    issued_at_source: i64,
    expires_at_source: i64,
}

// Player-linked identities are never written to diagnostics.
impl std::fmt::Debug for CharacterBootstrapIntentV1 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CharacterBootstrapIntentV1")
            .field("source_revision", &self.source_revision)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    contract_version: u8,
    variant: String,
    issuer_authority: String,
    issuer_decision_id: String,
    source_revision: String,
    operation_id: String,
    operation: String,
    account_id: String,
    target_world_id: String,
    requested_name: String,
    requested_sex: String,
    #[serde(default, deserialize_with = "present")]
    requested_vocation: Option<String>,
    interpretation_context: WireContext,
    issued_at_source: String,
    expires_at_source: String,
    audience: String,
}

/// A member that is there is a string: `null` is not a spelling of absence.
fn present<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<String>, D::Error> {
    String::deserialize(value).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireContext {
    profile_revision: String,
    ruleset_revision: String,
    content_revision: String,
    starter_template_revision: String,
}

impl CharacterBootstrapIntentV1 {
    #[must_use]
    pub const fn issuer_decision_id(&self) -> [u8; 16] {
        self.issuer_decision_id
    }
    #[must_use]
    pub const fn source_revision(&self) -> i64 {
        self.source_revision
    }
    #[must_use]
    pub const fn operation_id(&self) -> [u8; 16] {
        self.operation_id
    }
    #[must_use]
    pub const fn account_id(&self) -> AccountId {
        self.account_id
    }
    #[must_use]
    pub const fn target_world_id(&self) -> WorldId {
        self.target_world_id
    }
    #[must_use]
    pub const fn requested_name(&self) -> &CharacterName {
        &self.requested_name
    }
    #[must_use]
    pub const fn requested_sex(&self) -> Sex {
        self.requested_sex
    }
    #[must_use]
    pub fn requested_vocation(&self) -> Option<&str> {
        self.requested_vocation.as_deref()
    }
    #[must_use]
    pub const fn version(&self) -> BootstrapVersion {
        match self.requested_vocation {
            Some(_) => BootstrapVersion::WithVocation,
            None => BootstrapVersion::WithoutVocation,
        }
    }
    #[must_use]
    pub fn interpretation(&self) -> [&str; 4] {
        [
            &self.profile_revision,
            &self.ruleset_revision,
            &self.content_revision,
            &self.starter_template_revision,
        ]
    }
    #[must_use]
    pub const fn issued_at_source(&self) -> i64 {
        self.issued_at_source
    }
    #[must_use]
    pub const fn expires_at_source(&self) -> i64 {
        self.expires_at_source
    }

    /// Complete canonical semantic binding retained with the operation receipt.
    /// Equal operation identity with any other binding is conflicting reuse.
    #[must_use]
    pub fn binding(&self) -> Vec<u8> {
        let mut value = Vec::with_capacity(1 + 16 * 4 + 8 * 3 + 5 * (2 + MAX_REVISION_BYTES));
        value.push(match self.requested_vocation {
            Some(_) => BINDING_TAG_WITH_VOCATION,
            None => BINDING_TAG_WITHOUT_VOCATION,
        });
        value.extend_from_slice(&self.issuer_decision_id);
        value.extend_from_slice(&self.source_revision.to_be_bytes());
        value.extend_from_slice(&self.operation_id);
        value.extend_from_slice(self.account_id.as_bytes());
        value.extend_from_slice(self.target_world_id.as_bytes());
        value.extend_from_slice(&self.issued_at_source.to_be_bytes());
        value.extend_from_slice(&self.expires_at_source.to_be_bytes());
        for part in self.interpretation() {
            // Revisions are at most 128 bytes, so the length always fits.
            value.extend_from_slice(&(part.len() as u16).to_be_bytes());
            value.extend_from_slice(part.as_bytes());
        }
        // A name is at most 29 bytes.
        let name = self.requested_name.as_str();
        value.extend_from_slice(&(name.len() as u16).to_be_bytes());
        value.extend_from_slice(name.as_bytes());
        value.push(match self.requested_sex {
            Sex::Female => 1,
            Sex::Male => 2,
        });
        if let Some(vocation) = &self.requested_vocation {
            value.push(vocation.len() as u8);
            value.extend_from_slice(vocation.as_bytes());
        }
        value
    }
}

/// Canonical lower-case UUID text of any RFC version 1-8.
fn uuid(value: &str) -> Result<[u8; 16], InvalidIntent> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || !matches!(bytes[14], b'1'..=b'8')
        || !matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
    {
        return Err(InvalidIntent);
    }
    let mut out = [0u8; 16];
    let mut nibbles = bytes
        .iter()
        .enumerate()
        .filter(|(index, _)| !matches!(index, 8 | 13 | 18 | 23));
    for byte in &mut out {
        let mut next = || -> Result<u8, InvalidIntent> {
            match nibbles.next() {
                Some((_, digit @ b'0'..=b'9')) => Ok(digit - b'0'),
                Some((_, digit @ b'a'..=b'f')) => Ok(digit - b'a' + 10),
                _ => Err(InvalidIntent),
            }
        };
        *byte = (next()? << 4) | next()?;
    }
    if [8, 13, 18, 23].iter().any(|&index| bytes[index] != b'-') {
        return Err(InvalidIntent);
    }
    Ok(out)
}

/// Canonical decimal (`0|[1-9][0-9]*`) within `minimum..=i64::MAX`.
fn decimal(value: &str, minimum: i64) -> Result<i64, InvalidIntent> {
    if value.is_empty()
        || value.len() > 19
        || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(InvalidIntent);
    }
    let parsed = value.parse::<i64>().map_err(|_| InvalidIntent)?;
    if parsed < minimum {
        return Err(InvalidIntent);
    }
    Ok(parsed)
}

fn revision(value: String) -> Result<String, InvalidIntent> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_REVISION_BYTES
        || !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(b))
    {
        return Err(InvalidIntent);
    }
    Ok(value)
}

/// [`decode_producer_response_version`] for contract version 4.
pub fn decode_producer_response(
    raw: &[u8],
    expected_operation_id: [u8; 16],
) -> Result<CharacterBootstrapIntentV1, InvalidIntent> {
    decode_producer_response_version(raw, expected_operation_id, BootstrapVersion::WithVocation)
}

/// Strictly decode one producer response for the exact requested operation and
/// contract version.
/// Unknown, duplicate or missing members, any other variant, issuer, operation
/// or audience, non-canonical identities or numbers and an out-of-bound source
/// validity window are rejected.
pub fn decode_producer_response_version(
    raw: &[u8],
    expected_operation_id: [u8; 16],
    version: BootstrapVersion,
) -> Result<CharacterBootstrapIntentV1, InvalidIntent> {
    if raw.is_empty() || raw.len() > MAX_RESPONSE_BYTES {
        return Err(InvalidIntent);
    }
    let wire: Wire = serde_json::from_slice(raw).map_err(|_| InvalidIntent)?;
    if wire.contract_version != version.number()
        || wire.variant != VARIANT
        || wire.issuer_authority != ISSUER_AUTHORITY
        || wire.operation != OPERATION
        || wire.audience != AUDIENCE
    {
        return Err(InvalidIntent);
    }
    let operation_id = uuid(&wire.operation_id)?;
    // Game operation identities are UUIDv7 (version and RFC variant).
    if operation_id != expected_operation_id
        || operation_id[6] >> 4 != 7
        || operation_id[8] & 0xc0 != 0x80
    {
        return Err(InvalidIntent);
    }
    let issued_at_source = decimal(&wire.issued_at_source, 0)?;
    let expires_at_source = decimal(&wire.expires_at_source, 0)?;
    if expires_at_source <= issued_at_source
        || expires_at_source - issued_at_source > MAX_TTL_SECONDS
    {
        return Err(InvalidIntent);
    }
    Ok(CharacterBootstrapIntentV1 {
        issuer_decision_id: uuid(&wire.issuer_decision_id)?,
        source_revision: decimal(&wire.source_revision, 1)?,
        operation_id,
        account_id: AccountId::from_bytes(uuid(&wire.account_id)?).map_err(|_| InvalidIntent)?,
        target_world_id: WorldId::from_bytes(uuid(&wire.target_world_id)?)
            .map_err(|_| InvalidIntent)?,
        requested_name: CharacterName::parse(&wire.requested_name).map_err(|_| InvalidIntent)?,
        requested_sex: match wire.requested_sex.as_str() {
            "Female" => Sex::Female,
            "Male" => Sex::Male,
            _ => return Err(InvalidIntent),
        },
        requested_vocation: match (version, wire.requested_vocation.as_deref()) {
            (
                BootstrapVersion::WithVocation,
                Some("Knight" | "Paladin" | "Sorcerer" | "Druid" | "Monk"),
            )
            | (BootstrapVersion::WithoutVocation, None) => wire.requested_vocation,
            _ => return Err(InvalidIntent),
        },
        profile_revision: revision(wire.interpretation_context.profile_revision)?,
        ruleset_revision: revision(wire.interpretation_context.ruleset_revision)?,
        content_revision: revision(wire.interpretation_context.content_revision)?,
        starter_template_revision: revision(wire.interpretation_context.starter_template_revision)?,
        issued_at_source,
        expires_at_source,
    })
}

/// Why an authenticated intent read produced no intent.
#[derive(Debug)]
pub enum IntentReadError {
    /// Transport, peer authentication or producer outcome (bounded unavailable).
    Source(SourceError),
    /// The authenticated producer body is not an exact decision of the requested version.
    Invalid(InvalidIntent),
}

/// Read one operation's current intent from the configured Platform issuer over
/// the authenticated mTLS route and strictly decode that exact body. This is
/// the only public way to obtain a [`CharacterBootstrapIntentV1`].
pub async fn read_authenticated_intent(
    descriptor: &ProducerDescriptor,
    operation_id: [u8; 16],
    version: BootstrapVersion,
    permit: &mut QueuePermit<'_>,
) -> Result<CharacterBootstrapIntentV1, IntentReadError> {
    let request = encode_read_request(operation_id, version);
    let raw = read_character_bootstrap_intent(descriptor, &request, permit)
        .await
        .map_err(IntentReadError::Source)?;
    decode_producer_response_version(&raw, operation_id, version).map_err(IntentReadError::Invalid)
}

/// Game-owned Character interpretation context. The current value is durable
/// operator configuration (`configure_character_interpretation`) that bootstrap
/// resolves inside its own transaction. Intent revisions are requested context,
/// never authority: bootstrap commits only when they equal it exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterInterpretationV1 {
    revisions: [String; 4],
}

impl CharacterInterpretationV1 {
    pub fn new(
        profile_revision: &str,
        ruleset_revision: &str,
        content_revision: &str,
        starter_template_revision: &str,
    ) -> Result<Self, InvalidIntent> {
        Ok(Self {
            revisions: [
                revision(profile_revision.to_owned())?,
                revision(ruleset_revision.to_owned())?,
                revision(content_revision.to_owned())?,
                revision(starter_template_revision.to_owned())?,
            ],
        })
    }

    #[must_use]
    pub fn revisions(&self) -> [&str; 4] {
        [
            &self.revisions[0],
            &self.revisions[1],
            &self.revisions[2],
            &self.revisions[3],
        ]
    }

    #[must_use]
    pub fn admits(&self, intent: &CharacterBootstrapIntentV1) -> bool {
        self.revisions
            .iter()
            .map(String::as_str)
            .eq(intent.interpretation())
    }
}

/// Exact bounded reconciliation request body for one operation.
#[must_use]
pub fn encode_read_request(operation_id: [u8; 16], version: BootstrapVersion) -> String {
    let hex: String = operation_id.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{{\"contract_version\":{},\"operation_id\":\"{}-{}-{}-{}-{}\"}}",
        version.number(),
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
#[path = "character_bootstrap_intent/tests.rs"]
mod tests;
