use super::*;
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "linux"))]
use std::io::Read;
use std::{path::Path, sync::Mutex};

type ResolveVault = dyn Fn(&str) -> Arc<dyn vault::Vault> + Send + Sync;
const PREFIX: &str = "revoke-credential-";

#[cfg(all(test, target_os = "linux"))]
thread_local! {
    static FAIL_MARKER_REMOVE: std::cell::Cell<Option<PathBuf>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn fail_next_marker_remove(path: PathBuf) {
    FAIL_MARKER_REMOVE.set(Some(path));
}

#[derive(Default)]
struct ProcessCredential {
    credential: Option<DeviceCredential>,
    forgetting: bool,
    pending: Vec<DeviceCredential>,
}

pub(super) struct Journal {
    folder: Option<PathBuf>,
    resolve: Arc<ResolveVault>,
    process: Mutex<ProcessCredential>,
    #[cfg(target_os = "linux")]
    remembered: Arc<dyn vault::Vault>,
    #[cfg(target_os = "linux")]
    pending_clears: Mutex<Vec<String>>,
}

impl Journal {
    pub(super) fn new(folder: Option<PathBuf>) -> Self {
        let namespace = folder
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The profile folder name is the vault key used by DeviceLogin::configured.
        #[cfg(target_os = "linux")]
        let remembered = vault::system(format!("Oteryn/NativeDevice/{namespace}"));
        let journal = Self::with_vault(
            folder,
            Arc::new(move |reference| {
                vault::revocations(format!("Oteryn/NativeRevoke/{namespace}/{reference}"))
            }),
        );
        #[cfg(target_os = "linux")]
        let journal = journal.with_remembered_vault(remembered);
        journal
    }

    pub(super) fn with_vault(folder: Option<PathBuf>, resolve: Arc<ResolveVault>) -> Self {
        Self {
            folder,
            resolve,
            process: Mutex::default(),
            #[cfg(target_os = "linux")]
            remembered: Arc::new(vault::Unavailable),
            #[cfg(target_os = "linux")]
            pending_clears: Mutex::default(),
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn with_remembered_vault(mut self, remembered: Arc<dyn vault::Vault>) -> Self {
        self.remembered = remembered;
        self
    }

    /// Returns true when a specific process credential, rather than the remembered vault
    /// entry, is the target. The marker contains only a digest that names a vault entry.
    pub(super) fn record_process_intent(&self) -> Result<bool, NativeLoginError> {
        let mut process = self.process.lock().map_err(|_| storage_error())?;
        if let Some(credential) = process.credential.clone() {
            self.stage_process(&mut process, &credential)?;
            process.forgetting = true;
            return Ok(true);
        }
        process.forgetting = true;
        Ok(false)
    }

    pub(super) fn observe_process_credential(
        &self,
        credential: Option<&DeviceCredential>,
    ) -> Result<(), NativeLoginError> {
        let mut process = self.process.lock().map_err(|_| storage_error())?;
        if process.forgetting
            && let Some(credential) = credential
        {
            self.stage_process(&mut process, credential)?;
        }
        process.credential = credential.cloned();
        Ok(())
    }

    pub(super) fn finish(&self) -> Result<(), NativeLoginError> {
        *self.process.lock().map_err(|_| storage_error())? = ProcessCredential::default();
        Ok(())
    }

    pub(super) fn stage(&self, credential: &DeviceCredential) -> Result<(), NativeLoginError> {
        self.publish(credential, credential.expose().as_bytes(), false)
            .map(|_| ())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn stage_rotation(&self, session: &DeviceSession) -> Result<(), NativeLoginError> {
        let credential = &session.device_credential;
        // Keep the family binding in the same vault item as the predecessor.
        let entry = format!("{} {}", credential.expose(), session.family_id);
        self.publish(credential, entry.as_bytes(), false)
            .map(|_| ())
    }

    fn stage_process(
        &self,
        process: &mut ProcessCredential,
        credential: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        if !self.publish(credential, credential.expose().as_bytes(), true)?
            && !process.pending.contains(credential)
        {
            process.pending.push(credential.clone());
        }
        Ok(())
    }

    fn publish(
        &self,
        credential: &DeviceCredential,
        bytes: &[u8],
        process_only: bool,
    ) -> Result<bool, NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(false);
        };
        let reference = credential_reference(credential.expose());
        let marker = folder.join(format!("{PREFIX}{reference}"));
        let _publication = crate::atomic_file::try_lock(&folder.join("revocations"))
            .map_err(|_| storage_error())?;
        let vault = (self.resolve)(&reference);
        if process_only {
            if !vault.write_process(bytes).map_err(|_| storage_error())? {
                return Ok(false);
            }
        } else {
            vault.write(bytes).map_err(|_| storage_error())?;
        }
        crate::atomic_file::replace(&marker, reference.as_bytes(), true)
            .map_err(|_| storage_error())?;
        sync_directory(folder)?;
        Ok(true)
    }

    pub(super) async fn replay(
        &self,
        client: &NativeLoginClient,
        deferred: &[DeviceCredential],
    ) -> Result<(), NativeLoginError> {
        let pending = self
            .process
            .lock()
            .map_err(|_| storage_error())?
            .pending
            .clone();
        for credential in pending {
            client
                .revoke_device(&credential, CancellationToken::new())
                .await?;
            self.process
                .lock()
                .map_err(|_| storage_error())?
                .pending
                .retain(|item| item != &credential);
        }
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        #[cfg(target_os = "linux")]
        self.retry_pending_clears();
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(storage_error()),
        };
        for entry in entries {
            let entry = entry.map_err(|_| storage_error())?;
            let name = entry.file_name();
            let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
                continue;
            };
            // The live attempt retries these under its recovery deadline. After a
            // restart the in-memory queue is empty and every marker is replayed.
            if deferred
                .iter()
                .any(|credential| credential_reference(credential.expose()) == reference)
            {
                continue;
            }
            self.replay_reference(
                client,
                #[cfg(not(target_os = "linux"))]
                &entry.path(),
                reference,
            )
            .await?;
        }
        Ok(())
    }

    async fn replay_reference(
        &self,
        client: &NativeLoginClient,
        #[cfg(not(target_os = "linux"))] marker: &Path,
        reference: &str,
    ) -> Result<(), NativeLoginError> {
        if reference.len() != 64 || !reference.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(storage_error());
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut readback = String::new();
            std::fs::File::open(marker)
                .and_then(|file| file.take(65).read_to_string(&mut readback))
                .map_err(|_| storage_error())?;
            if readback != reference {
                return Err(storage_error());
            }
        }
        let vault = (self.resolve)(reference);
        let bytes = vault
            .read()
            .map_err(|_| storage_error())?
            .ok_or_else(storage_error)?;
        let raw = std::str::from_utf8(&bytes).map_err(|_| storage_error())?;
        // Only the filename selects the vault item on Linux. Content from old or
        // edited markers carries no authority.
        #[cfg(target_os = "linux")]
        let (raw, family) = raw
            .split_once(' ')
            .map_or((raw, None), |(raw, family)| (raw, Some(family)));
        let credential = DeviceCredential::parse(raw)?;
        if credential_reference(credential.expose()) != reference {
            return Err(storage_error());
        }
        #[cfg(target_os = "linux")]
        if let Some(family) = family
            && self.has_remembered_successor(&credential, family)
        {
            self.cleanup_rotated_reference(reference.to_owned());
            return Ok(());
        }
        // The revoke route acknowledges already-absent families with the same success body.
        client
            .revoke_device(&credential, CancellationToken::new())
            .await?;
        self.discard(&credential)
    }

    #[cfg(target_os = "linux")]
    fn has_remembered_successor(&self, predecessor: &DeviceCredential, family: &str) -> bool {
        let Ok(Some(bytes)) = self.remembered.read() else {
            return false;
        };
        now()
            .and_then(|time| DeviceSession::from_vault(&bytes, time))
            .is_ok_and(|session| {
                session.family_id == family && session.device_credential != *predecessor
            })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn discard_after_rotation(&self, credential: &DeviceCredential) {
        self.cleanup_rotated_reference(credential_reference(credential.expose()));
    }

    #[cfg(target_os = "linux")]
    fn cleanup_rotated_reference(&self, reference: String) {
        if self.discard_reference(&reference, false).is_err() {
            // Platform has consumed the old credential. Retry only the local clear
            // because revoking its family would also invalidate the saved successor.
            self.pending_clears
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(reference);
        }
    }

    #[cfg(target_os = "linux")]
    fn retry_pending_clears(&self) {
        let mut pending = self
            .pending_clears
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.retain(|reference| self.discard_reference(reference, true).is_err());
    }

    pub(super) fn discard(&self, credential: &DeviceCredential) -> Result<(), NativeLoginError> {
        self.discard_reference(&credential_reference(credential.expose()), false)
    }

    fn discard_reference(
        &self,
        reference: &str,
        clear_only_unmarked: bool,
    ) -> Result<(), NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let marker = folder.join(format!("{PREFIX}{reference}"));
        let _publication =
            crate::atomic_file::lock(&folder.join("revocations")).map_err(|_| storage_error())?;
        let marked = marker.try_exists().map_err(|_| storage_error())?;
        // A surviving marker must go through the vault check on replay.
        if marked == clear_only_unmarked {
            return Ok(());
        }
        if marked {
            #[cfg(all(test, target_os = "linux"))]
            if let Some(path) = FAIL_MARKER_REMOVE.take() {
                if path == marker {
                    return Err(storage_error());
                }
                FAIL_MARKER_REMOVE.set(Some(path));
            }
            std::fs::remove_file(marker).map_err(|_| storage_error())?;
            sync_directory(folder)?;
        }
        (self.resolve)(reference)
            .clear()
            .map_err(|_| storage_error())
    }

    pub(super) fn has_folder(&self) -> bool {
        self.folder.is_some()
    }
}

pub(super) fn sync_directory(path: &Path) -> Result<(), NativeLoginError> {
    #[cfg(unix)]
    std::fs::File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| storage_error())?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn credential_reference(credential: &str) -> String {
    Sha256::digest(credential.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
