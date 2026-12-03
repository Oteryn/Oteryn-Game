use super::*;

const SIGN_OUT_SLOT: &str = "sign-out-";
const SIGN_OUT_LOCK: &str = "revocations-sign-out";
const INTENT_LOCK: &str = "revocation-intents";

impl Journal {
    /// The caller serializes unconditional publication across both slots.
    pub(super) fn publish_sign_out(
        &self,
        folder: &Path,
        credential: &DeviceCredential,
        deferred: bool,
        process_only: bool,
    ) -> Result<bool, NativeLoginError> {
        let digest = credential_reference(credential.expose());
        let alternate = alternate_slot(&digest);
        let bytes = credential.expose().as_bytes();
        for slot in [&alternate, &digest] {
            if has_marker(folder, slot)?
                && (self.resolve)(slot)
                    .read()
                    .map_err(|_| storage_error())?
                    .as_deref()
                    == Some(bytes)
            {
                // Rotation entries contain the family as well as the credential.
                // Only a bare credential is already an unconditional intent.
                sync_directory(folder)?;
                return Ok(true);
            }
        }
        let slot = if deferred { &alternate } else { &digest };
        self.publish_reference(folder, slot, bytes, process_only)
    }

    pub(super) fn acknowledge_slots(&self, digest: &str) -> Result<(), NativeLoginError> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let alternate = alternate_slot(digest);
        let acknowledged = {
            let _intent =
                crate::atomic_file::lock(&folder.join(INTENT_LOCK)).map_err(|_| storage_error())?;
            let mut slots = Vec::new();
            for slot in [digest, &alternate] {
                if has_marker(folder, slot)? {
                    let publication = crate::atomic_file::lock(&folder.join(slot_lock_name(slot)))
                        .map_err(|_| storage_error())?;
                    slots.push((slot, publication));
                }
            }
            for (slot, _) in &slots {
                std::fs::remove_file(marker(folder, slot)).map_err(|_| storage_error())?;
            }
            if !slots.is_empty() {
                sync_directory(folder)?;
            }
            slots
        };

        // Both markers are retired before clearing keyring items. A failed
        // clear can retry locally without turning the ack into a new POST.
        for (slot, _publication) in acknowledged {
            if (self.resolve)(slot).clear().is_err() {
                self.retired_items
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(slot.to_owned());
            }
        }
        Ok(())
    }
}

pub(super) fn intent_lock(folder: &Path) -> Result<std::fs::File, NativeLoginError> {
    crate::atomic_file::try_lock(&folder.join(INTENT_LOCK)).map_err(|_| storage_error())
}

pub(super) fn sign_out_lock(folder: &Path) -> Result<(std::fs::File, bool), NativeLoginError> {
    match crate::atomic_file::try_lock(&folder.join("revocations")) {
        Ok(lock) => Ok((lock, false)),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
            // The retired-item worker can still be clearing the ordinary slot.
            let lock = crate::atomic_file::try_lock(&folder.join(SIGN_OUT_LOCK))
                .map_err(|_| storage_error())?;
            Ok((lock, true))
        }
        Err(_) => Err(storage_error()),
    }
}

pub(super) fn slot_digest(reference: &str) -> &str {
    reference.strip_prefix(SIGN_OUT_SLOT).unwrap_or(reference)
}

pub(super) fn slot_lock_name(reference: &str) -> &str {
    if reference.starts_with(SIGN_OUT_SLOT) {
        SIGN_OUT_LOCK
    } else {
        "revocations"
    }
}

pub(super) fn replay_slot(folder: &Path, digest: &str) -> Result<Option<String>, NativeLoginError> {
    let alternate = alternate_slot(digest);
    // The alternate can carry an unconditional intent while the ordinary
    // slot still belongs to a rotation whose predecessor should be kept.
    if has_marker(folder, &alternate)? {
        Ok(Some(alternate))
    } else if has_marker(folder, digest)? {
        Ok(Some(digest.to_owned()))
    } else {
        Ok(None)
    }
}

fn alternate_slot(digest: &str) -> String {
    format!("{SIGN_OUT_SLOT}{digest}")
}

fn marker(folder: &Path, reference: &str) -> PathBuf {
    folder.join(format!("{PREFIX}{reference}"))
}

fn has_marker(folder: &Path, reference: &str) -> Result<bool, NativeLoginError> {
    marker(folder, reference)
        .try_exists()
        .map_err(|_| storage_error())
}
