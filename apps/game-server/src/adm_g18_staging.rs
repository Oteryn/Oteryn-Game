//! Host-owned restore staging evidence. ADM supplies the digest and selection;
//! the host resolves the candidate through its pinned staging directory.
mod stopped_host;

pub use stopped_host::{HostStopFenceError, StoppedHost, verify_stopped_host};

use oteryn_admin_contracts::{canonical, parse_json};
use oteryn_gameplay_node_files::secure_file::{FileClass, FileError, read_checked};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt::Write, num::NonZeroU32, path::Path};

const MANIFEST_LIMIT: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreSelection {
    Backup,
    PointInTime(u64),
}

#[derive(Debug, PartialEq, Eq)]
pub enum StagingError {
    InvalidSelector,
    Read(FileError),
    InvalidManifest,
    ManifestMismatch,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupManifest {
    database_id: String,
    backup_label: String,
    archive_sha256: String,
    logical_restore_point: String,
    restored_generation: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CandidateManifest {
    version: u8,
    backup: BackupManifest,
    database_oid: NonZeroU32,
    candidate_database: String,
    restore_point: String,
    recovery: RecoveryEvidence,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RecoveryEvidence {
    Logical,
    PointInTime { archive_through: String },
}

/// Checked evidence from the host staging publisher. The database owner still
/// compares the candidate OID under its cutover locks.
#[derive(Debug)]
pub struct StagedRestore {
    pub candidate_database: String,
    pub candidate_oid: NonZeroU32,
    pub backup_label: String,
    pub restored_generation: u64,
    pub restore_point: u64,
}

pub fn read_staged_restore(
    pinned_root: &Path,
    owner: u32,
    database: &str,
    backup_digest: &str,
    selection: RestoreSelection,
) -> Result<StagedRestore, StagingError> {
    if !digest_is_valid(backup_digest) {
        return Err(StagingError::InvalidSelector);
    }
    let suffix = match selection {
        RestoreSelection::Backup => "backup".to_owned(),
        RestoreSelection::PointInTime(0) => return Err(StagingError::InvalidSelector),
        RestoreSelection::PointInTime(point) => point.to_string(),
    };
    let path = pinned_root.join(format!("{backup_digest}.{suffix}.json"));
    let bytes = read_checked(&path, FileClass::Trusted, owner, MANIFEST_LIMIT)
        .map_err(StagingError::Read)?;
    validate_manifest(&bytes, database, backup_digest, selection)
}

fn validate_manifest(
    bytes: &[u8],
    database: &str,
    backup_digest: &str,
    selection: RestoreSelection,
) -> Result<StagedRestore, StagingError> {
    let manifest: CandidateManifest =
        serde_json::from_value(parse_json(bytes).map_err(|_| StagingError::InvalidManifest)?)
            .map_err(|_| StagingError::InvalidManifest)?;
    let identity = canonical(&manifest.backup).map_err(|_| StagingError::InvalidManifest)?;
    if sha256_hex(&identity) != backup_digest || manifest.backup.database_id != database {
        return Err(StagingError::ManifestMismatch);
    }
    if manifest.version != 1
        || !digest_is_valid(&manifest.backup.archive_sha256)
        || !backup_label_is_valid(&manifest.backup.backup_label)
    {
        return Err(StagingError::InvalidManifest);
    }

    let baseline = positive_decimal(&manifest.backup.logical_restore_point)?;
    let point = positive_decimal(&manifest.restore_point)?;
    let matches = match (selection, manifest.recovery) {
        (RestoreSelection::Backup, RecoveryEvidence::Logical) => point == baseline,
        (
            RestoreSelection::PointInTime(requested),
            RecoveryEvidence::PointInTime { archive_through },
        ) => {
            let archive_through = positive_decimal(&archive_through)?;
            point == requested && (baseline..=archive_through).contains(&point)
        }
        _ => false,
    };
    if !matches {
        return Err(StagingError::ManifestMismatch);
    }
    Ok(StagedRestore {
        candidate_database: manifest.candidate_database,
        candidate_oid: manifest.database_oid,
        backup_label: manifest.backup.backup_label,
        restored_generation: positive_decimal(&manifest.backup.restored_generation)?,
        restore_point: point,
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(digest, "{byte:02x}");
    }
    digest
}

fn digest_is_valid(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn backup_label_is_valid(label: &str) -> bool {
    (1..=128).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

fn positive_decimal(value: &str) -> Result<u64, StagingError> {
    if value.starts_with('0') || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(StagingError::InvalidManifest);
    }
    value.parse().map_err(|_| StagingError::InvalidManifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn adm_g18_staging_binds_backup_identity_database_and_explicit_wal_coverage()
    -> Result<(), oteryn_admin_contracts::WireError> {
        let mut manifest = json!({
            "version": 1,
            "backup": {
                "database_id": "game-eu1",
                "backup_label": "20261207T040100Z",
                "archive_sha256": "d1012857459336a5a162d8908a6f2dfa2584857ddf6a4f1955333f753d4d5bea",
                "logical_restore_point": "1796616060",
                "restored_generation": "9"
            },
            "database_oid": 16391,
            "candidate_database": "game_eu1_staged",
            "restore_point": "1796616060",
            "recovery": {"kind": "logical"}
        });
        let digest = sha256_hex(&canonical(&manifest["backup"])?);
        let restore = validate_manifest(
            &serde_json::to_vec(&manifest)?,
            "game-eu1",
            &digest,
            RestoreSelection::Backup,
        )
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(restore.restore_point, 1_796_616_060);
        assert_eq!(restore.restored_generation, 9);
        assert_eq!(restore.candidate_oid.get(), 16391);
        assert!(matches!(
            validate_manifest(
                &serde_json::to_vec(&manifest)?,
                "game-eu2",
                &digest,
                RestoreSelection::Backup
            ),
            Err(StagingError::ManifestMismatch)
        ));

        let point = 1_796_616_120;
        manifest["restore_point"] = json!(point.to_string());
        manifest["recovery"] = json!({"kind": "point_in_time", "archive_through": "1796616200"});
        assert!(
            validate_manifest(
                &serde_json::to_vec(&manifest)?,
                "game-eu1",
                &digest,
                RestoreSelection::PointInTime(point)
            )
            .is_ok()
        );
        manifest["recovery"]["archive_through"] = json!("1796616119");
        assert!(matches!(
            validate_manifest(
                &serde_json::to_vec(&manifest)?,
                "game-eu1",
                &digest,
                RestoreSelection::PointInTime(point)
            ),
            Err(StagingError::ManifestMismatch)
        ));
        assert!(matches!(
            read_staged_restore(
                Path::new("/"),
                0,
                "game-eu1",
                "../../etc/passwd",
                RestoreSelection::Backup
            ),
            Err(StagingError::InvalidSelector)
        ));
        Ok(())
    }
}
