//! Versioned ADM-G13 raid and creature command bodies.
use crate::{
    CONTRACT, EnforcementId, ErrorCode, Kind, Request, RiskClass, WireError, schema::insert_pair,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const JCS_MAX_MILLIS: u64 = 9_007_199_254_740_991;

pub const VERSION: u32 = 1;
pub const PERMISSION: &str = "game.world.events";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct WorldId(EnforcementId);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ChannelId(EnforcementId);

impl WorldId {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl ChannelId {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

macro_rules! catalog_key {
    ($name:ident, $prefix:literal, $max:literal) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(try_from = "String")]
        #[schemars(!try_from)]
        pub struct $name(
            #[schemars(length(max = $max), regex(pattern = concat!("^", $prefix, "[a-z0-9_.-]+(?![\\s\\S])")))]
            String,
        );

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                if value.len() <= $max
                    && value.strip_prefix($prefix).is_some_and(|suffix| {
                        !suffix.is_empty()
                            && suffix.bytes().all(|byte| {
                                byte.is_ascii_lowercase()
                                    || byte.is_ascii_digit()
                                    || b"_.-".contains(&byte)
                            })
                    })
                {
                    return Ok(Self(value));
                }
                Err("invalid catalog key")
            }
        }
    };
}

catalog_key!(CreatureKey, "oteryn:creature.", 128);
catalog_key!(RaidKey, "raid:", 128);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
#[schemars(!try_from)]
pub struct Digest32(
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048](?![\\s\\S])"))] String,
);

impl Digest32 {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Digest32 {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 43
            && URL_SAFE_NO_PAD
                .decode(&value)
                .is_ok_and(|bytes| bytes.len() == 32)
        {
            return Ok(Self(value));
        }
        Err("invalid unpadded base64url SHA-256 digest")
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "u8")]
#[schemars(!try_from)]
pub struct SpawnCount(#[schemars(range(min = 1, max = 16))] u8);

impl SpawnCount {
    pub fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for SpawnCount {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        (1..=16)
            .contains(&value)
            .then_some(Self(value))
            .ok_or("spawn count must be in 1..=16")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RaidTriggerParams {
    pub raid_key: RaidKey,
    pub expected_bundle_digest: Digest32,
    pub expected_raid_state_digest: Digest32,
    pub expected_channel_set_digest: Digest32,
    pub preview_digest: Option<Digest32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RaidScheduleParams {
    pub raid_key: RaidKey,
    pub schedule_id: EnforcementId,
    pub stage_id: EnforcementId,
    pub plan_digest: Digest32,
    #[schemars(regex(
        pattern = "^\\d{4}-\\d{2}-\\d{2}T\\d{2}:\\d{2}:\\d{2}\\.\\d{3}Z(?![\\s\\S])"
    ))]
    pub plan_expires_at: String,
    pub expected_bundle_digest: Digest32,
    pub expected_raid_state_digest: Digest32,
    pub expected_channel_set_digest: Digest32,
    #[schemars(range(min = 1, max = JCS_MAX_MILLIS))]
    pub scheduled_at_ms: u64,
    #[schemars(range(min = 1, max = JCS_MAX_MILLIS))]
    pub start_before_ms: u64,
    pub preview_digest: Option<Digest32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpawnPosition {
    pub x: i32,
    pub y: i32,
    pub z: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatureSpawnParams {
    pub channel_id: ChannelId,
    pub creature_key: CreatureKey,
    pub expected_bundle_digest: Digest32,
    pub position: SpawnPosition,
    pub count: SpawnCount,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RaidTriggerResult {
    pub firing_id: EnforcementId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RaidScheduleResult {
    pub schedule_id: EnforcementId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatureSpawnResult {
    pub spawn_id: EnforcementId,
    pub count: SpawnCount,
}

macro_rules! profiles {
    ($($variant:ident($wire:literal, $risk:ident): $params:ty => $result:ty),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Profile { $($variant),+ }

        #[derive(Debug, Clone)]
        pub enum Params { $($variant($params)),+ }

        impl Profile {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub fn operation(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }

            pub fn minimum(self) -> RiskClass {
                match self { $(Self::$variant => RiskClass::$risk),+ }
            }

            pub fn permission(self) -> &'static str {
                PERMISSION
            }

            pub fn validate_result(self, result: &Value) -> Result<(), WireError> {
                match self {
                    $(Self::$variant => { serde_json::from_value::<$result>(result.clone())?; }),+
                }
                Ok(())
            }

            fn params(self, value: &Value) -> Result<Params, ErrorCode> {
                match self {
                    $(Self::$variant => serde_json::from_value(value.clone()).map(Params::$variant)),+
                }
                .map_err(|_| ErrorCode::AdmInvalidParams)
            }
        }

        impl Params {
            fn profile(&self) -> Profile {
                match self { $(Self::$variant(_) => Profile::$variant),+ }
            }
        }

        /// Export candidate body schemas separately from the negotiated ADM v1 set.
        pub fn schemas() -> Result<BTreeMap<String, String>, WireError> {
            let mut out = BTreeMap::new();
            $(insert_pair::<$params, $result>(&mut out, $wire)?;)+
            Ok(out)
        }
    };
}

profiles! {
    RaidSchedule("world.raid.schedule", R4): RaidScheduleParams => RaidScheduleResult,
    RaidTrigger("world.raid.trigger", R4): RaidTriggerParams => RaidTriggerResult,
    CreatureSpawn("world.spawn.creature", R2): CreatureSpawnParams => CreatureSpawnResult,
}

#[derive(Debug)]
pub struct Command {
    pub world_id: WorldId,
    pub params: Params,
}

impl Command {
    pub fn profile(&self) -> Profile {
        self.params.profile()
    }

    /// Decode the versioned body and signed target after the caller verifies the signature.
    /// Authorization, time, replay and live preconditions belong to the ADM executor.
    pub fn decode(request: &Request) -> Result<Self, ErrorCode> {
        use ErrorCode as E;

        if request.contract != CONTRACT
            || request.kind != Kind::Command
            || request.operation_version != VERSION
        {
            return Err(E::AdmUnknownOperation);
        }
        let profile = Profile::ALL
            .iter()
            .copied()
            .find(|profile| profile.operation() == request.operation)
            .ok_or(E::AdmUnknownOperation)?;

        let target = &request.target;
        if target.account_ref.is_some() || target.character_id.is_some() || target.node_id.is_some()
        {
            return Err(E::AdmInvalidParams);
        }
        let world_id = WorldId(
            EnforcementId::try_from(target.world_id.clone().ok_or(E::AdmInvalidParams)?)
                .map_err(|_| E::AdmInvalidParams)?,
        );

        let params = profile.params(&request.params)?;
        match &params {
            Params::RaidSchedule(raid) => {
                if raid.scheduled_at_ms == 0
                    || raid.scheduled_at_ms >= raid.start_before_ms
                    || raid.start_before_ms > JCS_MAX_MILLIS
                    || raid.schedule_id.as_str() == raid.stage_id.as_str()
                    || (!request.dry_run && raid.schedule_id.as_str() != request.admin_operation_id)
                    || !valid_schedule_deadline(&raid.plan_expires_at)
                {
                    return Err(E::AdmInvalidParams);
                }
                check_preview_mode(request.dry_run, raid.preview_digest.as_ref())?;
            }
            Params::RaidTrigger(raid) => {
                check_preview_mode(request.dry_run, raid.preview_digest.as_ref())?;
            }
            Params::CreatureSpawn(spawn) => {
                if request.dry_run || world_id.as_str() == spawn.channel_id.as_str() {
                    return Err(E::AdmInvalidParams);
                }
            }
        }

        Ok(Self { world_id, params })
    }
}

fn valid_schedule_deadline(value: &str) -> bool {
    value.len() == 24
        && value
            .bytes()
            .zip(b"0000-00-00T00:00:00.000Z")
            .all(|(got, expected)| {
                if *expected == b'0' {
                    got.is_ascii_digit()
                } else {
                    got == *expected
                }
            })
}

pub mod schedule;

fn check_preview_mode(dry_run: bool, preview: Option<&Digest32>) -> Result<(), ErrorCode> {
    match (dry_run, preview) {
        (true, None) | (false, Some(_)) => Ok(()),
        (true, Some(_)) => Err(ErrorCode::AdmInvalidParams),
        (false, None) => Err(ErrorCode::AdmControlMissing),
    }
}

#[cfg(test)]
mod tests;
