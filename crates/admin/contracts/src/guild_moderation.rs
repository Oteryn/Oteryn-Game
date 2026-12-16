use crate::{EnforcementId, SessionGeneration};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildMemberRemoveParams {
    pub guild_id: EnforcementId,
    pub expected_revision: SessionGeneration,
    #[serde(
        default,
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildMemberRemoveResult {
    pub guild_id: EnforcementId,
    pub character_id: EnforcementId,
    #[serde(deserialize_with = "decode_removed_rank")]
    #[schemars(range(min = 2, max = 20))]
    pub removed_rank: u8,
    pub previous_revision: SessionGeneration,
    pub revision: SessionGeneration,
}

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

fn decode_removed_rank<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let rank = u8::deserialize(deserializer)?;
    if !(2..=20).contains(&rank) {
        return Err(serde::de::Error::custom("invalid removed Guild rank"));
    }
    Ok(rank)
}

pub(crate) fn valid_member_target(target: &crate::Target) -> bool {
    let mut world = target.clone();
    let character = world.character_id.take();
    crate::market_moderation::valid_target(&world)
        && character.is_some_and(|id| EnforcementId::try_from(id).is_ok())
}
