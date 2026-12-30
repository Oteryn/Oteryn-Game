//! Versioned, gameplay-independent admin control-plane wire contract.
mod activity;
pub mod adm_g10;
pub mod adm_g13;
mod broadcast_publish;
mod catalog;
mod character_disconnect;
mod character_rescue;
#[cfg(test)]
mod character_rescue_tests;
mod effect;
mod envelope;
#[cfg(test)]
mod gpo2_tests;
mod gpo_8;
#[cfg(test)]
mod gpo_8_tests;
mod gpo_9;
#[cfg(test)]
mod gpo_9_tests;
mod guild_disband;
mod guild_moderation;
mod host_lifecycle;
mod house_moderation;
mod json;
mod market_moderation;
mod moderation_plan;
mod node_admin;
mod node_identity;
#[cfg(test)]
mod node_identity_tests;
mod placement;
#[cfg(test)]
mod restore_lifecycle_tests;
mod schema;
mod session_revocation;
mod signed_job;
#[cfg(test)]
mod signed_job_tests;
mod staff;
mod world_event;
mod world_maintenance;
pub use activity::*;
pub use world_event::*;
pub use world_maintenance::*;
mod sql_read;
mod staff_rename;
mod wire_versions;
mod world_lifecycle;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub use broadcast_publish::*;
pub use catalog::*;
pub use character_disconnect::{
    CharacterDisconnectParams, CharacterDisconnectResult, DisconnectedSession,
};
pub use character_rescue::*;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
pub use effect::*;
pub use envelope::*;
pub use gpo_8::{OutfitCorrectionParams, OutfitCorrectionResult, OutfitDisplayLook};
pub use gpo_9::*;
pub use guild_disband::*;
pub use guild_moderation::*;
pub use host_lifecycle::*;
pub use house_moderation::*;
pub use json::parse_json;
pub use market_moderation::*;
pub use node_admin::*;
pub use node_identity::{
    NodeEnrollResult, NodeIdentityParams, NodeIdentityPreviewDigest, NodeRemoveResult,
};
pub use placement::*;
pub use schema::{result_schema_v2, schemas};
use serde::Serialize;
use serde_json::Value;
pub use session_revocation::*;
use sha2::{Digest, Sha256};
pub use signed_job::MAX_JOB_STAGES;
pub use sql_read::*;
pub use staff::*;
pub use staff_rename::{NamelockRef, StaffRenameParams, StaffRenameResult, staff_rename_reference};
pub use wire_versions::*;
pub use world_lifecycle::*;

pub const CONTRACT: &str = "oteryn.admin-control.v1";

/// Maximum time a signed request can be issued ahead of the verifier clock.
pub const MAX_FUTURE_ISSUE_SECONDS: i32 = 30;
pub type WireError = Box<dyn std::error::Error + Send + Sync>;

/// JCS uses ECMAScript number formatting and UTF-16 property ordering.
/// Integers outside the interoperable range must be encoded as decimal strings.
pub fn canonical<T: Serialize>(value: &T) -> Result<Vec<u8>, WireError> {
    let bytes = serde_jcs::strict::to_vec(value)?;
    let value = serde_json::to_value(value)?;
    fn check(v: &Value) -> Result<(), WireError> {
        match v {
            Value::Number(n) if n.is_i64() || n.is_u64() => {
                if n.as_f64().is_none_or(|f| f.abs() > 9_007_199_254_740_991.0) {
                    return Err("integer outside JCS interoperable range".into());
                }
            }
            Value::Array(a) => {
                for v in a {
                    check(v)?;
                }
            }
            Value::Object(o) => {
                for v in o.values() {
                    check(v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    check(&value)?;
    Ok(bytes)
}

pub fn signed_bytes<T: Serialize>(envelope: &T) -> Result<Vec<u8>, WireError> {
    let mut value = parse_json(&canonical(envelope)?)?;
    value
        .as_object_mut()
        .ok_or("envelope must be an object")?
        .remove("signature");
    canonical(&value)
}
pub fn sign<T: Serialize>(envelope: &T, key: &SigningKey) -> Result<String, WireError> {
    Ok(URL_SAFE_NO_PAD.encode(key.sign(&signed_bytes(envelope)?).to_bytes()))
}
pub fn verify_signature<T: Serialize>(
    envelope: &T,
    signature: &str,
    key: &VerifyingKey,
) -> Result<(), WireError> {
    let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(signature)?)?;
    key.verify_strict(&signed_bytes(envelope)?, &signature)?;
    Ok(())
}
pub fn digest<T: Serialize>(value: &T) -> Result<String, WireError> {
    Ok(URL_SAFE_NO_PAD.encode(Sha256::digest(canonical(value)?)))
}
