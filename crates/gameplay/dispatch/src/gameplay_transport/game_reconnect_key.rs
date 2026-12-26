use super::canonical_uuid;
use crate::foundation::ConnectionGeneration;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::Signer;
use sha2::{Digest, Sha256};

use oteryn_gameplay_dispatch_core::gameplay_transport::game_reconnect_key::TYPE;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::game_reconnect_key::{
    GameReconnectKey, ProofSession, VALIDITY_SECONDS,
};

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

pub(super) fn digest(material: &[u8]) -> [u8; 32] {
    Sha256::digest(material).into()
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn reconnect_controller_is_current(
        &self,
        admitted: super::connection::AdmittedSession,
    ) -> bool {
        let Some(controller) = admitted.controller else {
            return false;
        };
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone());
        let retry = super::AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root);
        use super::connection::AdmissionRefusal::Unavailable;
        retry
            .retry_unavailable(async || {
                store
                    .reconnect_controller_current(
                        admitted.game_session_id,
                        admitted.world_id,
                        admitted.channel_id,
                        admitted.continuity.connection_generation,
                        controller.transport,
                    )
                    .await
                    .map_err(|_| Unavailable)
            })
            .await
            .unwrap_or(false)
    }

    pub(super) async fn issue_committed_reconnect_proof(
        &self,
        admitted: super::connection::AdmittedSession,
    ) -> Result<Option<Vec<u8>>, super::connection::AdmissionRefusal> {
        use super::connection::AdmissionRefusal::Unavailable;
        use crate::durability::fresh_admission::{
            FreshAdmissionStore, ReconnectProofDigestV1, ReconnectProofOwnerV1,
        };
        let Some(key) = self.states.game_reconnect_key.as_ref() else {
            return Ok(None);
        };
        let controller = admitted.controller.ok_or(Unavailable)?;
        let retry = super::AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root);
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (current, now) = retry
            .retry_unavailable(async || {
                store
                    .current_session_at(admitted.game_session_id)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        let session = ProofSession {
            session: admitted.game_session_id,
            character: current.commit().character_id(),
            world: admitted.world_id,
            generation: ConnectionGeneration::new(admitted.continuity.connection_generation)
                .map_err(|_| Unavailable)?,
        };
        let key = key.load_current().map_err(|_| Unavailable)?;
        let issued = key.issue(session, now).ok_or(Unavailable)?;
        let owner = ReconnectProofOwnerV1 {
            session: session.session,
            account: canonical_uuid(&controller.account_id),
            character: session.character,
            world: session.world,
            channel: admitted.channel_id,
            generation: session.generation,
        };
        let proof = ReconnectProofDigestV1 {
            digest: digest(&issued.bytes),
            expires_at: issued.expires_at,
        };
        if !retry
            .retry_unavailable(async || {
                if !key.is_current() {
                    return Ok(false);
                }
                store
                    .issue_reconnect_proof(owner.clone(), controller.transport, proof, key.key_id())
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?
        {
            return Err(Unavailable);
        }
        if !key.is_current() {
            return Err(Unavailable);
        }
        Ok(Some(issued.bytes))
    }
}
