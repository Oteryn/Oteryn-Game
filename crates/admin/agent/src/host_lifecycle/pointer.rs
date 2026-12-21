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
}

/// One directory entry. A launch binding may start with a dot.
pub(super) fn is_entry(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains('/')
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
        .filter(|name| is_entry(name))
        .ok_or(StagedError::UnsafeLayout)?;
    Ok(Some(name.into()))
}

/// One link to move from the `expected` staged directory to `target`.
#[derive(Clone, Copy)]
pub(super) struct Change<'a> {
    pub slot: Slot,
    pub expected: Option<&'a str>,
    pub target: &'a str,
}

/// Select one staged directory. See `select_all`.
pub(super) fn select(
    activation: &Dir,
    slot: Slot,
    expected: Option<&str>,
    target: &str,
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), StagedError>,
) -> Result<Selection, SwitchError> {
    let change = Change {
        slot,
        expected,
        target,
    };
    select_all(activation, &[change], deadline, verify)?;
    Ok(Selection {
        previous: expected.map(Into::into),
    })
}

/// Compare every selected name and verify the targets under the store lock,
/// then rename the new links into place. A refusal moves no link. A failure
/// after the first rename was attempted requires reconciliation.
pub(super) fn select_all(
    activation: &Dir,
    changes: &[Change<'_>],
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), StagedError>,
) -> Result<(), SwitchError> {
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
    for change in changes {
        if selected(activation, change.slot)?.as_deref() != change.expected {
            return Err(SwitchError::ActiveChanged);
        }
    }
    verify()?;
    check_deadline(deadline)?;
    let mut pending = Vec::new();
    let prepared = changes
        .iter()
        .filter(|change| change.expected != Some(change.target))
        .try_for_each(|Change { slot, target, .. }| {
            let name = format!(".{}-{}", slot.link, Uuid::now_v7());
            activation.symlink_contents(format!("../{}/{target}", slot.staging), &name)?;
            pending.push((name, slot.link));
            Ok(())
        })
        .and_then(|()| check_deadline(deadline));
    if let Err(error) = prepared {
        for (name, _) in &pending {
            let _ = activation.remove_file(name);
        }
        return Err(error.into());
    }
    if pending.is_empty() {
        return Ok(());
    }
    for (name, link) in &pending {
        #[cfg(test)]
        if *link != RELEASE.link && activation.exists(".fail-second-rename") {
            return Err(SwitchError::IssuedUnknown(io::Error::other("test fault")));
        }
        activation
            .rename(name, activation, link)
            .map_err(SwitchError::IssuedUnknown)?;
    }
    activation
        .open(".")
        .and_then(|directory| directory.sync_all())
        .map_err(SwitchError::IssuedUnknown)
}
