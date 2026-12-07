//! Read-only access to the backup owner's published logical archive metadata.
use crate::{config::Config, policy::Policy};
use oteryn_admin_contracts::{
    BackupEntry, BackupListParams, BackupListResult, BackupRestoreEvidence, ErrorCode as E,
    Operation, WireError, parse_json,
};
use serde::Deserialize;
use std::{
    fs::{File, symlink_metadata},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::sync::Semaphore;

const MAX_CATALOG_BYTES: u64 = 65_536;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BackupInventoryConfig {
    catalog_path: PathBuf,
    #[serde(skip, default = "catalog_reader")]
    reader: Arc<Semaphore>,
}

fn catalog_reader() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(1))
}

impl BackupInventoryConfig {
    pub(crate) fn validate(&self) -> Result<(), WireError> {
        if !self.catalog_path.is_absolute() {
            return Err("backup_inventory.catalog_path must be absolute".into());
        }
        Ok(())
    }
}

pub(crate) fn advertised(config: &Config, policy: &Policy) -> Option<&'static str> {
    let name = Operation::DbBackupList.name();
    (config.backup_inventory.is_some()
        && policy
            .operations
            .get(name)
            .is_some_and(|rule| rule.worlds.is_empty()))
    .then_some(name)
}

pub(crate) async fn list(
    config: &Config,
    policy: &Policy,
    params: BackupListParams,
) -> Result<BackupListResult, E> {
    if advertised(config, policy).is_none() {
        return Err(E::AdmForbidden);
    }
    let source = config
        .backup_inventory
        .as_ref()
        .ok_or(E::AdmTargetUnavailable)?;
    let path = source.catalog_path.clone();
    let permit = Arc::clone(&source.reader)
        .try_acquire_owned()
        .map_err(|_| E::AdmBusy)?;
    oteryn_task_supervisor::spawn_blocking_lifecycle_supervised(
        "admin.backup_inventory",
        None,
        move || {
            let _permit = permit;
            let mut snapshot = read_catalog(&path)?;
            snapshot.apply_limit(params);
            Ok(snapshot)
        },
    )
    .await
    .map_err(|_| E::AdmInternal)?
}

fn read_catalog(path: &Path) -> Result<BackupListResult, E> {
    // Only a trusted host publisher may write the directory. It publishes
    // complete regular-file snapshots by rename.
    let metadata = symlink_metadata(path).map_err(|_| E::AdmTargetUnavailable)?;
    if !metadata.is_file() {
        return Err(E::AdmTargetUnavailable);
    }
    if metadata.len() > MAX_CATALOG_BYTES {
        return Err(E::AdmLimitExceeded);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| E::AdmTargetUnavailable)?
        .take(MAX_CATALOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| E::AdmTargetUnavailable)?;
    if bytes.len() as u64 > MAX_CATALOG_BYTES {
        return Err(E::AdmLimitExceeded);
    }
    let snapshot: BackupListResult =
        serde_json::from_value(parse_json(&bytes).map_err(|_| E::AdmTargetUnavailable)?)
            .map_err(|_| E::AdmTargetUnavailable)?;
    if !utc_seconds(&snapshot.published_at)
        || snapshot
            .backups()
            .windows(2)
            .any(|rows| rows[0].backup_id <= rows[1].backup_id)
        || snapshot
            .backups()
            .iter()
            .any(|entry| !valid_entry(entry, &snapshot.published_at))
    {
        return Err(E::AdmTargetUnavailable);
    }
    Ok(snapshot)
}

fn utc_seconds(value: &str) -> bool {
    value.len() == 20 && value.ends_with('Z') && crate::policy::timestamp(value).is_some()
}

fn valid_entry(entry: &BackupEntry, published_at: &str) -> bool {
    utc_seconds(&entry.created_at)
        && entry.created_at.as_str() <= published_at
        && entry.backup_id == entry.created_at.replace(['-', ':'], "")
        && !entry.size_bytes.starts_with(['0', '+'])
        && entry.size_bytes.parse::<u64>().is_ok_and(|size| size > 0)
        && entry.sha256.len() == 64
        && entry
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && match &entry.restore_test {
            BackupRestoreEvidence::NotTested(()) => true,
            BackupRestoreEvidence::Tested(test) => {
                utc_seconds(&test.completed_at)
                    && test.completed_at >= entry.created_at
                    && test.completed_at.as_str() <= published_at
            }
        }
}
