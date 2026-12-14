//! ADM-G17 wire payloads. The catalog can describe them before activation.
use crate::{HostHash, HostId, HostNumber, Target};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String")]
#[schemars(!try_from)]
pub struct NodeIdentityPreviewDigest(
    #[schemars(regex(pattern = r"^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048](?![\s\S])"))] String,
);

impl TryFrom<String> for NodeIdentityPreviewDigest {
    type Error = &'static str;

    fn try_from(digest: String) -> Result<Self, Self::Error> {
        if digest.len() == 43
            && URL_SAFE_NO_PAD
                .decode(&digest)
                .is_ok_and(|bytes| bytes.len() == 32)
        {
            return Ok(Self(digest));
        }
        Err("expected canonical base64url SHA-256 digest")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeIdentityParams {
    pub expected_inventory_revision: HostHash,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_digest: Option<NodeIdentityPreviewDigest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeEnrollResult {
    pub enrollment_id: HostId,
    pub token_expires_at: HostNumber,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeRemoveResult {
    pub revocation_id: HostId,
}

pub(crate) fn valid_node_identity_target(target: &Target) -> bool {
    target.world_id.is_none()
        && target.character_id.is_none()
        && target.account_ref.is_none()
        && target
            .node_id
            .as_ref()
            .is_some_and(|node| HostId::try_from(node.clone()).is_ok())
}
