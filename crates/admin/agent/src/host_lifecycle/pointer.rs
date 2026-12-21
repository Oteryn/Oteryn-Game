//! Atomic selection of one staged directory through a relative link in the
//! node root's `activation` directory.

use super::staged::{StagedError, SwitchError, check_deadline};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions, OpenOptionsExt};
use std::{io, time::Instant};
use uuid::Uuid;

/// Names one link in `activation` and the staging directory it may select from.
#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub link: &'static str,
    pub staging: &'static str,
}

pub(super) const RELEASE: Slot = Slot {
    link: "current",
    staging: "releases",
};
pub(super) const LAUNCH: Slot = Slot {
    link: "launch",
    staging: "launches",
};
pub(super) const NODESPEC: Slot = Slot {
    link: "nodespec",
    staging: "nodespecs",
};
pub(super) const CERTIFICATE: Slot = Slot {
    link: "certificate",
    staging: "certificates",
};

#[derive(Debug)]
pub(super) struct Selection {
    pub previous: Option<String>,
    pub changed: bool,
}

pub(super) fn selected(activation: &Dir, slot: Slot) -> Result<Option<String>, StagedError> {
    let link = match activation.read_link_contents(slot.link) {
        Ok(link) => link,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
            return Err(StagedError::UnsafeLayout);
        }
        Err(error) => return Err(error.into()),
    };
    let name = link
        .to_str()
        .and_then(|path| path.strip_prefix("../"))
        .and_then(|path| path.strip_prefix(slot.staging))
        .and_then(|path| path.strip_prefix('/'))
        .filter(|name| !name.is_empty() && !name.starts_with('.') && !name.contains('/'))
        .ok_or(StagedError::UnsafeLayout)?;
    Ok(Some(name.into()))
}

/// Compare the selected name and verify the target under the store lock, then
/// rename the new link into place. A failure after the rename was attempted
/// requires reconciliation.
pub(super) fn select(
    activation: &Dir,
    slot: Slot,
    expected: Option<&str>,
    target: &str,
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), StagedError>,
) -> Result<Selection, SwitchError> {
    let precondition = |error: io::Error| SwitchError::from(StagedError::from(error));
    let lock = activation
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
    let previous = selected(activation, slot)?;
    if previous.as_deref() != expected {
        return Err(SwitchError::ActiveChanged);
    }
    verify()?;
    check_deadline(deadline)?;
    let changed = previous.as_deref() != Some(target);
    if changed {
        let pending = format!(".{}-{}", slot.link, Uuid::now_v7());
        activation
            .symlink_contents(format!("../{}/{target}", slot.staging), &pending)
            .map_err(precondition)?;
        if let Err(error) = check_deadline(deadline) {
            let _ = activation.remove_file(&pending);
            return Err(SwitchError::NotIssued(error));
        }
        activation
            .rename(&pending, activation, slot.link)
            .map_err(SwitchError::IssuedUnknown)?;
        activation
            .open(".")
            .and_then(|directory| directory.sync_all())
            .map_err(SwitchError::IssuedUnknown)?;
    }
    Ok(Selection { previous, changed })
}
