//! `std::fs` calls that create fixture entries with the modes a host has. The developer's
//! umask would otherwise make them group-writable or unreadable, which the host refuses.

use std::{
    fs::{self, Permissions},
    io,
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

/// An existing file keeps its mode, as with `fs::write`.
pub(in crate::host_lifecycle) fn write(
    path: impl AsRef<Path>,
    contents: impl AsRef<[u8]>,
) -> io::Result<()> {
    let path = path.as_ref();
    let created = !path.exists();
    fs::write(path, contents)?;
    if created {
        fs::set_permissions(path, Permissions::from_mode(0o644))?;
    }
    Ok(())
}

pub(in crate::host_lifecycle) fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
    fs::create_dir(&path)?;
    fs::set_permissions(path, Permissions::from_mode(0o755))
}

pub(in crate::host_lifecycle) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    if path.is_dir() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    create_dir(path)
}
