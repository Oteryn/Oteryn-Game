use crate::{EnforcementId, SessionGeneration};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildRenameParams {
    pub guild_id: EnforcementId,
    pub expected_revision: SessionGeneration,
    #[serde(deserialize_with = "decode_name")]
    #[schemars(length(min = 2, max = 29), regex(pattern = "^[A-Za-z]+( [A-Za-z]+)*$"))]
    pub name: String,
    #[serde(
        default,
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildRenameResult {
    pub guild_id: EnforcementId,
    pub previous_name: String,
    pub name: String,
    pub previous_revision: SessionGeneration,
    pub revision: SessionGeneration,
}

fn decode_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    if !(2..=29).contains(&name.len())
        || !name
            .split(' ')
            .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphabetic()))
    {
        return Err(serde::de::Error::custom("invalid Guild name"));
    }
    Ok(name)
}
