//! First layout of an installed, empty node root from a closed local profile.
//! It never creates the root, reaches a network or starts a unit.

use super::{
    configuration::{NODE_FILE, parse_nodespec, read_nodespec, service_nodespec},
    pointer::{self, CERTIFICATE, LAUNCH, NODESPEC, RELEASE},
    staged::{StagedError, SwitchError},
    store::{NodeStore, digest, directory},
};
use cap_fs_ext::DirExt;
use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt, Permissions, PermissionsExt};
use oteryn_admin_contracts::{HostHash, HostId};
use std::{
    io::{self, Write},
    time::Instant,
};
use uuid::Uuid;

const ACTIVATION: &str = "activation";

#[derive(Clone)]
pub(super) struct Provision {
    pub profile_id: HostId,
    pub nodespec: HostHash,
}

impl Provision {
    /// Check the installed profile and that the root was never provisioned.
    pub fn verify(&self, store: &NodeStore) -> Result<(), StagedError> {
        self.prepare(store).map(drop)
    }

    fn prepare(&self, store: &NodeStore) -> Result<(Dir, u32, Vec<u8>), StagedError> {
        let (root, owner) = store.open()?;
        match directory(&root, ACTIVATION, owner) {
            Err(StagedError::Missing) => {}
            activation => {
                if digest(&activation?, NODESPEC)?.is_some() {
                    return Err(StagedError::UnsafeLayout);
                }
            }
        }
        let profile = self.profile_id.as_str();
        if profile.starts_with('.') || profile.contains('/') {
            return Err(StagedError::UnsafeLayout);
        }
        let profiles = store.profiles()?;
        let profile = directory(&profiles, profile, owner)?;
        let bytes = read_nodespec(&profile, &self.nodespec, owner)?;
        parse_nodespec(&bytes)?;
        Ok((root, owner, bytes))
    }

    /// Create the layout and select the configuration last. Existing trusted
    /// directories are kept, so a cleared interruption can be provisioned again.
    pub fn install(&self, store: &NodeStore, deadline: Instant) -> Result<(), SwitchError> {
        let (root, owner, bytes) = self.prepare(store)?;
        // Any failure from here leaves a partial layout that needs a review.
        let partial = |error: StagedError| {
            SwitchError::IssuedUnknown(io::Error::other(format!("partial layout: {error:?}")))
        };
        self.lay_out(&root, owner, &bytes).map_err(partial)?;
        let activation = directory(&root, ACTIVATION, owner).map_err(partial)?;
        pointer::select(
            &activation,
            NODESPEC,
            None,
            self.nodespec.as_str(),
            deadline,
            || self.staged(&root, owner),
        )
        .map(drop)
        .map_err(|error| match error {
            error @ SwitchError::IssuedUnknown(_) => error,
            error => SwitchError::IssuedUnknown(io::Error::other(format!("{error:?}"))),
        })
    }

    fn staged(&self, root: &Dir, owner: u32) -> Result<(), StagedError> {
        let staging = directory(root, NODESPEC.staging, owner)?;
        service_nodespec(&staging, &self.nodespec, owner).map(drop)
    }

    fn lay_out(&self, root: &Dir, owner: u32, bytes: &[u8]) -> Result<(), StagedError> {
        for name in [
            ACTIVATION,
            RELEASE.staging,
            LAUNCH.staging,
            NODESPEC.staging,
            CERTIFICATE.staging,
        ] {
            create(root, name)?;
            directory(root, name, owner)?;
            // Trusted, so ours. An interrupted run may have left it under the
            // supervisor's umask, closed to the node's service account.
            root.set_permissions(name, Permissions::from_mode(0o755))?;
        }
        stage_nodespec(root, &self.nodespec, bytes, owner)?;
        sync(root)?;
        self.staged(root, owner)
    }
}

/// Publish `bytes` as `nodespecs/<name>/node.toml` unless it is already staged.
pub(super) fn stage_nodespec(
    root: &Dir,
    name: &HostHash,
    bytes: &[u8],
    owner: u32,
) -> Result<(), StagedError> {
    let staging = directory(root, NODESPEC.staging, owner)?;
    if matches!(
        directory(&staging, name.as_str(), owner),
        Err(StagedError::Missing)
    ) {
        let pending = format!(".{}", Uuid::now_v7());
        create(&staging, &pending)?;
        let directory = staging.open_dir_nofollow(&pending)?;
        let mut file = directory.open_with(
            NODE_FILE,
            OpenOptions::new().write(true).create_new(true).mode(0o644),
        )?;
        file.write_all(bytes)?;
        file.set_permissions(Permissions::from_mode(0o644))?;
        file.sync_all()?;
        sync(&directory)?;
        staging.rename(&pending, &staging, name.as_str())?;
    }
    sync(&staging)?;
    service_nodespec(&staging, name, owner).map(drop)
}

/// Readable by the node's service account whatever the supervisor's umask is.
fn create(parent: &Dir, name: &str) -> Result<(), StagedError> {
    match parent.create_dir(name) {
        Ok(()) => Ok(parent.set_permissions(name, Permissions::from_mode(0o755))?),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn sync(directory: &Dir) -> Result<(), StagedError> {
    Ok(directory.open(".")?.sync_all()?)
}
