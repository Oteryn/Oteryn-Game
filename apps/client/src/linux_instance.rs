use std::{fs::File, io, path::Path};

pub(super) fn acquire_client_instance() -> Result<File, String> {
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_dir())
        .or_else(oteryn_client::crash_report::user_data_directory)
        .ok_or_else(|| tr!("Cannot locate the Oteryn user data directory.").to_owned())?;
    acquire(&directory).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            tr!("Oteryn is already running.").into()
        } else {
            lfmt!(
                "Cannot check for a running Oteryn client: {error}",
                error = error
            )
        }
    })
}

fn acquire(directory: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};

    std::fs::create_dir_all(directory)?;
    let file = File::from(open(
        directory.join("oteryn-client.lock"),
        OFlags::CREATE | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(
            "Oteryn instance lock is not a regular file",
        ));
    }
    fs2::FileExt::try_lock_exclusive(&file)?;
    // Keep the inode in place so every process locks the same file.
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_single_instance_rejects_a_second_acquire() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let first = acquire(directory.path())?;
        assert_eq!(
            acquire(directory.path()).err().map(|error| error.kind()),
            Some(io::ErrorKind::WouldBlock)
        );
        drop(first);
        let _next = acquire(directory.path())?;
        Ok(())
    }
}
