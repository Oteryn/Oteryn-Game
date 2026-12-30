use crate::{EnforcementId, WireError};
use sha2::{Digest, Sha256};

/// The first stage supplies the UUIDv7 timestamp. The ordered, signed stage
/// IDs derive the remaining job identity, so the envelope is the only place
/// an execution supplies its ADM operation ID.
pub(crate) fn job_id(stage_ids: &[EnforcementId]) -> Result<EnforcementId, WireError> {
    let first = stage_ids.first().ok_or("missing moderation stage IDs")?;
    let hash = Sha256::digest(serde_jcs::strict::to_vec(&(
        "oteryn.adm-g12-job.v1",
        stage_ids,
    ))?);
    let tail = u64::from_be_bytes(hash[0..8].try_into()?);
    let random_a = u16::from_be_bytes([hash[8], hash[9]]) & 0x0fff;
    let random_b = (tail & 0x3fff_ffff_ffff_ffff) | 0x8000_0000_0000_0000;
    let id = EnforcementId::try_from(format!(
        "{}-7{random_a:03x}-{:04x}-{:012x}",
        &first.as_str()[..13],
        random_b >> 48,
        random_b & 0x0000_ffff_ffff_ffff
    ))?;
    if stage_ids.iter().any(|stage| stage.as_str() == id.as_str()) {
        return Err("moderation stage collides with its derived job ID".into());
    }
    Ok(id)
}
