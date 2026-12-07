//! Optional diagnostic file for the local ADM log reader.

use oteryn_error_codes::{Level, Line};
use rustix::fd::OwnedFd;
use rustix::fs::{FileType, Mode, OFlags, fstat, openat, renameat, statat};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Write},
    os::unix::fs::FileExt,
    path::Path,
    sync::{Mutex, OnceLock},
};

const FILE_BYTES: u64 = 1024 * 1024;
const MAX_LINE_BYTES: usize = 8192;
static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();

struct Sink {
    file: RotatingFile,
    world: String,
    channel: String,
}

struct RotatingFile {
    directory: OwnedFd,
    name: OsString,
    previous: OsString,
    owner: u32,
    active: File,
    bytes: u64,
    needs_newline: bool,
    limit: u64,
    _lock: File,
}

impl RotatingFile {
    fn open(path: &Path, limit: u64) -> io::Result<Self> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let directory_path = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let owner = super::secure_file::effective_uid();
        let directory = super::secure_file::open_read_directory(directory_path, owner)
            .map_err(|_| io::ErrorKind::PermissionDenied)?;
        Self::open_at(directory, name, owner, limit)
    }

    fn open_at(directory: OwnedFd, name: &OsStr, owner: u32, limit: u64) -> io::Result<Self> {
        let previous = suffix(name, ".1");
        let lock = open_file(
            &directory,
            &suffix(name, ".lock"),
            owner,
            Mode::RUSR | Mode::WUSR,
        )?;
        lock.try_lock().map_err(io::Error::from)?;

        match statat(&directory, &previous, rustix::fs::AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => {
                validate_file(&stat, owner, limit)?;
            }
            Err(rustix::io::Errno::NOENT) => {}
            Err(error) => return Err(error.into()),
        }
        let active = open_file(&directory, name, owner, log_mode())?;
        let bytes = validate_file(&fstat(&active)?, owner, limit)?;
        let mut last = *b"\n";
        if bytes != 0 {
            active.read_exact_at(&mut last, bytes - 1)?;
        }
        Ok(Self {
            directory,
            name: name.to_owned(),
            previous,
            owner,
            active,
            bytes,
            needs_newline: last[0] != b'\n',
            limit,
            _lock: lock,
        })
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        let size = line.len() as u64 + 1;
        if line.len() > MAX_LINE_BYTES || size > self.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.bytes + size + u64::from(self.needs_newline) > self.limit {
            renameat(&self.directory, &self.name, &self.directory, &self.previous)?;
            self.active = open_file(&self.directory, &self.name, self.owner, log_mode())?;
            self.bytes = 0;
            self.needs_newline = false;
        }
        let mut record = Vec::with_capacity(line.len() + 2);
        if self.needs_newline {
            record.push(b'\n');
        }
        record.extend_from_slice(line.as_bytes());
        record.push(b'\n');
        self.active.write_all(&record)?;
        self.bytes += record.len() as u64;
        self.needs_newline = false;
        Ok(())
    }
}

fn suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut result = name.to_owned();
    result.push(suffix);
    result
}

fn log_mode() -> Mode {
    Mode::RUSR | Mode::WUSR | Mode::RGRP
}

fn validate_file(stat: &rustix::fs::Stat, owner: u32, limit: u64) -> io::Result<u64> {
    let size = u64::try_from(stat.st_size).map_err(|_| io::ErrorKind::InvalidData)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || stat.st_uid != owner
        || stat.st_nlink != 1
        || stat.st_mode & 0o037 != 0
        || size > limit
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(size)
}

fn open_file(dir: &OwnedFd, name: &OsStr, owner: u32, mode: Mode) -> io::Result<File> {
    let fd = openat(
        dir,
        name,
        OFlags::RDWR
            | OFlags::APPEND
            | OFlags::CREATE
            | OFlags::NOFOLLOW
            | OFlags::CLOEXEC
            | OFlags::NONBLOCK,
        mode,
    )?;
    validate_file(&fstat(&fd)?, owner, u64::MAX)?;
    Ok(File::from(fd))
}

pub(super) fn configure(path: &Path, world: &str, channel: &str) -> io::Result<()> {
    let file = RotatingFile::open(path, FILE_BYTES)?;
    SINK.set(Mutex::new(Some(Sink {
        file,
        world: world.to_owned(),
        channel: channel.to_owned(),
    })))
    .map_err(|_| io::ErrorKind::AlreadyExists.into())
}

pub(super) fn write(process: &str, line: &Line<'_>, at: u64) {
    let Some(sink) = SINK.get() else { return };
    let mut sink = sink.lock().unwrap_or_else(|error| error.into_inner());
    let Some(active) = sink.as_mut() else { return };
    let mut scoped = line.clone();
    if scoped.world.is_none() {
        scoped.world = Some(&active.world);
    }
    if scoped.channel.is_none() {
        scoped.channel = Some(&active.channel);
    }
    let rendered = scoped.render(process, at);
    if let Err(error) = active.file.write(&rendered) {
        // A failed write can leave a partial record. Stop appending and keep stderr.
        *sink = None;
        let kind = format!("{:?}", error.kind());
        let warning = Line::new(Level::Warn, "node", "log_file_disabled")
            .code(super::serve::BootErrorKind::BindFailed.code())
            .detail(&kind);
        eprintln!("{}", warning.render(process, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_file_rotates_within_its_bound() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "oteryn-log-file-{}-{}",
            std::process::id(),
            oteryn_error_codes::unix_ms()
        ));
        std::fs::create_dir(&path)?;
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                drop(std::fs::remove_dir_all(&self.0));
            }
        }
        let scratch = Scratch(path);
        let name = OsStr::new("node.log");
        let log = scratch.0.join(name);
        let open = || {
            // The Cloud test sandbox maps / to a non-root UID. Pin this test's own
            // directory directly so the rotation test is independent of that mapping.
            let directory = rustix::fs::open(
                &scratch.0,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            RotatingFile::open_at(
                directory,
                name,
                super::super::secure_file::effective_uid(),
                10,
            )
        };
        let mut sink = open()?;
        sink.write("1234")?;
        sink.write("5678")?;
        sink.write("9012")?;
        sink.write("3456")?;
        sink.write("7890")?;
        assert_eq!(std::fs::read_to_string(&log)?, "7890\n");
        assert_eq!(
            std::fs::read_to_string(scratch.0.join("node.log.1"))?,
            "9012\n3456\n"
        );
        assert!(open().is_err());
        drop(sink);
        let mut reopened = open()?;
        reopened.write("abcd")?;
        assert_eq!(std::fs::metadata(&log)?.len(), 10);
        drop(reopened);
        // Simulate a process interrupted partway through its last append.
        std::fs::write(&log, "partial")?;
        let mut reopened = open()?;
        reopened.write("!")?;
        assert_eq!(std::fs::read_to_string(log)?, "partial\n!\n");
        Ok(())
    }
}
