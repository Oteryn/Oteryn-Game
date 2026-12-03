use super::*;
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "linux"))]
use std::io::Read;
use std::{path::Path, sync::Mutex};

type ResolveVault = dyn Fn(&str) -> Arc<dyn vault::Vault> + Send + Sync;
const PREFIX: &str = "revoke-credential-";
#[cfg(target_os = "linux")]
mod sign_out;
#[cfg(target_os = "linux")]
use sign_out::{current_slot, marker_digest, publication_lock};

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
        for credential in credentials {
            self.publish_sign_out(folder, credential, false)?;
        }
        // Replay can wait for old clears. Sign-out only needs the durable
        // intent and the remembered-vault clear before returning locally.
        let pending_clear = self.retired_retry.try_lock().is_err();
        let lock_busy = match crate::atomic_file::try_lock(&folder.join("revocations")) {
            Ok(_) => false,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
            Err(_) => return Err(storage_error()),
        };
        Ok(pending_clear || lock_busy)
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
        if process_only {
            return self.publish_sign_out(folder, credential, true);
        }
        let _publication = publication_lock(folder)?;
        let reference = credential_reference(credential.expose());
        #[cfg(target_os = "linux")]
        {
            (self.resolve)(&reference)
                .write(bytes)
                .map_err(|_| storage_error())?;
            self.publish_rotation_marker(folder, &reference)
        }
        #[cfg(not(target_os = "linux"))]
        self.publish_reference(folder, &reference, bytes, process_only)
    }

    #[cfg(not(target_os = "linux"))]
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
        #[cfg(target_os = "linux")]
        let mut seen = std::collections::HashSet::new();
        for credential in pending {
            self.revoke_queued(client, &credential).await?;
            self.process
                .lock()
                .map_err(|_| storage_error())?
                .pending
                .retain(|item| item != &credential);
            #[cfg(target_os = "linux")]
            {
                let digest = credential_reference(credential.expose());
                seen.insert(digest);
            }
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
            if deferred_rotation.as_deref() == Some(reference)
                && !sign_out::has_unconditional_pointer(folder, reference)?
            {
                continue;
            }
            // The live attempt retries these under its recovery deadline. After a
            // restart the in-memory queue is empty and every marker is replayed.
            let digest = reference;
            #[cfg(target_os = "linux")]
            let digest = marker_digest(digest);
            if deferred
                .iter()
                .any(|credential| credential_reference(credential.expose()) == digest)
            {
                continue;
            }
            #[cfg(target_os = "linux")]
            if !seen.insert(digest.to_owned()) {
                continue;
            }
            self.replay_reference(
                client,
                #[cfg(target_os = "linux")]
                folder,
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
        #[cfg(target_os = "linux")] folder: &Path,
        #[cfg(not(target_os = "linux"))] marker: &Path,
        reference: &str,
        #[cfg(target_os = "linux")] ending_family: Option<&str>,
    ) -> Result<(), NativeLoginError> {
        let digest = reference;
        #[cfg(target_os = "linux")]
        let digest = marker_digest(digest);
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
        #[cfg(target_os = "linux")]
        let Some(slot) = self.migrate_legacy(folder, digest)? else {
            return Ok(());
        };
        #[cfg(target_os = "linux")]
        let reference = slot.as_str();
        let vault = (self.resolve)(reference);
        let bytes = vault
            .read()
            .map_err(|_| storage_error())?
            .ok_or_else(storage_error)?;
        let raw = std::str::from_utf8(&bytes).map_err(|_| storage_error())?;
        // The credential must bind to the filename digest regardless of the
        // selected keyring item.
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
        #[cfg(target_os = "linux")]
        if family.is_none() {
            self.clear_matching_remembered(&credential)?;
        }
        self.revoke_and_acknowledge(client, &credential).await?;
        #[cfg(not(target_os = "linux"))]
        self.discard_reference(reference, false)?;
        Ok(())
    }

    /// Send a journaled credential, including entries from the live attempt's queue.
    pub(super) async fn revoke_queued(
        &self,
        client: &NativeLoginClient,
        credential: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        #[cfg(target_os = "linux")]
        if let Some(folder) = &self.folder
            && self
                .migrate_legacy(folder, &credential_reference(credential.expose()))?
                .is_some()
        {
            self.clear_matching_remembered(credential)?;
        }
        self.revoke_and_acknowledge(client, credential).await
    }

    async fn revoke_and_acknowledge(
        &self,
        client: &NativeLoginClient,
        credential: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        client
            .revoke_device(credential, CancellationToken::new())
            .await?;
        #[cfg(target_os = "linux")]
        self.acknowledge_slots(&credential_reference(credential.expose()))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn clear_matching_remembered(
        &self,
        credential: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        if self
            .remembered
            .read()
            .map_err(|_| storage_error())?
            .is_some_and(|bytes| {
                bytes.len() <= 1024
                    && serde_json::from_slice::<DeviceSession>(&bytes)
                        .is_ok_and(|session| session.device_credential == *credential)
            })
        {
            self.remembered.clear().map_err(|_| storage_error())?;
        }
        Ok(())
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
        let Some(folder) = &self.folder else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        let keep = keep.map(|credential| credential_reference(credential.expose()));
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
                continue;
            };
            if keep.as_deref() == Some(reference)
                || marker_digest(reference) != reference
                || current_slot(folder, reference).ok().flatten().as_deref() != Some(reference)
            {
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
                self.queue_retired(reference);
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

    #[cfg(not(target_os = "linux"))]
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
        #[cfg(target_os = "linux")]
        return self.retire_reference(folder, reference, clear_only_unmarked);
        #[cfg(not(target_os = "linux"))]
        {
            let marker = folder.join(format!("{PREFIX}{reference}"));
            let _publication = crate::atomic_file::lock(&folder.join("revocations"))
                .map_err(|_| storage_error())?;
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
    }

    pub(super) fn has_folder(&self) -> bool {
        self.folder.is_some()
    }
}

#[cfg(not(target_os = "linux"))]
fn publication_lock(folder: &Path) -> Result<std::fs::File, NativeLoginError> {
    crate::atomic_file::try_lock(&folder.join("revocations")).map_err(|_| storage_error())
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
