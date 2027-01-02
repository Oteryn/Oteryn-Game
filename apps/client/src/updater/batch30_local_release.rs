//! The current release as a package that is already on the disk. The real operations need a
//! signed channel whose root is pinned at build time; `tests/updater.rs` of the platform client
//! covers that channel. The check of the files and the repair here are the real ones.
use super::{Action, active_release, install, read_release_pointer, release_id_from_slot};
use oteryn_platform_client::updates::UpdateError;
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

pub(crate) const RELEASE: &str = "rel-a";
pub(crate) const CLIENT: &str = "oteryn-client.exe";
pub(crate) const THEME: &str = "assets/theme.bin";
pub(crate) const FILES: [(&str, &[u8]); 2] =
    [(CLIENT, b"signed executable"), (THEME, b"signed theme")];

fn package(directory: &Path) -> PathBuf {
    directory.join("package.zip")
}

/// Writes the package and installs it as the release in use.
pub(crate) fn installed(directory: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut zip = zip::ZipWriter::new(fs::File::create(package(directory))?);
    for (name, bytes) in FILES {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    install::install(&package(directory), directory, RELEASE, None)?;
    Ok(())
}

/// The part of an operation that comes after the download.
pub(crate) fn run(directory: &Path, action: Action) -> Result<String, UpdateError> {
    let pointer = read_release_pointer(directory).map_err(|_| UpdateError::Storage)?;
    let current = active_release(&pointer).unwrap_or_default();
    match action {
        Action::Check => Ok(format!("Release: {RELEASE}\nInstalled: {current}")),
        Action::Verify => {
            if release_id_from_slot(current) != Some(RELEASE) {
                return Err(UpdateError::Unavailable);
            }
            install::verify_archive(
                &package(directory),
                &directory.join("releases").join(current),
            )?;
            Ok("The installed files are whole.".into())
        }
        Action::Update | Action::Repair => {
            install::install(&package(directory), directory, RELEASE, None)
        }
    }
}
