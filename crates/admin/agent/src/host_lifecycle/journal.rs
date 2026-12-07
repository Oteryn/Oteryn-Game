use super::Effect;
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    HostEnvelope, HostError, HostHash, HostId, HostImpact, HostNumber, HostReceipt,
    HostReceiptStatus, HostSafePoint, HostState, WireError, canonical, parse_json, sign,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_RECORDS: usize = 1_024;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn hash(bytes: &[u8]) -> Result<HostHash, WireError> {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}")?;
    }
    Ok(HostHash::try_from(hex)?)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub command: HostEnvelope,
    pub accepted: HostReceipt,
    pub admitted_at: u64,
    pub final_receipt: Option<HostReceipt>,
    pub in_progress: Option<HostReceipt>,
    pub effect: Option<Effect>,
}

pub(super) struct Journal {
    pub entries: Vec<Entry>,
    directory: File,
    _lock: File,
    healthy: bool,
}

impl Journal {
    pub fn open(path: &Path) -> Result<Self, WireError> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.join("lock"))?;
        lock.try_lock()?;
        let journal = match File::open(path.join("journal.json")) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err("host lifecycle journal exceeds configured capacity".into());
                }
                serde_json::from_value(parse_json(&bytes)?)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            entries: journal,
            directory: File::open(path)?,
            _lock: lock,
            healthy: true,
        })
    }

    pub fn ensure_healthy(&self) -> Result<(), HostError> {
        self.healthy.then_some(()).ok_or(HostError::Internal)
    }

    pub fn capacity(&self) -> Result<(), HostError> {
        self.ensure_healthy()?;
        if self.entries.len() >= MAX_RECORDS {
            return Err(HostError::Busy);
        }
        Ok(())
    }

    pub fn persist(&mut self, path: &Path) -> Result<(), WireError> {
        if !self.healthy {
            return Err("host lifecycle journal must be reopened".into());
        }
        // Any failure may follow the rename. Refuse further work on this handle
        // until it has reopened and recovered the actual durable state.
        self.healthy = false;
        let bytes = serde_json::to_vec(&self.entries)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("host lifecycle journal exceeds configured capacity".into());
        }
        let pending = path.join("journal.pending");
        let mut file = File::create(&pending)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(pending, path.join("journal.json"))?;
        self.directory.sync_all()?;
        self.healthy = true;
        Ok(())
    }
}

pub(super) struct ReceiptSigner {
    pub key_id: HostId,
    pub key: SigningKey,
}

impl ReceiptSigner {
    pub fn receipt(
        &self,
        command: &HostEnvelope,
        digest: &HostHash,
        stage: (HostReceiptStatus, HostState, Option<HostError>),
        audit_id: &HostId,
        impact: Option<HostImpact>,
        now: u64,
    ) -> Result<HostReceipt, WireError> {
        let (status, state, error) = stage;
        let mut value = json!({
            "contract": command.contract,
            "command_id": command.command_id,
            "host_id": command.host_id,
            "node_id": command.node_id,
            "seq": command.seq,
            "request_digest": digest,
            "status": status,
            "state": state,
            "safe_point": HostSafePoint::BeforeEffect,
            "error": error,
            "audit_id": audit_id,
            "impact": impact,
            "recorded_at": HostNumber::try_from(now)?,
            "signer_key_id": self.key_id,
        });
        value["signature"] = sign(&value, &self.key)?.into();
        Ok(serde_json::from_value(value)?)
    }
}

pub(super) fn impact(
    command: &HostEnvelope,
    revision: HostHash,
    world_id: HostId,
    active_sessions: u64,
    now: u64,
) -> Result<HostImpact, WireError> {
    let mut impact = json!({
        "command_id": command.command_id,
        "host_id": command.host_id,
        "node_id": command.node_id,
        "action": command.action,
        "delegation": command.delegation,
        "environment": command.environment,
        "expected_revision": revision,
        "affected_world_id": world_id,
        "active_sessions": HostNumber::try_from(active_sessions)?,
        "expires_at": HostNumber::try_from(now.checked_add(120).ok_or("preview expiry overflow")?)?,
    });
    impact["digest"] = serde_json::to_value(hash(&canonical(&impact)?)?)?;
    Ok(serde_json::from_value(impact)?)
}
