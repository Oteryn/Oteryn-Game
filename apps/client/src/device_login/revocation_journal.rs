use super::*;
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "linux"))]
use std::io::Read;
use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

type ResolveVault = dyn Fn(&str) -> Arc<dyn vault::Vault> + Send + Sync;
const PREFIX: &str = "revoke-credential-";
const RETIRED_PREFIX: &str = "retired-revocation-";
mod lock;
use lock::publication_lock;
pub(super) mod reference;
use reference::{KEY_REFERENCE, VERSION, legacy_reference, valid_reference};
#[cfg(target_os = "linux")]
mod sign_out;
#[cfg(target_os = "linux")]
use sign_out::{current_slot, marker_digest};

#[derive(Default)]
struct ProcessCredential {
    credential: Option<DeviceCredential>,
    forgetting: bool,
    pending: Vec<DeviceCredential>,
    #[cfg(target_os = "linux")]
    deferred_rotation: Option<DeviceCredential>,
}

pub(super) struct Journal {
    folder: Option<PathBuf>,
    resolve: Arc<ResolveVault>,
    marker_key: OnceLock<[u8; 64]>,
    process: Mutex<ProcessCredential>,
    #[cfg(target_os = "linux")]
    remembered: Arc<dyn vault::Vault>,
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
                let target = format!("Oteryn/NativeRevoke/{namespace}/{reference}");
                if reference == KEY_REFERENCE {
                    vault::revocation_key(target)
                } else {
                    vault::revocations(target)
                }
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
            marker_key: OnceLock::new(),
            process: Mutex::default(),
            #[cfg(target_os = "linux")]
            remembered: Arc::new(vault::Unavailable),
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
        process.deferred_rotation = Some(predecessor.clone());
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

    #[cfg(target_os = "linux")]
    pub(super) fn stage_sign_out(
        &self,
        credentials: &[DeviceCredential],
        ending_session: Option<&DeviceSession>,
    ) -> Result<(), NativeLoginError> {
        if let Some(folder) = &self.folder {
            for credential in credentials {
                let family = ending_session
                    .filter(|session| &session.device_credential == credential)
                    .map(|session| session.family_id.as_str());
                self.publish_sign_out(folder, credential, family, false)?;
            }
            // Once staged, the same credential has one replay owner.
            self.process
                .lock()
                .map_err(|_| storage_error())?
                .pending
                .retain(|credential| !credentials.contains(credential));
        }
        Ok(())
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
        if process_only && !(self.resolve)(KEY_REFERENCE).process_write_available() {
            return Ok(false);
        }
        #[cfg(target_os = "linux")]
        if process_only {
            return self.publish_sign_out(folder, credential, None, true);
        }
        let _publication = publication_lock(folder).map_err(|_| storage_error())?;
        let reference = self.keyed_reference(folder, credential.expose())?;
        #[cfg(target_os = "linux")]
        {
            // The publication lock also protects fixed-slot cleanup while we write.
            queue_retired(folder, &reference)?;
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
        queue_retired(folder, reference)?;
        let vault = (self.resolve)(reference);
        if process_only {
            if !vault.write_process(bytes).map_err(|_| storage_error())? {
                return Ok(false);
            }
        } else {
            vault.write(bytes).map_err(|_| storage_error())?;
        }
        crate::atomic_file::publish_durable(&marker, reference.as_bytes())
            .map_err(|_| storage_error())?;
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
            false,
        )
        .await
        .map(|_| ())
    }

    /// Drain revocations before attempting bounded, best-effort retired-item cleanup.
    #[cfg(target_os = "linux")]
    pub(super) async fn replay_sign_out(
        self: &Arc<Self>,
        client: &NativeLoginClient,
    ) -> Result<SignOutOutcome, NativeLoginError> {
        let replay = self.replay_entries(client, &[], true).await?;
        let cleanup = self.finish_retired_cleanup().await;
        Ok(if cleanup == SignOutOutcome::Complete {
            replay
        } else {
            cleanup
        })
    }

    async fn replay_entries(
        self: &Arc<Self>,
        client: &NativeLoginClient,
        deferred: &[DeviceCredential],
        #[cfg(target_os = "linux")] signing_out: bool,
    ) -> Result<SignOutOutcome, NativeLoginError> {
        let pending = self
            .process
            .lock()
            .map_err(|_| storage_error())?
            .pending
            .clone();
        for credential in pending {
            self.revoke_queued_entry(
                client,
                &credential,
                #[cfg(target_os = "linux")]
                !signing_out,
            )
            .await?;
            self.process
                .lock()
                .map_err(|_| storage_error())?
                .pending
                .retain(|item| item != &credential);
        }
        let Some(folder) = &self.folder else {
            return Ok(SignOutOutcome::Complete);
        };
        #[cfg(target_os = "linux")]
        if !signing_out {
            self.retry_retired_items().await?;
        }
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
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SignOutOutcome::Complete);
            }
            Err(_) => return Err(storage_error()),
        };
        let mut references = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| storage_error())?;
            let name = entry.file_name();
            #[cfg(not(target_os = "linux"))]
            if let Some(reference) = name
                .to_str()
                .and_then(|name| name.strip_prefix(RETIRED_PREFIX))
                && valid_reference(reference)
                && let Ok(_publication) = publication_lock(folder)
                && entry.path().is_file()
            {
                let active = folder.join(format!("{PREFIX}{reference}"));
                if active.try_exists().map_err(|_| storage_error())? {
                    std::fs::remove_file(entry.path()).map_err(|_| storage_error())?;
                    sync_directory(folder)?;
                } else {
                    self.clear_retired_item(&entry.path(), reference);
                }
            }
            if let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) {
                #[cfg(target_os = "linux")]
                let reference = marker_digest(reference);
                references.push(reference.to_owned());
            }
        }
        #[cfg(target_os = "linux")]
        {
            // The V2 pointer owns migration and replay until it is retired.
            references.sort_unstable();
            references.dedup();
            // V2 owns its migration. After that, explicit sign-outs can
            // retire predecessors even when their markers sort later or earlier.
            references.sort_by_cached_key(|digest| {
                if !digest.starts_with(VERSION) {
                    0
                } else if current_slot(folder, digest)
                    .is_ok_and(|slot| slot.is_some_and(|slot| slot != *digest))
                {
                    1
                } else {
                    2
                }
            });
        }
        #[cfg(not(target_os = "linux"))]
        references.sort_by_key(|reference| reference.starts_with(VERSION));
        let mut outcome = SignOutOutcome::Complete;
        for digest in references {
            let digest = digest.as_str();
            #[cfg(target_os = "linux")]
            if let Some(credential) = &deferred_rotation
                && self.matches_reference(folder, credential.expose(), digest)?
                && !sign_out::has_unconditional_pointer(folder, digest)?
            {
                continue;
            }
            let mut skip = false;
            for credential in deferred {
                if self.matches_reference(folder, credential.expose(), digest)? {
                    skip = true;
                    break;
                }
            }
            if skip {
                continue;
            }
            let replay = self
                .replay_reference(
                    client,
                    folder,
                    digest,
                    #[cfg(target_os = "linux")]
                    signing_out,
                )
                .await?;
            if replay != SignOutOutcome::Complete {
                outcome = replay;
            }
            #[cfg(target_os = "linux")]
            if replay == SignOutOutcome::DurableReplayDeferred
                && self.family_revoke_acknowledged(folder, digest, None)?
            {
                // The family scan could not identify all covered predecessors.
                // Leave the remaining markers for the next cleanup pass.
                return Ok(replay);
            }
        }
        Ok(outcome)
    }

    async fn replay_reference(
        self: &Arc<Self>,
        client: &NativeLoginClient,
        folder: &Path,
        digest: &str,
        #[cfg(target_os = "linux")] signing_out: bool,
    ) -> Result<SignOutOutcome, NativeLoginError> {
        let mut current = digest.to_owned();
        loop {
            let Some((slot, bytes)) = self.read_entry(
                folder,
                &current,
                #[cfg(target_os = "linux")]
                !signing_out,
            )?
            else {
                return Ok(SignOutOutcome::Complete);
            };
            let raw = std::str::from_utf8(&bytes).map_err(|_| storage_error())?;
            #[cfg(target_os = "linux")]
            let (raw, family) = raw
                .split_once(' ')
                .map_or((raw, None), |(raw, family)| (raw, Some(family)));
            let credential = DeviceCredential::parse(raw)?;
            if !self.matches_reference(folder, credential.expose(), &current)? {
                return Err(storage_error());
            }
            if !current.starts_with(VERSION) {
                let keyed = self.keyed_reference(folder, credential.expose())?;
                #[cfg(target_os = "linux")]
                {
                    {
                        let _publication = match publication_lock(folder) {
                            Ok(lock) => lock,
                            Err(error)
                                if signing_out
                                    && error.kind() == std::io::ErrorKind::WouldBlock =>
                            {
                                return Ok(SignOutOutcome::DurableReplayDeferred);
                            }
                            Err(_) => return Err(storage_error()),
                        };
                        if !self.migrate_v2(folder, &current, &slot, &keyed, &bytes)? {
                            return Ok(SignOutOutcome::Complete);
                        }
                    }
                    if !signing_out {
                        self.retry_retired_items().await?;
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _publication = publication_lock(folder).map_err(|_| storage_error())?;
                    let old = folder.join(format!("{PREFIX}{slot}"));
                    if old.try_exists().map_err(|_| storage_error())? {
                        self.publish_reference(folder, &keyed, &bytes, false)?;
                        // Preserve the old pointer as a cleanup record before touching its vault item.
                        let retired = folder.join(format!("{RETIRED_PREFIX}{slot}"));
                        crate::atomic_file::durable_rename(&old, &retired)
                            .map_err(|_| storage_error())?;
                        self.clear_retired_item(&retired, &slot);
                    }
                }
                current = keyed;
                continue;
            }
            #[cfg(target_os = "linux")]
            if sign_out::has_pointer(folder, &legacy_reference(credential.expose()))? {
                // An interrupted migration can leave both pointers. If V2
                // could not retire, V3 must not acknowledge this credential.
                return Ok(SignOutOutcome::DurableReplayDeferred);
            }
            #[cfg(target_os = "linux")]
            let signing_out_family = family.filter(|_| slot != current);
            #[cfg(target_os = "linux")]
            if let Some(family) = family
                && slot == current
                && self.has_remembered_successor(&credential, family)
            {
                // Keep the predecessor until recovery or sign-out has established
                // that its successor was durably stored or revoked.
                return Ok(SignOutOutcome::Complete);
            }
            #[cfg(target_os = "linux")]
            let acknowledged = signing_out_family.is_some()
                && self.family_revoke_acknowledged(folder, &current, Some(&slot))?;
            #[cfg(not(target_os = "linux"))]
            let acknowledged = false;
            if !acknowledged {
                #[cfg(target_os = "linux")]
                if family.is_none() || signing_out_family.is_some() {
                    self.clear_matching_remembered(&credential)?;
                }
                client
                    .revoke_device(&credential, CancellationToken::new())
                    .await?;
            }
            #[cfg(target_os = "linux")]
            {
                if let Some(family) = signing_out_family
                    && !self.finish_family_revoke(folder, &current, &slot, family, acknowledged)?
                {
                    return Ok(SignOutOutcome::DurableReplayDeferred);
                }
                self.acknowledge_slots(&current, !signing_out)?;
            }
            #[cfg(not(target_os = "linux"))]
            self.discard_reference(&current, false)?;
            return Ok(SignOutOutcome::Complete);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn clear_retired_item(&self, record: &Path, reference: &str) {
        if (self.resolve)(reference).clear().is_ok() {
            let _ = std::fs::remove_file(record);
        }
    }

    fn read_entry(
        &self,
        folder: &Path,
        digest: &str,
        #[cfg(target_os = "linux")] clean_retired: bool,
    ) -> Result<Option<(String, Vec<u8>)>, NativeLoginError> {
        if !valid_reference(digest) {
            return Err(storage_error());
        }
        #[cfg(not(target_os = "linux"))]
        let slot = {
            let marker = folder.join(format!("{PREFIX}{digest}"));
            let file = match std::fs::File::open(marker) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(storage_error()),
            };
            let mut readback = String::new();
            file.take(68)
                .read_to_string(&mut readback)
                .map_err(|_| storage_error())?;
            if readback != digest {
                return Err(storage_error());
            }
            readback
        };
        #[cfg(target_os = "linux")]
        let Some(slot) = self.migrate_legacy(folder, digest, clean_retired)? else {
            return Ok(None);
        };
        let bytes = (self.resolve)(&slot)
            .read()
            .map_err(|_| storage_error())?
            .ok_or_else(storage_error)?;
        Ok(Some((slot, bytes)))
    }

    /// Send a journaled credential, including entries from the live attempt's queue.
    pub(super) async fn revoke_queued(
        &self,
        client: &NativeLoginClient,
        credential: &DeviceCredential,
    ) -> Result<(), NativeLoginError> {
        self.revoke_queued_entry(
            client,
            credential,
            #[cfg(target_os = "linux")]
            true,
        )
        .await
    }

    async fn revoke_queued_entry(
        &self,
        client: &NativeLoginClient,
        credential: &DeviceCredential,
        #[cfg(target_os = "linux")] clean_retired: bool,
    ) -> Result<(), NativeLoginError> {
        #[cfg(target_os = "linux")]
        let mut marked = Vec::new();
        #[cfg(target_os = "linux")]
        if let Some(folder) = &self.folder {
            let legacy = legacy_reference(credential.expose());
            if self
                .migrate_legacy(folder, &legacy, clean_retired)?
                .is_some()
            {
                marked.push(legacy);
            }
            if let Some(key) = self.marker_key.get() {
                let current = reference::keyed_reference(key, credential.expose());
                if current_slot(folder, &current)?.is_some() {
                    marked.push(current);
                }
            }
            if !marked.is_empty() {
                self.clear_matching_remembered(credential)?;
            }
        }
        client
            .revoke_device(credential, CancellationToken::new())
            .await?;
        #[cfg(target_os = "linux")]
        {
            for reference in marked {
                self.acknowledge_slots(&reference, clean_retired)?;
            }
        }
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
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
                continue;
            };
            if marker_digest(reference) != reference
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
                && keep.is_none_or(|keep| keep.expose() != credential)
                && self.matches_reference(folder, credential, reference) == Ok(true)
            {
                let _ = self.discard_reference(reference, false);
            }
        }
    }

    #[cfg(target_os = "linux")]
    async fn retry_retired_items(self: &Arc<Self>) -> Result<(), NativeLoginError> {
        // A timed-out replay can leave one clear running. Wait asynchronously
        // for that worker before starting another retry of the same queue.
        let retry = self.retired_retry.clone().lock_owned().await;
        self.run_retired_worker(retry).await.map(|_| ())
    }

    #[cfg(target_os = "linux")]
    async fn run_retired_worker(
        self: &Arc<Self>,
        retry: tokio::sync::OwnedMutexGuard<()>,
    ) -> Result<bool, NativeLoginError> {
        let (replay, _keep_alive) = tokio::sync::oneshot::channel::<()>();
        let journal = self.clone();
        tokio::task::spawn_blocking(move || {
            let _retry = retry;
            journal.replay_retired(&replay)
        })
        .await
        .map_err(|_| storage_error())?
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn discard(&self, credential: &DeviceCredential) -> Result<(), NativeLoginError> {
        if let Some(folder) = &self.folder {
            self.discard_reference(&self.keyed_reference(folder, credential.expose())?, false)?;
            self.discard_reference(&legacy_reference(credential.expose()), false)?;
        }
        Ok(())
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
            let retired = folder.join(format!("{RETIRED_PREFIX}{reference}"));
            if marked {
                crate::atomic_file::durable_rename(&marker, &retired)
                    .map_err(|_| storage_error())?;
            }
            (self.resolve)(reference)
                .clear()
                .map_err(|_| storage_error())?;
            if retired.try_exists().map_err(|_| storage_error())? {
                std::fs::remove_file(retired).map_err(|_| storage_error())?;
                sync_directory(folder)?;
            }
            Ok(())
        }
    }

    pub(super) fn has_folder(&self) -> bool {
        self.folder.is_some()
    }
}

fn queue_retired(folder: &Path, reference: &str) -> Result<(), NativeLoginError> {
    crate::atomic_file::publish_durable(
        &folder.join(format!("{RETIRED_PREFIX}{reference}")),
        b"delete\n",
    )
    .map_err(|_| storage_error())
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
