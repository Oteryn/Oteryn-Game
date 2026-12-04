use std::{io, path::Path};

pub(super) use crate::atomic_file::FileLock as JournalLock;

pub(super) fn publication_lock(folder: &Path) -> io::Result<JournalLock> {
    crate::atomic_file::try_lock(&folder.join("revocations"))
}
