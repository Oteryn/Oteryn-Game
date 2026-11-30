//! Ordered deferred receipts. Only the recent portion is held in memory.

use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    num::NonZeroU32,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use super::{MAX_RECENT, PendingDropGroup};

#[derive(Debug, Clone, Default)]
pub struct PendingDropGroups {
    overflow: Option<Journal>,
    recent: VecDeque<PendingDropGroup>,
}

impl PendingDropGroups {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn push(&mut self, group: PendingDropGroup) -> io::Result<()> {
        if self.recent.len() == MAX_RECENT
            && let Some(oldest) = self.recent.front()
        {
            Journal::append(&mut self.overflow, oldest)?;
            self.recent.pop_front();
        }
        self.recent.push_back(group);
        Ok(())
    }

    /// Replay the overflow first. A failed rewrite leaves the original groups available for retry.
    pub(super) fn retain_mut(
        &mut self,
        mut keep: impl FnMut(&mut PendingDropGroup, bool) -> bool,
    ) -> io::Result<()> {
        if let Some(journal) = &self.overflow {
            let mut remaining = None;
            journal.read(|mut group| {
                if keep(&mut group, false) {
                    Journal::append(&mut remaining, &group)?;
                }
                Ok(())
            })?;
            self.overflow = remaining;
        }
        self.recent.retain_mut(|group| keep(group, true));
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct Journal {
    file: Arc<Mutex<JournalFile>>,
    // A cloned Panel sees its own prefix even if the live panel keeps appending.
    end: u64,
}

#[derive(Debug)]
struct JournalFile {
    file: File,
    end: u64,
    #[cfg(not(any(unix, windows)))]
    _path: TempPath,
}

#[cfg(not(any(unix, windows)))]
#[derive(Debug)]
struct TempPath(std::path::PathBuf);

#[cfg(not(any(unix, windows)))]
impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl JournalFile {
    fn create() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
            options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
        }
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "oteryn-tracked-loot-{}-{serial}",
                std::process::id()
            ));
            match options.open(&path) {
                Ok(file) => {
                    // Keep the handle for replay and let the OS reclaim the file on exit.
                    #[cfg(unix)]
                    std::fs::remove_file(&path)?;
                    return Ok(Self {
                        file,
                        end: 0,
                        #[cfg(not(any(unix, windows)))]
                        _path: TempPath(path),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Journal {
    fn append(journal: &mut Option<Self>, group: &PendingDropGroup) -> io::Result<()> {
        if let Some(current) = journal {
            let mut shared = current
                .file
                .lock()
                .map_err(|_| io::Error::other("deferred loot journal lock poisoned"))?;
            if current.end == shared.end {
                current.end = write_group(&mut shared, group)?;
                return Ok(());
            }
        }

        let mut target = JournalFile::create()?;
        if let Some(current) = journal {
            let mut shared = current
                .file
                .lock()
                .map_err(|_| io::Error::other("deferred loot journal lock poisoned"))?;
            shared.file.rewind()?;
            let copied = io::copy(&mut (&mut shared.file).take(current.end), &mut target.file)?;
            if copied != current.end {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            target.end = copied;
        }
        let end = write_group(&mut target, group)?;
        *journal = Some(Self {
            file: Arc::new(Mutex::new(target)),
            end,
        });
        Ok(())
    }

    fn read(&self, mut visit: impl FnMut(PendingDropGroup) -> io::Result<()>) -> io::Result<()> {
        let mut shared = self
            .file
            .lock()
            .map_err(|_| io::Error::other("deferred loot journal lock poisoned"))?;
        shared.file.rewind()?;
        let mut input = BufReader::new(&mut shared.file).take(self.end);
        while input.limit() != 0 {
            visit(read_group(&mut input)?)?;
        }
        Ok(())
    }
}

fn write_group(target: &mut JournalFile, group: &PendingDropGroup) -> io::Result<u64> {
    let count = u32::try_from(group.items.len()).map_err(io::Error::other)?;
    let mut bytes = Vec::with_capacity(37 + group.items.len() * 4);
    bytes.extend_from_slice(&group.receipt.to_le_bytes());
    bytes.extend_from_slice(&group.received_at.as_secs().to_le_bytes());
    bytes.extend_from_slice(&group.received_at.subsec_nanos().to_le_bytes());
    bytes.extend_from_slice(&group.threshold.to_le_bytes());
    bytes.extend_from_slice(&group.race.map_or(0, NonZeroU32::get).to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.push(u8::from(group.counted));
    for item in &group.items {
        bytes.extend_from_slice(&item.to_le_bytes());
    }
    target.file.seek(SeekFrom::Start(target.end))?;
    target.file.write_all(&bytes)?;
    target.end += bytes.len() as u64;
    Ok(target.end)
}

fn read_group(input: &mut impl Read) -> io::Result<PendingDropGroup> {
    let receipt = u64::from_le_bytes(read_bytes(input)?);
    let seconds = u64::from_le_bytes(read_bytes(input)?);
    let nanos = u32::from_le_bytes(read_bytes(input)?);
    let threshold = u64::from_le_bytes(read_bytes(input)?);
    let race = NonZeroU32::new(u32::from_le_bytes(read_bytes(input)?));
    let count = u32::from_le_bytes(read_bytes(input)?);
    let [counted] = read_bytes(input)?;
    let items = (0..count)
        .map(|_| Ok(u32::from_le_bytes(read_bytes(input)?)))
        .collect::<io::Result<_>>()?;
    Ok(PendingDropGroup {
        receipt,
        received_at: Duration::new(seconds, nanos),
        race,
        items,
        threshold,
        counted: counted != 0,
    })
}

fn read_bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}
