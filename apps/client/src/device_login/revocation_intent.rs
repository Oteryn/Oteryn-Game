use super::*;

pub(super) const INTENT_FILE: &str = "revoke.pending";

impl DeviceLogin {
    pub(super) fn intent_path(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|folder| folder.join(INTENT_FILE))
    }

    /// Fence this process immediately and publish the intent before spawning a worker.
    pub(crate) fn block_remembered(&self) -> Result<(), NativeLoginError> {
        self.commerce.clear();
        let process = self.journal.record_process_intent()?;
        #[cfg(target_os = "linux")]
        let process = process || self.vault.process_only();
        if !process && let Some(path) = self.intent_path() {
            // On Linux the worker inspects the keyring after the fence is durable.
            // A locked or missing service must not stop local cancellation.
            // An unreadable item is kept; the intent alone fences it until a later read.
            #[cfg(not(target_os = "linux"))]
            if let Ok(Some(bytes)) = self.vault.read()
                && bytes.len() <= 1024
                && let Ok(session) = serde_json::from_slice::<DeviceSession>(&bytes)
            {
                self.journal.stage(&session.device_credential)?;
            }
            publish_intent(&path)?;
        }
        self.forget_requested.store(true, Ordering::Release);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn fence_remembered_revocation(&self) -> Result<(), NativeLoginError> {
        if let Some(path) = self.intent_path()
            && !self.revocation_pending()?
        {
            publish_intent(&path)?;
        }
        Ok(())
    }

    pub(super) fn revocation_pending(&self) -> Result<bool, NativeLoginError> {
        self.intent_path().map_or(Ok(false), |path| {
            path.try_exists().map_err(|_| storage_error())
        })
    }

    /// The caller holds the credential lock and has successfully cleared the vault.
    pub(super) fn complete_local_revocation(&self) -> Result<(), NativeLoginError> {
        if let Some(path) = self.intent_path() {
            match std::fs::remove_file(path) {
                Ok(()) => self.sync_intent_directory()?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(storage_error()),
            }
        }
        self.forget_requested.store(false, Ordering::Release);
        Ok(())
    }

    fn sync_intent_directory(&self) -> Result<(), NativeLoginError> {
        #[cfg(unix)]
        if let Some(folder) = &self.folder {
            std::fs::File::open(folder)
                .and_then(|directory| directory.sync_all())
                .map_err(|_| storage_error())?;
        }
        Ok(())
    }
}

pub(super) fn publish_intent(path: &std::path::Path) -> Result<(), NativeLoginError> {
    crate::atomic_file::publish_durable(path, b"revoke\n").map_err(|_| storage_error())
}
