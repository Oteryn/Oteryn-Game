//! Operation-specific ADM-G10 v1 payloads, independent of delivery and effect authorization.
use crate::ErrorCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

fn present<'de, D, T>(decoder: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(decoder).map(Some)
}

fn valid_digest(value: &str) -> bool {
    let mut bytes = [0; 32];
    URL_SAFE_NO_PAD.decode_slice(value, &mut bytes) == Ok(32)
}

fn canonical_u64(value: &str) -> Option<u64> {
    let number = value.parse::<u64>().ok()?;
    (number.to_string() == value).then_some(number)
}

fn nonnegative_i64(value: &str) -> bool {
    canonical_u64(value)
        .and_then(|n| i64::try_from(n).ok())
        .is_some()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GmGrantParams {
    #[schemars(regex(pattern = "^[A-Za-z0-9_.@-]{1,64}$"))]
    pub principal: String,
    #[schemars(regex(pattern = "^[0-9a-f]{64}$"))]
    pub expected_roster_revision: String,
    #[schemars(regex(pattern = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"), extend("format" = "date-time"))]
    pub grant_expires_at: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(
        with = "String",
        regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$")
    )]
    pub preview_digest: Option<String>,
}

impl GmGrantParams {
    pub fn decode(params: Value) -> Result<Self, ErrorCode> {
        let params: Self =
            serde_json::from_value(params).map_err(|_| ErrorCode::AdmInvalidParams)?;
        let expiry = params.grant_expires_at.as_bytes();
        if params.principal.is_empty()
            || params.principal.len() > 64
            || !params
                .principal
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.@-".contains(&c))
            || params.expected_roster_revision.len() != 64
            || !params
                .expected_roster_revision
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || expiry.len() != 20
            || expiry.iter().enumerate().any(|(i, &c)| match i {
                4 | 7 => c != b'-',
                10 => c != b'T',
                13 | 16 => c != b':',
                19 => c != b'Z',
                _ => !c.is_ascii_digit(),
            })
            || !params.preview_digest.as_deref().is_none_or(valid_digest)
        {
            return Err(ErrorCode::AdmInvalidParams);
        }
        Ok(params)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum GrantedRole {
    GM,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrantActivation {
    PendingRosterReload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GmGrantResult {
    #[schemars(regex(pattern = "^[A-Za-z0-9_.@-]{1,64}$"))]
    pub principal: String,
    pub role: GrantedRole,
    #[schemars(regex(pattern = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"), extend("format" = "date-time"))]
    pub grant_expires_at: String,
    pub activation: GrantActivation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatsSetParams {
    #[schemars(regex(pattern = "^[1-9][0-9]{0,19}$"))]
    pub expected_character_revision: String,
    pub changes: StatChanges,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(
        with = "String",
        regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$")
    )]
    pub preview_digest: Option<String>,
}

impl StatsSetParams {
    pub fn decode(params: Value) -> Result<Self, ErrorCode> {
        let params: Self =
            serde_json::from_value(params).map_err(|_| ErrorCode::AdmInvalidParams)?;
        if !canonical_u64(&params.expected_character_revision).is_some_and(|n| n > 0)
            || !params.preview_digest.as_deref().is_none_or(valid_digest)
            || !params.changes.valid()
        {
            return Err(ErrorCode::AdmInvalidParams);
        }
        Ok(params)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatsSetResult {
    pub before: StatChanges,
    pub after: StatChanges,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("minProperties" = 1))]
pub struct StatChanges {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatProgression")]
    pub progression: Option<StatProgression>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkills")]
    pub skills: Option<StatSkills>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatMagic")]
    pub magic: Option<StatMagic>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "i32", range(min = 1))]
    pub health: Option<i32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "i32", range(min = 0))]
    pub mana: Option<i32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "u32")]
    pub capacity_centi_ounces: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "u16", range(max = 2520))]
    pub stamina_minutes: Option<u16>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Vec<String>", length(max = 32), extend("uniqueItems" = true))]
    pub blessings: Option<Vec<String>>,
}

impl StatChanges {
    fn valid(&self) -> bool {
        self != &Self::default()
            && self
                .progression
                .as_ref()
                .is_none_or(|p| p.level > 0 && nonnegative_i64(&p.total_experience))
            && self.skills.as_ref().is_none_or(StatSkills::valid)
            && self
                .magic
                .as_ref()
                .is_none_or(|m| m.level <= 1000 && nonnegative_i64(&m.mana_spent))
            && self.health.is_none_or(|value| value > 0)
            && self.mana.is_none_or(|value| value >= 0)
            && self.stamina_minutes.is_none_or(|value| value <= 2520)
            && self.blessings.as_ref().is_none_or(|keys| {
                keys.len() <= 32
                    && keys.windows(2).all(|pair| pair[0] < pair[1])
                    && keys.iter().all(|key| {
                        key.len() <= 128
                            && key
                                .as_bytes()
                                .first()
                                .is_some_and(u8::is_ascii_alphanumeric)
                            && key
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
                    })
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatProgression {
    #[schemars(range(min = 1))]
    pub level: u32,
    #[schemars(regex(pattern = "^(0|[1-9][0-9]{0,18})$"))]
    pub total_experience: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatMagic {
    #[schemars(range(max = 1000))]
    pub level: u16,
    #[schemars(regex(pattern = "^(0|[1-9][0-9]{0,18})$"))]
    pub mana_spent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatSkill {
    #[schemars(range(min = 10, max = 1000))]
    pub level: u16,
    #[schemars(regex(pattern = "^(0|[1-9][0-9]{0,18})$"))]
    pub tries: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("minProperties" = 1))]
pub struct StatSkills {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub fist: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub club: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub sword: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub axe: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub distance: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub shielding: Option<StatSkill>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "StatSkill")]
    pub fishing: Option<StatSkill>,
}

impl StatSkills {
    fn valid(&self) -> bool {
        self != &Self::default()
            && [
                &self.fist,
                &self.club,
                &self.sword,
                &self.axe,
                &self.distance,
                &self.shielding,
                &self.fishing,
            ]
            .into_iter()
            .flatten()
            .all(|skill| (10..=1000).contains(&skill.level) && nonnegative_i64(&skill.tries))
    }
}

#[cfg(test)]
#[path = "adm_g10_tests.rs"]
mod tests;

/// The local node receipt carries result-envelope metadata separately from its
/// operation-specific public payload.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeGmGrantResult {
    pub value: GmGrantResult,
    pub audit_event_id: Option<String>,
    pub effective_revision: String,
}

impl From<NodeGmGrantResult> for GmGrantResult {
    fn from(value: NodeGmGrantResult) -> Self {
        value.value
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeStatsSetResult {
    pub value: Box<StatsSetResult>,
    pub audit_event_id: Option<String>,
    pub effective_revision: String,
}

impl From<Box<NodeStatsSetResult>> for Box<StatsSetResult> {
    fn from(value: Box<NodeStatsSetResult>) -> Self {
        value.value
    }
}

pub fn result_metadata(result: &crate::NodeResult) -> Option<(&str, &str)> {
    match result {
        crate::NodeResult::PlayerGmGrant(result) => Some((
            result.audit_event_id.as_deref()?,
            &result.effective_revision,
        )),
        crate::NodeResult::PlayerStatsSet(result) => Some((
            result.audit_event_id.as_deref()?,
            &result.effective_revision,
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GmGrantImpact {
    pub environment: String,
    pub roster_revision: String,
    pub enrollment_revision: String,
    pub key_fingerprint: String,
    pub grant_revision: String,
    pub character_revision: String,
    pub admission_revision: String,
    pub lease_generation: String,
    pub channel_id: Option<String>,
    pub session: Option<crate::PreviewSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatsSetImpact {
    pub environment: String,
    pub character_revision: String,
    pub next_character_revision: String,
    pub admission_revision: String,
    pub lease_generation: String,
    pub ruleset_revision: String,
    pub content_revision: String,
    pub changes: StatsSetResult,
    pub before_vitals: (i32, i32),
    pub after_vitals: (i32, i32),
    pub before_capacity: String,
    pub after_capacity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueChangeImpact {
    PlayerGmGrant(Box<GmGrantImpact>),
    PlayerStatsSet(Box<StatsSetImpact>),
}

impl crate::EffectPreviewImpact for ValueChangeImpact {
    fn operation(&self) -> &str {
        match self {
            Self::PlayerGmGrant(_) => crate::Operation::PlayerGmGrant.name(),
            Self::PlayerStatsSet(_) => crate::Operation::PlayerStatsSet.name(),
        }
    }
}
