//! ADM-G16 operation body codecs for the world lifecycle proposal.

use crate::{CONTRACT, EnforcementId, ErrorCode, Kind, Preview, Request, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const CREATE: &str = "world.create";
const RETIRE: &str = "world.retire";

/// Platform Registry WorldId. A channel identifier cannot be supplied in its place
/// by a typed caller. The Registry must still verify identity and custody.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct RegistryWorldId(EnforcementId);

impl RegistryWorldId {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
#[schemars(!try_from)]
pub struct WorldLifecycleDigest(
    #[schemars(regex(pattern = r"^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048](?![\s\S])"))] String,
);

impl WorldLifecycleDigest {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for WorldLifecycleDigest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        // SHA-256 encodes to 43 unpadded base64url characters with two zero pad bits.
        let bytes = value.as_bytes();
        if bytes.len() == 43
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(byte))
            && b"AEIMQUYcgkosw048".contains(&bytes[42])
        {
            return Ok(Self(value));
        }
        Err("expected a canonical SHA-256 digest")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
#[schemars(!try_from)]
pub struct WorldRulesetRevision(
    #[schemars(regex(pattern = r"^[A-Za-z0-9._:\-]{1,128}(?![\s\S])"))] String,
);

impl WorldRulesetRevision {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for WorldRulesetRevision {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (1..=128).contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
        {
            return Ok(Self(value));
        }
        Err("invalid world ruleset revision")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldCreateParams {
    pub registry_snapshot_digest: WorldLifecycleDigest,
    pub bundle_digest: WorldLifecycleDigest,
    pub ruleset_revision: WorldRulesetRevision,
    pub preview_digest: Option<WorldLifecycleDigest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldRetireParams {
    pub registry_snapshot_digest: WorldLifecycleDigest,
    pub expected_world_revision: WorldLifecycleDigest,
    pub preview_digest: Option<WorldLifecycleDigest>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CreatedWorldState {
    Closed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetiredWorldState {
    Retired,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldCreateResult {
    pub world_id: RegistryWorldId,
    pub state: CreatedWorldState,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldRetireResult {
    pub world_id: RegistryWorldId,
    pub state: RetiredWorldState,
    pub archive_digest: WorldLifecycleDigest,
}

#[derive(Debug, Clone)]
pub enum WorldLifecycleAction {
    Create(WorldCreateParams),
    Retire(WorldRetireParams),
}

impl WorldLifecycleAction {
    fn preview_digest(&self) -> Option<&str> {
        let digest = match self {
            Self::Create(params) => &params.preview_digest,
            Self::Retire(params) => &params.preview_digest,
        };
        digest.as_ref().map(WorldLifecycleDigest::as_str)
    }
}

#[derive(Debug, Clone)]
pub enum WorldLifecycleResult {
    Created(WorldCreateResult),
    Retired(WorldRetireResult),
}

/// Typed intent extracted from ADM-01. Decode only after authenticating the
/// request. The effect owner still checks privilege, expiry and live evidence.
#[derive(Debug, Clone)]
pub struct WorldLifecycleCommand {
    world_id: RegistryWorldId,
    dry_run: bool,
    action: WorldLifecycleAction,
}

impl WorldLifecycleCommand {
    pub fn decode(request: &Request) -> Result<Self, ErrorCode> {
        if request.contract != CONTRACT || request.operation_version != 1 {
            return Err(ErrorCode::AdmUnknownOperation);
        }
        let action = match request.operation.as_str() {
            CREATE => {
                serde_json::from_value(request.params.clone()).map(WorldLifecycleAction::Create)
            }
            RETIRE => {
                serde_json::from_value(request.params.clone()).map(WorldLifecycleAction::Retire)
            }
            _ => return Err(ErrorCode::AdmUnknownOperation),
        }
        .map_err(|_| ErrorCode::AdmInvalidParams)?;
        let target = &request.target;
        if request.kind != Kind::Command
            || target.node_id.is_some()
            || target.character_id.is_some()
            || target.account_ref.is_some()
        {
            return Err(ErrorCode::AdmInvalidParams);
        }
        let world_id = target
            .world_id
            .clone()
            .and_then(|id| EnforcementId::try_from(id).ok())
            .map(RegistryWorldId)
            .ok_or(ErrorCode::AdmInvalidParams)?;
        match (request.dry_run, action.preview_digest()) {
            (true, Some(_)) => return Err(ErrorCode::AdmInvalidParams),
            (false, None) => return Err(ErrorCode::AdmPreviewStale),
            _ => {}
        }
        Ok(Self {
            world_id,
            dry_run: request.dry_run,
            action,
        })
    }

    pub fn world_id(&self) -> &RegistryWorldId {
        &self.world_id
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn preview_digest(&self) -> Option<&str> {
        self.action.preview_digest()
    }

    pub fn action(&self) -> &WorldLifecycleAction {
        &self.action
    }

    /// Decode a preview body after verifying the envelope and delivery binding.
    /// The result still needs current topology validation and GPO-0 digest verification.
    pub fn decode_preview(&self, value: &Value) -> Result<Preview, WireError> {
        if !self.dry_run {
            return Err("world lifecycle execution must have a null preview".into());
        }
        let preview: Preview = serde_json::from_value(value.clone())?;
        let (world, channels) = preview
            .effects
            .split_first()
            .ok_or("missing world preview effect")?;
        if world.aggregate != "world" || world.id != self.world_id().as_str() {
            return Err("preview belongs to a different world".into());
        }
        let mut previous = None;
        for effect in channels {
            if effect.aggregate != "channel"
                || effect.id == world.id
                || previous.is_some_and(|id| id >= effect.id.as_str())
                || EnforcementId::try_from(effect.id.clone()).is_err()
            {
                return Err(
                    "preview channels must have distinct canonical IDs in ascending order".into(),
                );
            }
            previous = Some(effect.id.as_str());
        }
        WorldLifecycleDigest::try_from(preview.digest.clone())?;
        Ok(preview)
    }

    /// Decode a terminal success body after verifying the envelope and delivery binding.
    pub fn decode_success(&self, value: &Value) -> Result<WorldLifecycleResult, WireError> {
        if self.dry_run {
            return Err("world lifecycle dry runs must have a null result".into());
        }
        let result = match &self.action {
            WorldLifecycleAction::Create(_) => {
                WorldLifecycleResult::Created(serde_json::from_value(value.clone())?)
            }
            WorldLifecycleAction::Retire(_) => {
                WorldLifecycleResult::Retired(serde_json::from_value(value.clone())?)
            }
        };
        let world_id = match &result {
            WorldLifecycleResult::Created(body) => &body.world_id,
            WorldLifecycleResult::Retired(body) => &body.world_id,
        };
        if world_id.as_str() != self.world_id().as_str() {
            return Err("lifecycle result belongs to a different world".into());
        }
        Ok(result)
    }
}

/// Keep the proposed operation schemas independent of existing ADM-01 pins.
pub fn world_lifecycle_schemas() -> Result<BTreeMap<String, String>, WireError> {
    let mut schemas = BTreeMap::new();
    crate::schema::insert_pair::<WorldCreateParams, WorldCreateResult>(&mut schemas, CREATE)?;
    crate::schema::insert_pair::<WorldRetireParams, WorldRetireResult>(&mut schemas, RETIRE)?;
    Ok(schemas)
}
