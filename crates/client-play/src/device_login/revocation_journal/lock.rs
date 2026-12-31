use std::{fs::File, io, path::Path};

pub(super) struct JournalLock(pub(super) File);

impl JournalLock {
    pub(super) fn acquire(path: &Path) -> io::Result<Self> {
        crate::atomic_file::lock(path).map(Self)
    }

    pub(super) fn try_acquire(path: &Path) -> io::Result<Self> {
        crate::atomic_file::try_lock(path).map(Self)
    }
}

impl Drop for JournalLock {
    fn drop(&mut self) {
        // A forked helper can inherit the open file description and keep a
        // flock alive until exec, even when the descriptor is CLOEXEC.
        let _ = self.0.unlock();
    }
}

pub(super) fn publication_lock(folder: &Path) -> io::Result<JournalLock> {
    JournalLock::try_acquire(&folder.join("revocations"))
}
