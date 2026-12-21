//! The configured node root. Every path is resolved from retained directory
//! descriptors beneath it, so no command can name another location.

use super::{
    pointer::{self, CERTIFICATE, LAUNCH, NODESPEC, RELEASE, Selection, Slot},
    staged::{
        StagedError, StagedReleases, SwitchError, SwitchReceipt, open_file, open_root, trusted,
    },
};
use cap_fs_ext::DirExt;
use cap_std::fs::{Dir, Metadata};
use oteryn_admin_contracts::{HostHash, HostId};
use oteryn_gameplay_node_files::operator_files::{
    LaunchAuthorizationFile, MAX_OPERATOR_FILE_BYTES,
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

const AUTHORIZATION: &str = "authorization.json";

/// Installed with the supervisor inventory. Without this table, only verbs
/// that do not touch the node root can run.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeStore {
    root: PathBuf,
    /// The one rules ABI this host's durable World state is compatible with.
    #[serde(default)]
    pub(super) rules_abi: Option<HostId>,
    /// Dotted leaf keys that `apply-nodespec` may change. Empty allows none.
    #[serde(default)]
    pub(super) nodespec_allowed_keys: Vec<String>,
    /// Root-owned directory of the closed local provisioning profiles.
    #[serde(default)]
    pub(super) profile_root: Option<PathBuf>,
    #[cfg(test)]
    #[serde(skip)]
    pub(super) fixture_owner: Option<u32>,
}

/// The active selections in the node root.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    pub release: Option<HostHash>,
    pub launch: Option<String>,
    pub nodespec: Option<HostHash>,
    pub certificate: Option<HostHash>,
}

impl NodeStore {
    #[cfg(test)]
    pub(super) fn fixture(root: PathBuf, owner: u32) -> Self {
        Self {
            root,
            rules_abi: None,
            nodespec_allowed_keys: Vec::new(),
            profile_root: None,
            fixture_owner: Some(owner),
        }
    }

    pub(super) fn open(&self) -> Result<(Dir, u32), StagedError> {
        self.open_installed(&self.root)
    }

    pub(super) fn profiles(&self) -> Result<Dir, StagedError> {
        let path = self.profile_root.as_ref().ok_or(StagedError::Missing)?;
        Ok(self.open_installed(path)?.0)
    }

    fn open_installed(&self, path: &Path) -> Result<(Dir, u32), StagedError> {
        #[cfg(test)]
        if let Some(owner) = self.fixture_owner {
            let root = Dir::open_ambient_dir(path, cap_std::ambient_authority())?;
            return Ok((root, owner));
        }
        Ok((open_root(path)?, 0))
    }

    pub(super) fn activation(&self) -> Result<(Dir, Dir, u32), StagedError> {
        let (root, owner) = self.open()?;
        let activation = directory(&root, "activation", owner)?;
        Ok((root, activation, owner))
    }

    pub(super) fn inventory(&self) -> Result<Inventory, StagedError> {
        let (_, activation, _) = match self.activation() {
            Err(StagedError::Missing) => return Ok(Inventory::default()),
            opened => opened?,
        };
        Ok(Inventory {
            release: digest(&activation, RELEASE)?,
            launch: pointer::selected(&activation, LAUNCH)?,
            nodespec: digest(&activation, NODESPEC)?,
            certificate: digest(&activation, CERTIFICATE)?,
        })
    }

    /// Require the owner-staged one-use authorization that carries `binding`.
    pub(super) fn verify_launch(&self, binding: &str) -> Result<(), StagedError> {
        let (root, _, owner) = self.activation()?;
        launch(&root, binding, owner)
    }

    pub(super) fn select_launch(
        &self,
        binding: &str,
        deadline: Instant,
    ) -> Result<Selection, SwitchError> {
        let (root, activation, owner) = self.activation()?;
        let current = pointer::selected(&activation, LAUNCH)?;
        pointer::select(
            &activation,
            LAUNCH,
            current.as_deref(),
            binding,
            deadline,
            || launch(&root, binding, owner),
        )
    }

    fn releases(&self) -> Result<StagedReleases, StagedError> {
        let (root, owner) = self.open()?;
        StagedReleases::open_at(&root, owner)
    }

    pub(super) fn verify_release(
        &self,
        package: &HostHash,
        deadline: Instant,
    ) -> Result<(), StagedError> {
        self.releases()?.verify(package, deadline)
    }

    pub(super) fn switch_release(
        &self,
        expected: Option<&HostHash>,
        package: &HostHash,
        deadline: Instant,
    ) -> Result<SwitchReceipt, SwitchError> {
        self.releases()?.switch(expected, package, deadline)
    }
}

pub(super) fn digest(activation: &Dir, slot: Slot) -> Result<Option<HostHash>, StagedError> {
    pointer::selected(activation, slot)?
        .map(|name| HostHash::try_from(name).map_err(|_| StagedError::UnsafeLayout))
        .transpose()
}

pub(super) fn directory(parent: &Dir, name: &str, owner: u32) -> Result<Dir, StagedError> {
    let child = parent.open_dir_nofollow(name)?;
    trusted(&child.dir_metadata()?, owner)?;
    Ok(child)
}

pub(super) fn read(
    parent: &Dir,
    name: &str,
    limit: usize,
    owner: u32,
) -> Result<(Vec<u8>, Metadata), StagedError> {
    let (file, metadata) = open_file(parent, name.as_ref(), owner)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(StagedError::LimitExceeded);
    }
    Ok((bytes, metadata))
}

fn launch(root: &Dir, binding: &str, owner: u32) -> Result<(), StagedError> {
    if binding.starts_with('.') || binding.contains('/') {
        return Err(StagedError::UnsafeLayout);
    }
    let staged = directory(&directory(root, LAUNCH.staging, owner)?, binding, owner)?;
    let (bytes, _) = read(&staged, AUTHORIZATION, MAX_OPERATOR_FILE_BYTES, owner)?;
    match LaunchAuthorizationFile::decode(&bytes) {
        Ok(file) if file.launch_binding == binding => Ok(()),
        _ => Err(StagedError::DigestMismatch),
    }
}
