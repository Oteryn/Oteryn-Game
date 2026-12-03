use super::*;
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "linux"))]
use std::io::Read;
use std::{path::Path, sync::Mutex};

type ResolveVault = dyn Fn(&str) -> Arc<dyn vault::Vault> + Send + Sync;
const PREFIX: &str = "revoke-credential-";
#[cfg(target_os = "linux")]
const SIGN_OUT_SLOT: &str = "sign-out-";

#[derive(Default)]
struct ProcessCredential {
    credential: Option<DeviceCredential>,
    forgetting: bool,
    pending: Vec<DeviceCredential>,
    #[cfg(target_os = "linux")]
    deferred_rotation: Option<String>,
}

pub(super) struct Journal {
    folder: Option<PathBuf>,
    resolve: Arc<ResolveVault>,
    process: Mutex<ProcessCredential>,
    #[cfg(target_os = "linux")]
    remembered: Arc<dyn vault::Vault>,
    #[cfg(target_os = "linux")]
    retired_items: Mutex<Vec<String>>,
    #[cfg(target_os = "linux")]
    retired_retry: Arc<tokio::sync::Mutex<()>>,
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
            retired_items: Mutex::default(),
            #[cfg(target_os = "linux")]
            retired_retry: Arc::default(),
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
        #[cfg(target_os = "linux")]
        if credential.is_none() {
            process.deferred_rotation = None;
        }
        process.credential = credential.cloned();
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn defer_process_rotation(
        &self,
        predecessor: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        let mut process = self.process.lock().map_err(|_| storage_error())?;
        process.deferred_rotation = Some(credential_reference(predecessor.expose()));
        Ok(())
    }

    pub(super) fn finish(&self) -> Result<(), NativeLoginError> {
        *self.process.lock().map_err(|_| storage_error())? = ProcessCredential::default();
        Ok(())
    }

    #[cfg(any(not(target_os = "linux"), test))]
    pub(super) fn stage(&self, credential: &DeviceCredential) -> Result<(), NativeLoginError> {
        self.publish(credential, credential.expose().as_bytes(), false)
            .map(|_| ())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn stage_rotation(&self, session: &DeviceSession) -> Result<(), NativeLoginError> {
        let credential = &session.device_credential;
        // Keep the family binding in the same vault item as the predecessor.
        let entry = format!("{} {}", credential.expose(), session.family_id);
        if self.publish(credential, entry.as_bytes(), false)? {
            self.discard_family(&session.family_id, Some(credential));
        }
        Ok(())
    }

    /// Returns whether replay was handed off to the next recovery pass.
    #[cfg(target_os = "linux")]
    pub(super) fn stage_sign_out(
        &self,
        credentials: &[DeviceCredential],
    ) -> Result<bool, NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(false);
        };
        let (_publication, deferred) = sign_out_lock(folder)?;
        for credential in credentials {
            let reference = sign_out_reference(credential, deferred);
            self.publish_reference(folder, &reference, credential.expose().as_bytes(), false)?;
        }
        Ok(deferred)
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
        #[cfg(target_os = "linux")]
        let (_publication, reference) = if process_only {
            let (lock, deferred) = sign_out_lock(folder)?;
            (lock, sign_out_reference(credential, deferred))
        } else {
            (
                publication_lock(folder)?,
                credential_reference(credential.expose()),
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (_publication, reference) = (
            publication_lock(folder)?,
            credential_reference(credential.expose()),
        );
        self.publish_reference(folder, &reference, bytes, process_only)
    }

    fn publish_reference(
        &self,
        folder: &Path,
        reference: &str,
        bytes: &[u8],
        process_only: bool,
    ) -> Result<bool, NativeLoginError> {
        let marker = folder.join(format!("{PREFIX}{reference}"));
        let vault = (self.resolve)(reference);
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
        self: &Arc<Self>,
        client: &NativeLoginClient,
        deferred: &[DeviceCredential],
    ) -> Result<(), NativeLoginError> {
        self.replay_entries(
            client,
            deferred,
            #[cfg(target_os = "linux")]
            None,
        )
        .await
    }

    /// The caller has staged the active credential as an unconditional revocation.
    #[cfg(target_os = "linux")]
    pub(super) async fn replay_sign_out(
        self: &Arc<Self>,
        client: &NativeLoginClient,
        family: &str,
    ) -> Result<(), NativeLoginError> {
        self.replay_entries(client, &[], Some(family)).await?;
        self.discard_family(family, None);
        Ok(())
    }

    async fn replay_entries(
        self: &Arc<Self>,
        client: &NativeLoginClient,
        deferred: &[DeviceCredential],
        #[cfg(target_os = "linux")] ending_family: Option<&str>,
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
        self.retry_retired_items().await?;
        #[cfg(target_os = "linux")]
        let deferred_rotation = {
            let process = self.process.lock().map_err(|_| storage_error())?;
            if process.forgetting {
                None
            } else {
                process.deferred_rotation.clone()
            }
        };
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
            #[cfg(target_os = "linux")]
            if deferred_rotation.as_deref() == Some(reference) {
                continue;
            }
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
                #[cfg(target_os = "linux")]
                ending_family,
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
        #[cfg(target_os = "linux")] ending_family: Option<&str>,
    ) -> Result<(), NativeLoginError> {
        let digest = reference;
        #[cfg(target_os = "linux")]
        let digest = reference.strip_prefix(SIGN_OUT_SLOT).unwrap_or(digest);
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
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
        if credential_reference(credential.expose()) != digest {
            return Err(storage_error());
        }
        #[cfg(target_os = "linux")]
        if let Some(family) = family
            && (ending_family == Some(family) || self.has_remembered_successor(&credential, family))
        {
            // A readable successor does not establish durability. An explicit
            // sign-out also keeps this predecessor until its active revoke succeeds.
            return Ok(());
        }
        // The revoke route acknowledges already-absent families with the same success body.
        client
            .revoke_device(&credential, CancellationToken::new())
            .await?;
        self.discard_reference(reference, false)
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
    pub(super) fn discard_family(&self, family: &str, keep: Option<&DeviceCredential>) {
        let Some(entries) = self
            .folder
            .as_ref()
            .and_then(|folder| std::fs::read_dir(folder).ok())
        else {
            return;
        };
        let keep = keep.map(|credential| credential_reference(credential.expose()));
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
                continue;
            };
            if keep.as_deref() == Some(reference) {
                continue;
            }
            let Ok(Some(bytes)) = (self.resolve)(reference).read() else {
                continue;
            };
            let Ok(raw) = std::str::from_utf8(&bytes) else {
                continue;
            };
            if let Some((credential, stored_family)) = raw.split_once(' ')
                && stored_family == family
                && credential_reference(credential) == reference
                && self.discard_reference(reference, false).is_err()
            {
                self.retired_items
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(reference.to_owned());
            }
        }
    }

    #[cfg(target_os = "linux")]
    async fn retry_retired_items(self: &Arc<Self>) -> Result<(), NativeLoginError> {
        // A timed-out replay can leave one clear running. Wait asynchronously
        // for that worker before starting another retry of the same queue.
        let retry = self.retired_retry.clone().lock_owned().await;
        if self
            .retired_items
            .lock()
            .map_err(|_| storage_error())?
            .is_empty()
        {
            return Ok(());
        }
        let (replay, _keep_alive) = tokio::sync::oneshot::channel::<()>();
        let journal = self.clone();
        tokio::task::spawn_blocking(move || {
            let _retry = retry;
            let mut pending = std::mem::take(
                &mut *journal
                    .retired_items
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            // A synchronous clear can finish after the caller's deadline.
            // Leave failed and unattempted clears queued for the next pass.
            pending.retain(|reference| {
                replay.is_closed() || journal.discard_reference(reference, true).is_err()
            });
            journal
                .retired_items
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(pending);
        })
        .await
        .map_err(|_| storage_error())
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
        let lock_name = "revocations";
        #[cfg(target_os = "linux")]
        let lock_name = if reference.starts_with(SIGN_OUT_SLOT) {
            "revocations-sign-out"
        } else {
            lock_name
        };
        let _publication =
            crate::atomic_file::lock(&folder.join(lock_name)).map_err(|_| storage_error())?;
        let marked = marker.try_exists().map_err(|_| storage_error())?;
        // A surviving marker must go through the vault check on replay.
        if marked == clear_only_unmarked {
            return Ok(());
        }
        if marked {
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

fn publication_lock(folder: &Path) -> Result<std::fs::File, NativeLoginError> {
    crate::atomic_file::try_lock(&folder.join("revocations")).map_err(|_| storage_error())
}

#[cfg(target_os = "linux")]
fn sign_out_lock(folder: &Path) -> Result<(std::fs::File, bool), NativeLoginError> {
    match crate::atomic_file::try_lock(&folder.join("revocations")) {
        Ok(lock) => Ok((lock, false)),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
            // A retired-item clear can outlive begin's deadline. Publish in
            // a separate keyring slot so that clear cannot erase this intent.
            let lock = crate::atomic_file::try_lock(&folder.join("revocations-sign-out"))
                .map_err(|_| storage_error())?;
            Ok((lock, true))
        }
        Err(_) => Err(storage_error()),
    }
}

#[cfg(target_os = "linux")]
fn sign_out_reference(credential: &DeviceCredential, deferred: bool) -> String {
    let digest = credential_reference(credential.expose());
    if deferred {
        format!("{SIGN_OUT_SLOT}{digest}")
    } else {
        digest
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
