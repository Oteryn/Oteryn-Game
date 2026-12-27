//! Core part of `gameplay_transport::game_reconnect_key`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::SecureIdentifiers;
use super::canonical_uuid;
use crate::foundation::CharacterId;
use crate::foundation::ConnectionGeneration;
use crate::foundation::GameSessionId;
use crate::foundation::WorldId;
use crate::gameplay_transport::AdmissionOwners;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::Signature;
use ed25519_dalek::Signer as _;
use ed25519_dalek::SigningKey;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;
use std::io::Read;

const PROFILE: &str = "oteryn-game-reconnect-v1";

pub const TYPE: &str = "oteryn-game-reconnect+jwt";

const ISSUER: &str = "urn:oteryn:game:reconnect";

const PURPOSE: &str = "same_session_reconnect";

pub const VALIDITY_SECONDS: i64 = 86_400;

#[derive(Clone)]
pub struct GameReconnectKey {
    path: Option<std::path::PathBuf>,
    signing: SigningKey,
    pub key_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    alg: String,
    pub typ: String,
    kid: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Claims {
    iss: String,
    aud: String,
    profile: String,
    purpose: String,
    pub game_session_id: String,
    pub character_id: String,
    pub world_id: String,
    pub connection_generation: String,
    jti: String,
    iat: i64,
    nbf: i64,
    exp: i64,
}

#[derive(Clone, Copy)]
pub struct ProofSession {
    pub session: GameSessionId,
    pub character: CharacterId,
    pub world: WorldId,
    pub generation: ConnectionGeneration,
}

pub struct IssuedProof {
    pub bytes: Vec<u8>,
    pub expires_at: i64,
}

impl GameReconnectKey {
    pub fn from_env() -> std::io::Result<Option<Self>> {
        let Some(path) = std::env::var_os("OTERYN_GAME_RECONNECT_SIGNING_KEY_FILE") else {
            return Ok(None);
        };
        Self::from_file(path.into()).map(Some)
    }

    pub fn from_file(path: std::path::PathBuf) -> std::io::Result<Self> {
        if !std::fs::metadata(&path)?.is_file() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut file = std::fs::File::open(&path)?;
        let mut seed = [0; 32];
        file.read_exact(&mut seed)?;
        if file.read(&mut [0; 1])? != 0 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut key = Self::from_seed(seed);
        key.path = Some(path);
        Ok(key)
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        let signing = SigningKey::from_bytes(&seed);
        let key_id = URL_SAFE_NO_PAD.encode(Sha256::digest(signing.verifying_key().as_bytes()));
        Self {
            path: None,
            signing,
            key_id,
        }
    }

    pub fn load_current(&self) -> std::io::Result<Self> {
        match &self.path {
            Some(path) => Self::from_file(path.clone()),
            None => Ok(self.clone()),
        }
    }

    pub fn is_current(&self) -> bool {
        self.load_current()
            .is_ok_and(|key| key.key_id == self.key_id)
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn issue(&self, session: ProofSession, now: i64) -> Option<IssuedProof> {
        let expires_at = now.checked_add(VALIDITY_SECONDS)?;
        let header = Header {
            alg: "Ed25519".into(),
            typ: TYPE.into(),
            kid: self.key_id.clone(),
        };
        let claims = Claims {
            iss: ISSUER.into(),
            aud: ISSUER.into(),
            profile: PROFILE.into(),
            purpose: PURPOSE.into(),
            game_session_id: canonical_uuid(session.session.as_bytes()),
            character_id: canonical_uuid(session.character.as_bytes()),
            world_id: canonical_uuid(session.world.as_bytes()),
            connection_generation: session.generation.get().to_string(),
            jti: URL_SAFE_NO_PAD.encode(SecureIdentifiers::random::<32>()?),
            iat: now,
            nbf: now,
            exp: expires_at,
        };
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).ok()?),
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).ok()?),
        );
        let signature = self.signing.sign(signing_input.as_bytes());
        let bytes = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes())
        )
        .into_bytes();
        Some(IssuedProof { bytes, expires_at })
    }

    pub fn verify(&self, material: &[u8], session: ProofSession, now: i64) -> Option<i64> {
        let (claimed, expires_at) = self.authenticate(material, session.session, session.world)?;
        (claimed.character == session.character
            && claimed.generation == session.generation
            && (expires_at - VALIDITY_SECONDS..expires_at).contains(&now))
        .then_some(expires_at)
    }

    /// Authenticate the signed subject before consulting any session-dependent state.
    pub fn authenticate(
        &self,
        material: &[u8],
        session: GameSessionId,
        world: WorldId,
    ) -> Option<(ProofSession, i64)> {
        if material.len() > oteryn_protocol_oteryn::MAX_GAME_RECONNECT_MATERIAL_BYTES {
            return None;
        }
        let material = std::str::from_utf8(material).ok()?;
        let (signed, raw_signature) = material.rsplit_once('.')?;
        let (raw_header, raw_claims) = signed.split_once('.')?;
        let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(raw_signature).ok()?).ok()?;
        let header: Header =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(raw_header).ok()?).ok()?;
        if header.alg != "Ed25519" || header.typ != TYPE || header.kid != self.key_id {
            return None;
        }
        self.signing
            .verifying_key()
            .verify_strict(signed.as_bytes(), &signature)
            .ok()?;
        let claims: Claims =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(raw_claims).ok()?).ok()?;
        if claims.iss != ISSUER
            || claims.aud != ISSUER
            || claims.profile != PROFILE
            || claims.purpose != PURPOSE
            || claims.game_session_id != canonical_uuid(session.as_bytes())
            || claims.world_id != canonical_uuid(world.as_bytes())
            || URL_SAFE_NO_PAD.decode(&claims.jti).ok()?.len() != 32
            || claims.iat <= 0
            || claims.nbf != claims.iat
            || claims.exp != claims.iat.checked_add(VALIDITY_SECONDS)?
        {
            return None;
        }
        let character = CharacterId::decode(
            sqlx::types::Uuid::parse_str(&claims.character_id)
                .ok()?
                .as_bytes(),
        )
        .ok()?;
        let generation =
            ConnectionGeneration::new(claims.connection_generation.parse().ok()?).ok()?;
        if claims.character_id != canonical_uuid(character.as_bytes())
            || claims.connection_generation != generation.get().to_string()
        {
            return None;
        }
        Some((
            ProofSession {
                session,
                character,
                world,
                generation,
            },
            claims.exp,
        ))
    }
}

pub fn digest(material: &[u8]) -> [u8; 32] {
    Sha256::digest(material).into()
}

impl super::AdmissionOwners<'_, '_, '_> {
    pub async fn reconnect_controller_is_current(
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

    pub async fn issue_committed_reconnect_proof(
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
