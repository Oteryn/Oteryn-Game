//! Host-owned staged releases and the durable active-build pointer.
//
//! Callers issue a switch only after host authorization, fenced drain/save
//! evidence, and confirmed unit exit. This module never obtains release bytes.

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, Metadata, MetadataExt, OpenOptions, OpenOptionsExt},
};
use oteryn_admin_contracts::HostHash;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::{Component, Path},
    time::Instant,
};
use uuid::Uuid;

const MANIFEST: &str = "SHA256SUMS";
const GAME_BINARY: &str = "bin/oteryn-game-server";
const CURRENT: &str = "current";
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub enum StagedError {
    Missing,
    UnsafeLayout,
    DigestMismatch,
    LimitExceeded,
    Deadline,
    ReadFailed(io::Error),
}

impl From<io::Error> for StagedError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            _ => Self::ReadFailed(error),
        }
    }
}

#[derive(Debug)]
pub enum SwitchError {
    NotIssued(StagedError),
    ReadFailed(io::Error),
    Busy,
    ActiveChanged,
    IssuedUnknown(io::Error),
}

#[derive(Debug, PartialEq, Eq)]
pub struct SwitchReceipt {
    pub previous: Option<HostHash>,
    pub current: HostHash,
    pub changed: bool,
}

/// A root-provisioned local store. The release publisher leaves a complete,
/// immutable build directory in `releases/<package_digest>`. The supervisor
/// alone owns the `activation` directory and its active symlink.
pub struct StagedReleases {
    activation: Dir,
    releases: Dir,
    owner: u32,
}

impl StagedReleases {
    pub fn open(node_root: &Path) -> Result<Self, StagedError> {
        let mut components = node_root.components();
        if components.next() != Some(Component::RootDir) || node_root == Path::new("/") {
            return Err(StagedError::UnsafeLayout);
        }
        let mut root = Dir::open_ambient_dir("/", ambient_authority())?;
        for component in components {
            let Component::Normal(name) = component else {
                return Err(StagedError::UnsafeLayout);
            };
            root = root.open_dir_nofollow(name)?;
            trusted(&root.dir_metadata()?, 0)?;
        }
        Self::open_at(&root, 0)
    }

    fn open_at(root: &Dir, owner: u32) -> Result<Self, StagedError> {
        let activation = root.open_dir_nofollow("activation")?;
        let releases = root.open_dir_nofollow("releases")?;
        trusted(&activation.dir_metadata()?, owner)?;
        trusted(&releases.dir_metadata()?, owner)?;
        Ok(Self {
            activation,
            releases,
            owner,
        })
    }

    /// Check the manifest digest, every file in the digest-addressed tree and
    /// the installed entry point. The signed release is verified separately by
    /// ADM-03 admission. Run this filesystem operation on a blocking worker.
    pub fn verify(&self, package: &HostHash, deadline: Instant) -> Result<(), StagedError> {
        check_deadline(deadline)?;
        let release = self.releases.open_dir_nofollow(digest_text(package)?)?;
        trusted(&release.dir_metadata()?, self.owner)?;
        let (manifest, metadata) = open_file(&release, MANIFEST.as_ref(), self.owner)?;
        if metadata.len() > MAX_MANIFEST_BYTES {
            return Err(StagedError::LimitExceeded);
        }
        let mut bytes = Vec::new();
        manifest
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(StagedError::LimitExceeded);
        }
        if digest(Sha256::digest(&bytes).as_slice())? != *package {
            return Err(StagedError::DigestMismatch);
        }
        let mut files = manifest_paths(&bytes)?;
        if !files.contains_key(GAME_BINARY) {
            return Err(StagedError::UnsafeLayout);
        }
        let mut scan = Scan {
            files: &mut files,
            bytes_left: MAX_BYTES,
            entries_left: MAX_ENTRIES,
            owner: self.owner,
            deadline,
        };
        scan.tree(&release, "")?;
        if !files.is_empty() {
            return Err(StagedError::Missing);
        }
        Ok(())
    }

    pub fn current(&self) -> Result<Option<HostHash>, StagedError> {
        let pointer = match self.activation.read_link_contents(CURRENT) {
            Ok(pointer) => pointer,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
                return Err(StagedError::UnsafeLayout);
            }
            Err(error) => return Err(error.into()),
        };
        let path = pointer.to_str().ok_or(StagedError::UnsafeLayout)?;
        let package = path
            .strip_prefix("../releases/")
            .ok_or(StagedError::UnsafeLayout)?;
        Ok(Some(
            HostHash::try_from(package.to_owned()).map_err(|_| StagedError::UnsafeLayout)?,
        ))
    }

    /// Verify again immediately before switching and compare the active digest
    /// under the store lock. A failure after rename was attempted requires
    /// reconciliation. This method never rolls back or starts the unit.
    pub fn switch(
        &self,
        expected: Option<&HostHash>,
        package: &HostHash,
        deadline: Instant,
    ) -> Result<SwitchReceipt, SwitchError> {
        let precondition = |error: io::Error| switch_precondition(error.into());
        let lock = self
            .activation
            .open_with(
                ".switch.lock",
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .mode(0o600)
                    .follow(FollowSymlinks::No)
                    .nonblock(true),
            )
            .map_err(precondition)?
            .into_std();
        lock.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => SwitchError::Busy,
            std::fs::TryLockError::Error(error) => precondition(error),
        })?;
        let previous = self.current().map_err(switch_precondition)?;
        if previous.as_ref() != expected {
            return Err(SwitchError::ActiveChanged);
        }
        self.verify(package, deadline)
            .map_err(switch_precondition)?;
        check_deadline(deadline).map_err(switch_precondition)?;
        let changed = previous.as_ref() != Some(package);
        if changed {
            let pending = format!(".current-{}", Uuid::now_v7());
            let target = format!(
                "../releases/{}",
                digest_text(package).map_err(switch_precondition)?
            );
            self.activation
                .symlink_contents(target, &pending)
                .map_err(precondition)?;
            if let Err(error) = check_deadline(deadline) {
                let _ = self.activation.remove_file(&pending);
                return Err(SwitchError::NotIssued(error));
            }
            self.activation
                .rename(&pending, &self.activation, CURRENT)
                .map_err(SwitchError::IssuedUnknown)?;
            self.activation
                .open(".")
                .and_then(|dir| dir.sync_all())
                .map_err(SwitchError::IssuedUnknown)?;
        }
        Ok(SwitchReceipt {
            previous,
            current: package.clone(),
            changed,
        })
    }
}

fn switch_precondition(error: StagedError) -> SwitchError {
    match error {
        StagedError::ReadFailed(error) => SwitchError::ReadFailed(error),
        error => SwitchError::NotIssued(error),
    }
}

fn trusted(metadata: &Metadata, owner: u32) -> Result<(), StagedError> {
    if metadata.uid() != owner || metadata.mode() & 0o6022 != 0 {
        return Err(StagedError::UnsafeLayout);
    }
    Ok(())
}

fn open_file(directory: &Dir, name: &Path, owner: u32) -> Result<(File, Metadata), StagedError> {
    let metadata = directory.symlink_metadata(name)?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(StagedError::UnsafeLayout);
    }
    trusted(&metadata, owner)?;
    let file = directory.open_with(
        name,
        OpenOptions::new()
            .read(true)
            .follow(FollowSymlinks::No)
            .nonblock(true),
    )?;
    let opened = file.metadata()?;
    if !opened.is_file()
        || opened.nlink() != 1
        || opened.dev() != metadata.dev()
        || opened.ino() != metadata.ino()
    {
        return Err(StagedError::UnsafeLayout);
    }
    trusted(&opened, owner)?;
    Ok((file, opened))
}

fn digest_text(digest: &HostHash) -> Result<String, StagedError> {
    match serde_json::to_value(digest) {
        Ok(serde_json::Value::String(text)) => Ok(text),
        _ => Err(StagedError::UnsafeLayout),
    }
}

fn digest(bytes: &[u8]) -> Result<HostHash, StagedError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 15)]));
    }
    HostHash::try_from(text).map_err(|_| StagedError::DigestMismatch)
}

fn valid_path(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').count() <= 16
        && path.split('/').all(|part| {
            !part.starts_with('.')
                && !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
}

fn manifest_paths(bytes: &[u8]) -> Result<BTreeMap<&str, HostHash>, StagedError> {
    let text = std::str::from_utf8(bytes).map_err(|_| StagedError::UnsafeLayout)?;
    let text = text.strip_suffix('\n').ok_or(StagedError::UnsafeLayout)?;
    let mut files = BTreeMap::new();
    let mut previous = "";
    for line in text.split('\n') {
        let (hash, path) = line.split_once("  ").ok_or(StagedError::UnsafeLayout)?;
        if path <= previous || path == MANIFEST || !valid_path(path) {
            return Err(StagedError::UnsafeLayout);
        }
        let hash = HostHash::try_from(hash.to_owned()).map_err(|_| StagedError::UnsafeLayout)?;
        files.insert(path, hash);
        previous = path;
        if files.len() > MAX_ENTRIES {
            return Err(StagedError::LimitExceeded);
        }
    }
    Ok(files)
}

fn check_deadline(deadline: Instant) -> Result<(), StagedError> {
    if Instant::now() >= deadline {
        return Err(StagedError::Deadline);
    }
    Ok(())
}

struct Scan<'manifest, 'files> {
    files: &'files mut BTreeMap<&'manifest str, HostHash>,
    bytes_left: u64,
    entries_left: usize,
    owner: u32,
    deadline: Instant,
}

impl Scan<'_, '_> {
    fn tree(&mut self, directory: &Dir, prefix: &str) -> Result<(), StagedError> {
        for item in directory.entries()? {
            check_deadline(self.deadline)?;
            self.entries_left = self
                .entries_left
                .checked_sub(1)
                .ok_or(StagedError::LimitExceeded)?;
            let name = item?.file_name();
            let name = name.to_str().ok_or(StagedError::UnsafeLayout)?;
            let path = format!("{prefix}{name}");
            if !valid_path(&path) || name.contains('/') {
                return Err(StagedError::UnsafeLayout);
            }
            if path == MANIFEST {
                continue;
            }
            if directory.symlink_metadata(name)?.is_dir() {
                let child = directory.open_dir_nofollow(name)?;
                trusted(&child.dir_metadata()?, self.owner)?;
                let unverified = self.files.len();
                self.tree(&child, &format!("{path}/"))?;
                if self.files.len() == unverified {
                    return Err(StagedError::UnsafeLayout);
                }
            } else {
                let expected = self
                    .files
                    .remove(path.as_str())
                    .ok_or(StagedError::UnsafeLayout)?;
                let (file, metadata) = open_file(directory, name.as_ref(), self.owner)?;
                if path == GAME_BINARY && metadata.mode() & 0o111 == 0 {
                    return Err(StagedError::UnsafeLayout);
                }
                self.verify_file(file, metadata.len(), expected)?;
            }
        }
        Ok(())
    }

    fn verify_file(
        &mut self,
        file: File,
        size: u64,
        expected: HostHash,
    ) -> Result<(), StagedError> {
        self.bytes_left = self
            .bytes_left
            .checked_sub(size)
            .ok_or(StagedError::LimitExceeded)?;
        let mut sha = Sha256::new();
        let mut input = file.take(size + 1);
        let mut buffer = [0; 64 * 1024];
        let mut received = 0;
        loop {
            check_deadline(self.deadline)?;
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            sha.update(&buffer[..count]);
            received += count as u64;
        }
        if received != size || digest(sha.finalize().as_slice())? != expected {
            return Err(StagedError::DigestMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
