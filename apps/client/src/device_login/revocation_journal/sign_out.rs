use super::{lock::JournalLock, *};
use std::io::Read;

const LEGACY_PREFIX: &str = "sign-out-";
const RETIRED_LOCK_TIMEOUT: Duration = Duration::from_secs(1);
const INTENT_LOCK: &str = "revocation-intents";

impl Journal {
    pub(super) async fn finish_retired_cleanup(self: &Arc<Self>) -> SignOutOutcome {
        let Some(folder) = &self.folder else {
            return SignOutOutcome::Complete;
        };
        let Ok(retry) = self.retired_retry.clone().try_lock_owned() else {
            return SignOutOutcome::DurableReplayDeferred;
        };
        if publication_lock(folder).is_err() {
            return SignOutOutcome::DurableReplayDeferred;
        }
        match tokio::time::timeout(RETIRED_LOCK_TIMEOUT, self.run_retired_worker(retry)).await {
            Ok(Ok(true)) => SignOutOutcome::Complete,
            _ => SignOutOutcome::DurableReplayDeferred,
        }
    }

    pub(super) fn publish_sign_out(
        &self,
        folder: &Path,
        credential: &DeviceCredential,
        family: Option<&str>,
        process_only: bool,
    ) -> Result<bool, NativeLoginError> {
        let digest = self.keyed_reference(folder, credential.expose())?;
        let old_digest = legacy_reference(credential.expose());
        let raw = credential.expose();
        let entry = family.map(|family| format!("{raw} {family}"));
        let bytes = entry.as_deref().unwrap_or(raw).as_bytes();
        let previous = current_slot(folder, &digest)?;
        // A healthy canonical intent can be reused. If readback fails, the
        // caller already has the credential needed to repair it durably.
        if let Some(slot) = previous.as_deref().filter(|slot| *slot != digest)
            && (self.resolve)(slot).read().is_ok_and(|value| {
                value.as_deref().is_some_and(|stored| {
                    stored == bytes
                        || (family.is_none()
                            && nonce_slot(&digest, slot)
                            && stored
                                .strip_prefix(bytes)
                                .is_some_and(|rest| rest.starts_with(b" ")))
                })
            })
        {
            let Some(_intent) = publication_intent_lock(folder, process_only)? else {
                return Ok(false);
            };
            if current_slot(folder, &digest)?.as_deref() == Some(slot) {
                retire_old_markers(folder, &old_digest)?;
                sync_directory(folder)?;
                return Ok(true);
            }
        }

        // A retired clear may still target the old keyring item for this same
        // digest. A fresh item can be written independently of that clear.
        let Some(_intent) = publication_intent_lock(folder, process_only)? else {
            return Ok(false);
        };
        let slot = new_slot(&digest)?;
        // Hold the intent lock from reservation through publication so the
        // cleanup worker cannot clear a nonce slot while it is being written.
        queue_retired(folder, &slot)?;
        let vault = (self.resolve)(&slot);
        if process_only {
            if !vault.write_process(bytes).map_err(|_| storage_error())? {
                let retired = folder.join(format!("{RETIRED_PREFIX}{slot}"));
                remove_retirement(folder, &retired)?;
                return Ok(false);
            }
        } else {
            vault.write(bytes).map_err(|_| storage_error())?;
        }
        if let Some(replaced) = current_slot(folder, &digest)? {
            queue_retired(folder, &replaced)?;
        }
        crate::atomic_file::publish_durable(&marker(folder, &digest), slot.as_bytes())
            .map_err(|_| storage_error())?;
        retire_old_markers(folder, &old_digest)?;
        Ok(true)
    }

    pub(super) fn migrate_legacy(
        &self,
        folder: &Path,
        digest: &str,
        clean_retired: bool,
    ) -> Result<Option<String>, NativeLoginError> {
        let legacy = legacy_slot(digest);
        if !marker(folder, &legacy)
            .try_exists()
            .map_err(|_| storage_error())?
        {
            return current_slot(folder, digest);
        }
        // The read is outside the intent lock. A failed read leaves both old
        // records intact, so recovery can retry or repair from a known credential.
        let previous = current_slot(folder, digest)?;
        let prefer_legacy = previous.as_deref().is_none_or(|slot| slot == digest);
        if prefer_legacy {
            let stored = (self.resolve)(&legacy)
                .read()
                .map_err(|_| storage_error())?
                .ok_or_else(storage_error)?;
            let raw = std::str::from_utf8(&stored).map_err(|_| storage_error())?;
            let credential = DeviceCredential::parse(raw)?;
            if legacy_reference(credential.expose()) != digest {
                return Err(storage_error());
            }
        }
        let (slot, retired) = {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let current = current_slot(folder, digest)?;
            if let Some(slot) = current.as_ref().filter(|slot| *slot != digest) {
                let retired = remove_legacy_marker(folder, digest, *slot == legacy)?;
                (slot.clone(), (None, retired))
            } else if prefer_legacy
                && marker(folder, &legacy)
                    .try_exists()
                    .map_err(|_| storage_error())?
            {
                // Publish the canonical pointer to the existing secret before
                // retiring its legacy name. Either side of a crash is readable.
                if let Some(old) = current.as_deref() {
                    queue_retired(folder, old)?;
                }
                crate::atomic_file::publish_durable(&marker(folder, digest), legacy.as_bytes())
                    .map_err(|_| storage_error())?;
                remove_legacy_marker(folder, digest, true)?;
                (legacy, (current, None))
            } else {
                return Ok(current);
            }
        };
        if clean_retired {
            self.retire_slots(folder, retired);
        }
        Ok(Some(slot))
    }

    // The caller holds the publication lock.
    pub(super) fn migrate_v2(
        &self,
        folder: &Path,
        old_digest: &str,
        old_slot: &str,
        digest: &str,
        bytes: &[u8],
    ) -> Result<bool, NativeLoginError> {
        let _intent = lock_intents(folder).map_err(|_| storage_error())?;
        if current_slot(folder, old_digest)?.as_deref() != Some(old_slot) {
            return Ok(false);
        }
        let current = current_slot(folder, digest)?;
        // An unconditional revoke takes precedence over a rotation predecessor.
        if current.is_none() || (current.as_deref() == Some(digest) && old_slot != old_digest) {
            let slot = if old_slot == old_digest {
                digest.to_owned()
            } else {
                new_slot(digest)?
            };
            queue_retired(folder, &slot)?;
            (self.resolve)(&slot)
                .write(bytes)
                .map_err(|_| storage_error())?;
            if let Some(old) = current {
                queue_retired(folder, &old)?;
            }
            crate::atomic_file::publish_durable(&marker(folder, digest), slot.as_bytes())
                .map_err(|_| storage_error())?;
        }
        retire_old_markers(folder, old_digest)?;
        Ok(true)
    }

    fn family_predecessors(
        &self,
        folder: &Path,
        family: &str,
    ) -> Result<Vec<String>, NativeLoginError> {
        let mut references = Vec::new();
        for entry in std::fs::read_dir(folder).map_err(|_| storage_error())? {
            let name = entry.map_err(|_| storage_error())?.file_name();
            let Some(reference) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
                continue;
            };
            if !valid_reference(reference)
                || current_slot(folder, reference)?.as_deref() != Some(reference)
            {
                continue;
            }
            let bytes = (self.resolve)(reference)
                .read()
                .map_err(|_| storage_error())?
                .ok_or_else(storage_error)?;
            let raw = std::str::from_utf8(&bytes).map_err(|_| storage_error())?;
            if let Some((credential, stored_family)) = raw.split_once(' ')
                && stored_family == family
                && self.matches_reference(folder, credential, reference)?
            {
                references.push(reference.to_owned());
            }
        }
        Ok(references)
    }

    pub(super) fn finish_family_revoke(
        &self,
        folder: &Path,
        digest: &str,
        slot: &str,
        family: &str,
        acknowledged: bool,
    ) -> Result<bool, NativeLoginError> {
        if !acknowledged {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            if current_slot(folder, digest)?.as_deref() != Some(slot) {
                return Ok(false);
            }
            // Keep the active pointer and its family binding until all
            // predecessors are retired. Replay can then retry only cleanup.
            crate::atomic_file::publish_durable(
                &marker(folder, digest),
                format!("{slot}\n{}", self.keyed_reference(folder, slot)?).as_bytes(),
            )
            .map_err(|_| storage_error())?;
        }
        let Ok(predecessors) = self.family_predecessors(folder, family) else {
            return Ok(false);
        };
        Ok(self.acknowledge_family(folder, &predecessors).is_ok())
    }

    pub(super) fn family_revoke_acknowledged(
        &self,
        folder: &Path,
        digest: &str,
        expected_slot: Option<&str>,
    ) -> Result<bool, NativeLoginError> {
        let Some((slot, Some(ack))) = slot_state(folder, digest)? else {
            return Ok(false);
        };
        // A marker edit alone cannot attest that the platform revoked this slot.
        Ok(expected_slot.is_none_or(|expected| expected == slot)
            && ack == self.keyed_reference(folder, &slot)?)
    }

    fn acknowledge_family(
        &self,
        folder: &Path,
        references: &[String],
    ) -> Result<(), NativeLoginError> {
        if references.is_empty() {
            return Ok(());
        }
        let _intent = lock_intents(folder).map_err(|_| storage_error())?;
        for reference in references {
            if current_slot(folder, reference)?.as_deref() == Some(reference.as_str()) {
                // Deleting a fixed slot needs the rotation lock. Change the
                // pointer into a cleanup record atomically under the intent lock.
                let retired = folder.join(format!("{RETIRED_PREFIX}{reference}"));
                crate::atomic_file::durable_rename(&marker(folder, reference), &retired)
                    .map_err(|_| storage_error())?;
                remove_legacy_marker(folder, reference, false)?;
            }
        }
        Ok(())
    }

    pub(super) fn acknowledge_slots(
        &self,
        digest: &str,
        clean_retired: bool,
    ) -> Result<(), NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let retired = {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let current = current_slot(folder, digest)?;
            if let Some(slot) = current.as_deref() {
                queue_retired(folder, slot)?;
                std::fs::remove_file(marker(folder, digest)).map_err(|_| storage_error())?;
                sync_directory(folder)?;
            }
            // Replay migrates aliases before requesting a remote acknowledgment.
            current
        };
        if clean_retired {
            self.retire_slots(folder, (retired, None));
        }
        Ok(())
    }

    pub(super) fn publish_rotation_marker(
        &self,
        folder: &Path,
        digest: &str,
    ) -> Result<bool, NativeLoginError> {
        let _intent = lock_intents(folder).map_err(|_| storage_error())?;
        if current_slot(folder, digest)?.is_some_and(|slot| slot != digest) {
            // A concurrent explicit sign-out already owns this digest.
            // The fixed slot's reservation remains available for cleanup.
            return Ok(false);
        }
        crate::atomic_file::publish_durable(&marker(folder, digest), digest.as_bytes())
            .map_err(|_| storage_error())?;
        Ok(true)
    }

    pub(super) fn retire_reference(
        &self,
        folder: &Path,
        reference: &str,
        clear_only_unmarked: bool,
    ) -> Result<(), NativeLoginError> {
        let digest = reference_digest(reference);
        let fixed = reference == digest;
        // Rotation reuses a fixed vault name. Serialize its retirement with
        // rotation writes, independently of the intent lock.
        let _rotation = fixed
            .then(|| publication_lock(folder))
            .transpose()
            .map_err(|_| storage_error())?;
        let pending = folder.join(format!("{RETIRED_PREFIX}{reference}"));
        {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let active = current_slot(folder, digest)?.as_deref() == Some(reference)
                || (!fixed
                    && marker(folder, reference)
                        .try_exists()
                        .map_err(|_| storage_error())?);
            if active && clear_only_unmarked {
                return remove_retirement(folder, &pending);
            }
            if active {
                queue_retired(folder, reference)?;
                std::fs::remove_file(marker(folder, digest)).map_err(|_| storage_error())?;
                sync_directory(folder)?;
            } else if !clear_only_unmarked || !pending.try_exists().map_err(|_| storage_error())? {
                return Ok(());
            }
        }
        (self.resolve)(reference)
            .clear()
            .map_err(|_| storage_error())?;
        remove_retirement(folder, &pending)
    }

    fn retire_slots(&self, folder: &Path, (first, second): (Option<String>, Option<String>)) {
        let second = second.filter(|slot| Some(slot) != first.as_ref());
        for slot in first.into_iter().chain(second) {
            let _ = self.retire_reference(folder, &slot, true);
        }
    }

    pub(super) fn replay_retired(
        &self,
        replay: &tokio::sync::oneshot::Sender<()>,
    ) -> Result<bool, NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(true);
        };
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(_) => return Err(storage_error()),
        };
        let mut complete = true;
        for entry in entries {
            if replay.is_closed() {
                break;
            }
            let entry = entry.map_err(|_| storage_error())?;
            let name = entry.file_name();
            let Some(reference) = name
                .to_str()
                .and_then(|name| name.strip_prefix(RETIRED_PREFIX))
            else {
                continue;
            };
            let digest = reference_digest(reference);
            if !valid_reference(digest)
                || (reference != digest
                    && reference != legacy_slot(digest)
                    && !nonce_slot(digest, reference))
            {
                return Err(storage_error());
            }
            complete &= self.retire_reference(folder, reference, true).is_ok();
        }
        Ok(complete)
    }
}

fn remove_retirement(folder: &Path, path: &Path) -> Result<(), NativeLoginError> {
    match std::fs::remove_file(path) {
        Ok(()) => sync_directory(folder),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(storage_error()),
    }
}

fn publication_intent_lock(
    folder: &Path,
    process_only: bool,
) -> Result<Option<JournalLock>, NativeLoginError> {
    match lock_intents(folder) {
        Ok(lock) => Ok(Some(lock)),
        // A process-bound credential can still be fenced in the process queue.
        Err(error) if process_only && error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(_) => Err(storage_error()),
    }
}

fn lock_intents(folder: &Path) -> std::io::Result<JournalLock> {
    crate::atomic_file::lock(&folder.join(INTENT_LOCK))
}

pub(super) fn reference_digest(reference: &str) -> &str {
    let reference = reference.strip_prefix(LEGACY_PREFIX).unwrap_or(reference);
    reference
        .split_once('.')
        .map_or(reference, |(digest, _)| digest)
}

pub(super) fn marker_digest(reference: &str) -> &str {
    reference.strip_prefix(LEGACY_PREFIX).unwrap_or(reference)
}

pub(super) fn has_unconditional_pointer(
    folder: &Path,
    digest: &str,
) -> Result<bool, NativeLoginError> {
    Ok(
        current_slot(folder, digest)?.is_some_and(|slot| slot != digest)
            || marker(folder, &legacy_slot(digest))
                .try_exists()
                .map_err(|_| storage_error())?,
    )
}

pub(super) fn has_pointer(folder: &Path, digest: &str) -> Result<bool, NativeLoginError> {
    Ok(current_slot(folder, digest)?.is_some() || has_unconditional_pointer(folder, digest)?)
}

pub(super) fn current_slot(
    folder: &Path,
    digest: &str,
) -> Result<Option<String>, NativeLoginError> {
    Ok(slot_state(folder, digest)?.map(|(slot, _)| slot))
}

type SlotState = (String, Option<String>);

fn slot_state(folder: &Path, digest: &str) -> Result<Option<SlotState>, NativeLoginError> {
    let file = match std::fs::File::open(marker(folder, digest)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(storage_error()),
    };
    let mut bytes = Vec::new();
    file.take(192)
        .read_to_end(&mut bytes)
        .map_err(|_| storage_error())?;
    // Old markers never selected the keyring entry by contents. Accept only an
    // exact, digest-bound pointer to a new item or a migrated legacy item.
    let raw = std::str::from_utf8(&bytes).ok();
    let acknowledged = raw
        .and_then(|raw| raw.split_once('\n'))
        .filter(|(slot, _)| nonce_slot(digest, slot));
    if let Some((slot, ack)) = acknowledged {
        return Ok(Some((slot.to_owned(), Some(ack.to_owned()))));
    }
    let slot = raw
        .filter(|slot| *slot == legacy_slot(digest) || nonce_slot(digest, slot))
        .unwrap_or(digest);
    Ok(Some((slot.to_owned(), None)))
}

fn nonce_slot(digest: &str, slot: &str) -> bool {
    slot.split_once('.').is_some_and(|(owner, nonce)| {
        owner == digest && nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn new_slot(digest: &str) -> Result<String, NativeLoginError> {
    let mut nonce = [0; 16];
    oteryn_platform_client::native_login::secure_random(&mut nonce)?;
    Ok(format!("{digest}.{:032x}", u128::from_be_bytes(nonce)))
}

fn retire_old_markers(folder: &Path, digest: &str) -> Result<(), NativeLoginError> {
    if let Some(slot) = current_slot(folder, digest)? {
        queue_retired(folder, &slot)?;
        std::fs::remove_file(marker(folder, digest)).map_err(|_| storage_error())?;
        sync_directory(folder)?;
    }
    remove_legacy_marker(folder, digest, false)?;
    Ok(())
}

fn legacy_slot(digest: &str) -> String {
    format!("{LEGACY_PREFIX}{digest}")
}

fn marker(folder: &Path, reference: &str) -> PathBuf {
    folder.join(format!("{PREFIX}{reference}"))
}

fn remove_legacy_marker(
    folder: &Path,
    digest: &str,
    keep_vault: bool,
) -> Result<Option<String>, NativeLoginError> {
    let legacy = legacy_slot(digest);
    let path = marker(folder, &legacy);
    if !keep_vault && path.try_exists().map_err(|_| storage_error())? {
        queue_retired(folder, &legacy)?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {
            sync_directory(folder)?;
            Ok(Some(legacy))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(storage_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_journal_unlocks_when_an_inherited_descriptor_is_still_open()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        for (path, guard) in [
            (
                folder.path().join("revocations"),
                publication_lock(folder.path())?,
            ),
            (
                folder.path().join(INTENT_LOCK),
                lock_intents(folder.path())?,
            ),
        ] {
            let inherited = guard.try_clone()?;
            drop(guard);

            let next = crate::atomic_file::try_lock(&path)?;
            drop(next);
            drop(inherited);
        }
        Ok(())
    }
}
