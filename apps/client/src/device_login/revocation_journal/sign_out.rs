use super::*;
use std::io::Read;

const LEGACY_PREFIX: &str = "sign-out-";
const INTENT_LOCK: &str = "revocation-intents";

impl Journal {
    pub(super) fn publish_sign_out(
        &self,
        folder: &Path,
        credential: &DeviceCredential,
        process_only: bool,
    ) -> Result<bool, NativeLoginError> {
        let digest = credential_reference(credential.expose());
        let bytes = credential.expose().as_bytes();
        let previous = current_slot(folder, &digest)?;
        // A healthy canonical intent can be reused. If readback fails, the
        // caller already has the credential needed to repair it durably.
        if let Some(slot) = previous.as_deref().filter(|slot| *slot != digest)
            && (self.resolve)(slot)
                .read()
                .is_ok_and(|value| value.as_deref() == Some(bytes))
        {
            let Some(_intent) = publication_intent_lock(folder, process_only)? else {
                return Ok(false);
            };
            if current_slot(folder, &digest)?.as_deref() == Some(slot) {
                sync_directory(folder)?;
                return Ok(true);
            }
        }

        // A retired clear may still target the old keyring item for this same
        // digest. A fresh item can be written independently of that clear.
        let mut nonce = [0; 16];
        oteryn_platform_client::native_login::secure_random(&mut nonce)?;
        let slot = format!("{digest}.{:032x}", u128::from_be_bytes(nonce));
        let vault = (self.resolve)(&slot);
        if process_only {
            if !vault.write_process(bytes).map_err(|_| storage_error())? {
                return Ok(false);
            }
        } else {
            vault.write(bytes).map_err(|_| storage_error())?;
        }
        let retired = {
            let Some(_intent) = publication_intent_lock(folder, process_only)? else {
                self.queue_retired(&slot);
                return Ok(false);
            };
            let replaced = current_slot(folder, &digest)?;
            crate::atomic_file::publish_durable(&marker(folder, &digest), slot.as_bytes())
                .map_err(|_| storage_error())?;
            let legacy = remove_legacy_marker(folder, &digest)?;
            (replaced, legacy)
        };
        self.retire_slots(folder, retired);
        Ok(true)
    }

    pub(super) fn migrate_legacy(
        &self,
        folder: &Path,
        digest: &str,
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
            if credential_reference(credential.expose()) != digest {
                return Err(storage_error());
            }
        }
        let (slot, retired) = {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let current = current_slot(folder, digest)?;
            if let Some(slot) = current.as_ref().filter(|slot| *slot != digest) {
                let retired = remove_legacy_marker(folder, digest)?.filter(|old| old != slot);
                (slot.clone(), (None, retired))
            } else if prefer_legacy
                && marker(folder, &legacy)
                    .try_exists()
                    .map_err(|_| storage_error())?
            {
                // Publish the canonical pointer to the existing secret before
                // retiring its legacy name. Either side of a crash is readable.
                crate::atomic_file::publish_durable(&marker(folder, digest), legacy.as_bytes())
                    .map_err(|_| storage_error())?;
                remove_legacy_marker(folder, digest)?;
                (legacy, (current, None))
            } else {
                return Ok(current);
            }
        };
        self.retire_slots(folder, retired);
        Ok(Some(slot))
    }

    pub(super) fn acknowledge_slots(&self, digest: &str) -> Result<(), NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let retired = {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let current = current_slot(folder, digest)?;
            if current.is_some() {
                std::fs::remove_file(marker(folder, digest)).map_err(|_| storage_error())?;
                sync_directory(folder)?;
            }
            // Replay migrates aliases before requesting a remote acknowledgment.
            current
        };
        self.retire_slots(folder, (retired, None));
        Ok(())
    }

    pub(super) fn publish_rotation_marker(
        &self,
        folder: &Path,
        digest: &str,
    ) -> Result<bool, NativeLoginError> {
        let _intent = RotationPublicationLock(lock_intents(folder).map_err(|_| storage_error())?);
        if current_slot(folder, digest)?.is_some_and(|slot| slot != digest) {
            // A concurrent explicit sign-out already owns this digest.
            self.queue_retired(digest);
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
        // Only old rotation items are reused. Their retirement is serialized
        // with rotation writes, independently of the intent lock.
        let _rotation = fixed
            .then(|| crate::atomic_file::try_lock(&folder.join("revocations")))
            .transpose()
            .map_err(|_| storage_error())?;
        {
            let _intent = lock_intents(folder).map_err(|_| storage_error())?;
            let active = current_slot(folder, digest)?.as_deref() == Some(reference)
                || (!fixed
                    && marker(folder, reference)
                        .try_exists()
                        .map_err(|_| storage_error())?);
            if active == clear_only_unmarked {
                return Ok(());
            }
            if active {
                std::fs::remove_file(marker(folder, digest)).map_err(|_| storage_error())?;
                sync_directory(folder)?;
            }
        }
        (self.resolve)(reference)
            .clear()
            .map_err(|_| storage_error())
    }

    fn retire_slots(&self, folder: &Path, (first, second): (Option<String>, Option<String>)) {
        let second = second.filter(|slot| Some(slot) != first.as_ref());
        for slot in first.into_iter().chain(second) {
            if self.retire_reference(folder, &slot, true).is_err() {
                self.queue_retired(&slot);
            }
        }
    }

    pub(super) fn queue_retired(&self, reference: &str) {
        self.retired_items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(reference.to_owned());
    }
}

pub(super) fn publication_lock(folder: &Path) -> Result<RotationPublicationLock, NativeLoginError> {
    crate::atomic_file::try_lock(&folder.join("revocations"))
        .map(RotationPublicationLock)
        .map_err(|_| storage_error())
}

pub(super) struct RotationPublicationLock(std::fs::File);

impl Drop for RotationPublicationLock {
    fn drop(&mut self) {
        // flock is tied to the open file description. A concurrently forked
        // helper can retain it until exec even though the descriptor is CLOEXEC.
        let _ = self.0.unlock();
    }
}

fn publication_intent_lock(
    folder: &Path,
    process_only: bool,
) -> Result<Option<std::fs::File>, NativeLoginError> {
    match lock_intents(folder) {
        Ok(lock) => Ok(Some(lock)),
        // A process-bound credential can still be fenced in the process queue.
        Err(error) if process_only && error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(_) => Err(storage_error()),
    }
}

fn lock_intents(folder: &Path) -> std::io::Result<std::fs::File> {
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

pub(super) fn current_slot(
    folder: &Path,
    digest: &str,
) -> Result<Option<String>, NativeLoginError> {
    let file = match std::fs::File::open(marker(folder, digest)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(storage_error()),
    };
    let mut bytes = Vec::new();
    file.take(128)
        .read_to_end(&mut bytes)
        .map_err(|_| storage_error())?;
    // Old markers never selected the keyring entry by contents. Accept only an
    // exact, digest-bound pointer to a new item or a migrated legacy item.
    let slot = std::str::from_utf8(&bytes)
        .ok()
        .filter(|slot| {
            *slot == legacy_slot(digest)
                || slot.split_once('.').is_some_and(|(owner, nonce)| {
                    owner == digest
                        && nonce.len() == 32
                        && nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        })
        .unwrap_or(digest);
    Ok(Some(slot.to_owned()))
}

fn legacy_slot(digest: &str) -> String {
    format!("{LEGACY_PREFIX}{digest}")
}

fn marker(folder: &Path, reference: &str) -> PathBuf {
    folder.join(format!("{PREFIX}{reference}"))
}

fn remove_legacy_marker(folder: &Path, digest: &str) -> Result<Option<String>, NativeLoginError> {
    let legacy = legacy_slot(digest);
    match std::fs::remove_file(marker(folder, &legacy)) {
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
    fn linux_rotation_unlocks_when_an_inherited_descriptor_is_still_open()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("revocations");
        let publication = publication_lock(folder.path())?;
        let inherited = publication.0.try_clone()?;
        drop(publication);

        let next = crate::atomic_file::try_lock(&path)?;
        drop(next);
        drop(inherited);
        Ok(())
    }
}
