use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::Signer;

use oteryn_gameplay_dispatch_core::gameplay_transport::game_reconnect_key::TYPE;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::game_reconnect_key::{
    GameReconnectKey, ProofSession, VALIDITY_SECONDS,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::game_reconnect_key::digest;

pub(super) struct VerifiedGameProof {
    pub(super) key: std::sync::Arc<GameReconnectKey>,
    pub(super) session: ProofSession,
    pub(super) expires_at: i64,
}

pub(super) fn is_game_proof(material: &[u8]) -> bool {
    let Some(end) = material.iter().position(|byte| *byte == b'.') else {
        return false;
    };
    let encoded = &material[..end];
    if encoded.len() > 256 {
        return false;
    }
    URL_SAFE_NO_PAD
        .decode(encoded)
        .ok()
        .and_then(|header| serde_json::from_slice::<serde_json::Value>(&header).ok())
        .and_then(|header| header.get("typ").map(|typ| typ == TYPE))
        .unwrap_or_default()
}
