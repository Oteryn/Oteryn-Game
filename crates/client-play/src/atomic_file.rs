use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
};

pub fn replace(path: &Path, bytes: &[u8], sync: bool) -> io::Result<()> {
    let temporary = staged_file(path, bytes, sync)?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub(crate) fn publish_durable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish_durable_at(path, bytes, None)
}

pub(crate) fn publish_durable_at(
    path: &Path,
    bytes: &[u8],
    modified: Option<std::time::SystemTime>,
) -> io::Result<()> {
    let temporary = staged_file(path, bytes, true)?;
    if let Some(modified) = modified {
        temporary.as_file().set_modified(modified)?;
        temporary.as_file().sync_all()?;
    }
    // keep clears FILE_ATTRIBUTE_TEMPORARY on Windows before promotion.
    let (_file, source) = temporary.keep().map_err(|error| error.error)?;
    if let Err(error) = durable_rename(&source, path) {
        let _ = std::fs::remove_file(source);
        return Err(error);
    }
    Ok(())
}

/// Publishes a file that must not exist yet: it appears complete or not at all.
pub(crate) fn publish_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = staged_file(path, bytes, true)?;
    #[cfg(any(test, feature = "test-support"))]
    refuse_for_test(path)?;
    temporary
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
fn refuse_for_test(destination: &Path) -> io::Result<()> {
    if let Some(path) = FAIL_DURABLE_RENAME.take() {
        if path == destination {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        FAIL_DURABLE_RENAME.set(Some(path));
    }
    Ok(())
}

pub(crate) fn durable_rename(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    refuse_for_test(destination)?;
    #[cfg(windows)]
    return crate::win_mutex::rename_write_through(source, destination);
    #[cfg(not(windows))]
    std::fs::rename(source, destination)?;
    #[cfg(unix)]
    File::open(
        destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?
    .sync_all()?;
    #[cfg(not(windows))]
    Ok(())
}

fn staged_file(path: &Path, bytes: &[u8], sync: bool) -> io::Result<tempfile::NamedTempFile> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(bytes)?;
    if sync {
        temporary.as_file().sync_all()?;
    }
    Ok(temporary)
}

// Lock a separate inode, since publishing the data file replaces its inode.
pub fn lock(path: &Path) -> io::Result<File> {
    lock_for(path, std::time::Duration::from_secs(1))
}

pub(crate) fn lock_for(path: &Path, timeout: std::time::Duration) -> io::Result<File> {
    let file = open_lock(path)?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "Local profile is busy",
                    ));
                }
                std::thread::sleep(remaining.min(std::time::Duration::from_millis(10)));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn try_lock(path: &Path) -> io::Result<File> {
    let file = open_lock(path)?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

pub fn open_lock(path: &Path) -> io::Result<File> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_added_extension("lock"))
}

/// Preserve the first malformed document while holding its publication lock.
pub fn preserve_malformed(path: &Path) -> io::Result<()> {
    preserve_malformed_with(path, |_message| {
        #[cfg(any(test, feature = "test-support", bevy_shell))]
        MALFORMED_NOTICES.push(_message);
    })
}

pub fn preserve_malformed_with(path: &Path, notify: impl FnOnce(&str)) -> io::Result<()> {
    let backup = path.with_added_extension("malformed");
    match std::fs::symlink_metadata(&backup) {
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut source = File::open(path)?;
    let mut copy = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )?;
    io::copy(&mut source, &mut copy)?;
    copy.as_file().sync_all()?;
    match copy.persist_noclobber(&backup) {
        Ok(_) => {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let message =
                format!("Recovered damaged {name}. The original was saved as {name}.malformed.");
            notify(&message);
            eprintln!("{message}");
            Ok(())
        }
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.error),
    }
}

#[cfg(any(test, feature = "test-support", bevy_shell))]
pub static MALFORMED_NOTICES: MalformedNotices =
    MalformedNotices(std::sync::Mutex::new(Vec::new()));

#[cfg(any(test, feature = "test-support", bevy_shell))]
#[derive(Default)]
pub struct MalformedNotices(std::sync::Mutex<Vec<String>>);

#[cfg(any(test, feature = "test-support", bevy_shell))]
impl MalformedNotices {
    pub fn push(&self, message: &str) {
        if let Ok(mut notices) = self.0.lock() {
            notices.push(message.to_owned());
        }
    }

    pub fn take(&self) -> Vec<String> {
        self.0
            .lock()
            .map(|mut notices| std::mem::take(&mut *notices))
            .unwrap_or_default()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn review_3376_malformed_backup_and_notice_are_created_once() -> io::Result<()> {
    let queue = MalformedNotices::default();
    let root = tempfile::tempdir()?;
    let path = root.path().join("profile.json");
    let backup = path.with_added_extension("malformed");
    let _lock = lock(&path)?;
    std::fs::write(&path, b"first damaged file")?;
    preserve_malformed_with(&path, |message| queue.push(message))?;
    assert_eq!(std::fs::read(&backup)?, b"first damaged file");
    let notices = queue.take();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("profile.json.malformed"));
    std::fs::write(&path, b"second damaged file")?;
    preserve_malformed_with(&path, |message| queue.push(message))?;
    assert_eq!(std::fs::read(&backup)?, b"first damaged file");
    assert!(queue.take().is_empty());
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn review_3376_held_profile_lock_has_a_deadline() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("profile.json");
    let held = lock(&path)?;
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = send.send(lock(&path).err().map(|error| error.kind()));
    });
    let observed = receive.recv_timeout(std::time::Duration::from_secs(2));
    drop(held);
    worker.join().map_err(|_| "lock thread panicked")?;
    assert!(matches!(observed, Ok(Some(io::ErrorKind::WouldBlock))));
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fail_durable_rename_to(path: &Path) {
    FAIL_DURABLE_RENAME.set(Some(path.to_owned()));
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FAIL_DURABLE_RENAME: std::cell::Cell<Option<std::path::PathBuf>> = const { std::cell::Cell::new(None) };
}
