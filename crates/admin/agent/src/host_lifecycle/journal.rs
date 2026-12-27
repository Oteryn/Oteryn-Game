use super::effect::{Effect, ReleaseEvidence};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    HostAction, HostEnvelope, HostError, HostHash, HostId, HostImpact, HostNumber, HostReceipt,
    HostReceiptStatus, HostSafePoint, HostState, WireError, canonical, parse_json, sign,
    signed_bytes,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const MAX_RECORDS: usize = 1_024;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REJECTIONS: usize = 256;
const JOURNAL: &str = "journal.json";
const REJECTIONS: &str = "rejections.json";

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
    /// In-progress receipts for each later safe point, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<HostReceipt>,
    /// The switch a deploy intends, recorded before it stops the unit or moves
    /// a link. It names both pairs when the outcome is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned: Option<ReleaseEvidence>,
    pub effect: Option<Effect>,
}

impl Entry {
    pub fn progress(&self) -> impl DoubleEndedIterator<Item = &HostReceipt> {
        self.in_progress.iter().chain(&self.boundaries)
    }

    pub fn safe_point(&self) -> HostSafePoint {
        self.progress()
            .next_back()
            .map_or(HostSafePoint::BeforeEffect, |receipt| receipt.safe_point)
    }
}

/// A command refused before admission. It consumed no sequence, so it is not an
/// entry, but the same bytes must never be admitted after its signed refusal.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rejection {
    /// From here the command itself can no longer be admitted.
    pub settled_at: u64,
    pub receipt: HostReceipt,
}

pub(super) struct Journal {
    pub entries: Vec<Entry>,
    pub rejections: Vec<Rejection>,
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
        let journal: Vec<Entry> = load(&path.join(JOURNAL))?;
        validate(&journal)?;
        let rejections: Vec<Rejection> = load(&path.join(REJECTIONS))?;
        if rejections.len() > MAX_REJECTIONS
            || rejections.iter().any(|rejection| {
                rejection.receipt.status != HostReceiptStatus::Rejected
                    || rejection.receipt.check_rejection().is_err()
            })
        {
            return Err("host lifecycle rejections are inconsistent".into());
        }
        Ok(Self {
            entries: journal,
            rejections,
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

    /// Whether another refusal fits. Refusals of commands that can no longer be
    /// admitted make room, oldest first.
    pub fn rejection_capacity(&mut self, now: u64) -> bool {
        while self.rejections.len() >= MAX_REJECTIONS {
            let Some(settled) = self
                .rejections
                .iter()
                .position(|rejection| rejection.settled_at <= now)
            else {
                return false;
            };
            self.rejections.remove(settled);
        }
        true
    }

    pub fn persist(&mut self, path: &Path) -> Result<(), WireError> {
        let bytes = serde_json::to_vec(&self.entries)?;
        self.write(path, JOURNAL, &bytes)
    }

    pub fn persist_rejections(&mut self, path: &Path) -> Result<(), WireError> {
        let bytes = serde_json::to_vec(&self.rejections)?;
        self.write(path, REJECTIONS, &bytes)
    }

    fn write(&mut self, path: &Path, name: &str, bytes: &[u8]) -> Result<(), WireError> {
        if !self.healthy {
            return Err("host lifecycle journal must be reopened".into());
        }
        // Any failure may follow the rename. Refuse further work on this handle
        // until it has reopened and recovered the actual durable state.
        self.healthy = false;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("host lifecycle journal exceeds configured capacity".into());
        }
        let pending = path.join("journal.pending");
        let mut file = File::create(&pending)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(pending, path.join(name))?;
        self.directory.sync_all()?;
        self.healthy = true;
        Ok(())
    }
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, WireError> {
    let mut bytes = Vec::new();
    match File::open(path) {
        Ok(file) => file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    if bytes.len() as u64 > MAX_BYTES {
        return Err("host lifecycle journal exceeds configured capacity".into());
    }
    Ok(serde_json::from_value(parse_json(&bytes)?)?)
}

fn validate(entries: &[Entry]) -> Result<(), WireError> {
    if entries.len() > MAX_RECORDS {
        return Err("host lifecycle journal exceeds record capacity".into());
    }
    let mut ids = BTreeSet::new();
    let mut previous_time = 0;
    let mut open = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let command = &entry.command;
        let accepted = &entry.accepted;
        if command.seq != HostNumber::try_from(index as u64 + 1)?
            || !ids.insert(canonical(&command.command_id)?)
            || entry.admitted_at < previous_time
            || accepted.recorded_at != HostNumber::try_from(entry.admitted_at)?
            || accepted.status != HostReceiptStatus::Accepted
            || accepted.command_id != command.command_id
            || accepted.host_id != command.host_id
            || accepted.node_id != command.node_id
            || accepted.seq != command.seq
            || accepted.request_digest != hash(&signed_bytes(command)?)?
            || entry.effect.is_some() != entry.final_receipt.is_some()
            || (index + 1 < entries.len() && entry.final_receipt.is_none())
        {
            return Err("host lifecycle journal has an inconsistent admission".into());
        }
        let linked = |receipt: &HostReceipt| {
            receipt.audit_id == accepted.audit_id
                && receipt.command_id == command.command_id
                && receipt.seq == command.seq
                && receipt.host_id == command.host_id
                && receipt.node_id == command.node_id
                && receipt.request_digest == accepted.request_digest
        };
        if (entry.in_progress.is_none() && !entry.boundaries.is_empty())
            || (entry.planned.is_some() && !matches!(command.action, HostAction::Deploy(_)))
            || entry
                .progress()
                .any(|receipt| receipt.status != HostReceiptStatus::InProgress || !linked(receipt))
            || entry
                .final_receipt
                .as_ref()
                .zip(entry.effect.as_ref())
                .is_some_and(|(receipt, effect)| {
                    !linked(receipt)
                        || (receipt.status, receipt.state, receipt.error) != effect.receipt()
                        || receipt.safe_point
                            != effect.safe_point().unwrap_or_else(|| entry.safe_point())
                })
        {
            return Err("host lifecycle journal has an inconsistent stage receipt".into());
        }
        match &entry.effect {
            Some(Effect::IssuedUnknown) => {
                open.insert(accepted.audit_id.as_str());
            }
            Some(Effect::Cleared {
                reconciliation_id, ..
            }) if !open.remove(reconciliation_id.as_str()) => {
                return Err("host lifecycle journal cleared an unknown reconciliation".into());
            }
            _ => {}
        }
        previous_time = entry.admitted_at;
    }
    Ok(())
}

pub(super) struct ReceiptSigner {
    pub key_id: HostId,
    pub key: SigningKey,
}

impl ReceiptSigner {
    // The receipt's closed fields, not options that could be grouped.
    #[allow(clippy::too_many_arguments)]
    pub fn receipt(
        &self,
        command: &HostEnvelope,
        digest: &HostHash,
        stage: (HostReceiptStatus, HostState, Option<HostError>),
        safe_point: HostSafePoint,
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
            "safe_point": safe_point,
            "error": error,
            "audit_id": audit_id,
            "impact": impact,
            "recorded_at": HostNumber::try_from(now)?,
            "signer_key_id": self.key_id,
        });
        value["signature"] = sign(&value, &self.key)?.into();
        Ok(serde_json::from_value(value)?)
    }

    /// The signed refusal of an authenticated command that was never admitted.
    pub fn rejection(
        &self,
        command: &HostEnvelope,
        digest: &HostHash,
        error: HostError,
        audit_id: &HostId,
        last_consumed_seq: u64,
        now: u64,
    ) -> Result<HostReceipt, WireError> {
        let receipt = self.receipt(
            command,
            digest,
            (HostReceiptStatus::Rejected, HostState::Unknown, Some(error)),
            HostSafePoint::BeforeEffect,
            audit_id,
            None,
            now,
        )?;
        let mut value = serde_json::to_value(receipt)?;
        value["last_consumed_seq"] =
            serde_json::to_value(HostNumber::try_from(last_consumed_seq)?)?;
        value["signature"] = sign(&value, &self.key)?.into();
        Ok(serde_json::from_value(value)?)
    }
}

pub(super) fn impact(
    command: &HostEnvelope,
    revision: HostHash,
    world_id: HostId,
    active_sessions: u64,
    expires_at: u64,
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
        "expires_at": HostNumber::try_from(expires_at)?,
    });
    impact["digest"] = serde_json::to_value(hash(&canonical(&impact)?)?)?;
    Ok(serde_json::from_value(impact)?)
}
