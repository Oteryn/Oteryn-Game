use super::*;

pub(in crate::device_login) const KEY_REFERENCE: &str = "marker-key-v3";
pub(super) const VERSION: &str = "v3-";
const KEY_LOCK: &str = "revocation-marker-key";

impl Journal {
    pub(super) fn keyed_reference(
        &self,
        folder: &Path,
        credential: &str,
    ) -> Result<String, NativeLoginError> {
        Ok(keyed_reference(self.marker_key(folder, true)?, credential))
    }

    fn marker_key(&self, folder: &Path, create: bool) -> Result<&[u8; 64], NativeLoginError> {
        if let Some(key) = self.marker_key.get() {
            return Ok(key);
        }
        let _key_lock =
            crate::atomic_file::lock(&folder.join(KEY_LOCK)).map_err(|_| storage_error())?;
        let vault = (self.resolve)(KEY_REFERENCE);
        let key = match vault.read().map_err(|_| storage_error())? {
            Some(key) => key.try_into().map_err(|_| storage_error())?,
            None if create => {
                #[cfg(target_os = "linux")]
                if !vault.credential_absent().map_err(|_| storage_error())? {
                    return Err(storage_error());
                }
                if folder
                    .read_dir()
                    .map_err(|_| storage_error())?
                    .any(|entry| {
                        entry.map_or(true, |entry| {
                            entry
                                .file_name()
                                .to_str()
                                .and_then(|name| name.strip_prefix(PREFIX))
                                .is_some_and(|reference| reference.starts_with(VERSION))
                        })
                    })
                {
                    return Err(storage_error());
                }
                let mut secret = [0; 32];
                oteryn_platform_client::native_login::secure_random(&mut secret)?;
                // Store ASCII so Secret Service can round-trip the bytes.
                let key: [u8; 64] = hex(&secret)
                    .into_bytes()
                    .try_into()
                    .map_err(|_| storage_error())?;
                vault.write(&key).map_err(|_| storage_error())?;
                key
            }
            None => return Err(storage_error()),
        };
        Ok(self.marker_key.get_or_init(|| key))
    }

    pub(super) fn matches_reference(
        &self,
        folder: &Path,
        credential: &str,
        reference: &str,
    ) -> Result<bool, NativeLoginError> {
        if reference.starts_with(VERSION) {
            Ok(keyed_reference(self.marker_key(folder, false)?, credential) == reference)
        } else {
            Ok(legacy_reference(credential) == reference)
        }
    }
}

pub(in crate::device_login) fn keyed_reference(key: &[u8; 64], credential: &str) -> String {
    // HMAC-SHA-256 with a key exactly one SHA-256 block long.
    let inner = Sha256::new()
        .chain_update(key.map(|byte| byte ^ 0x36))
        .chain_update(credential.as_bytes())
        .finalize();
    let mac = Sha256::new()
        .chain_update(key.map(|byte| byte ^ 0x5c))
        .chain_update(inner)
        .finalize();
    format!("{VERSION}{}", hex(&mac))
}

pub(super) fn legacy_reference(credential: &str) -> String {
    hex(&Sha256::digest(credential.as_bytes()))
}

pub(super) fn valid_reference(reference: &str) -> bool {
    let digest = reference.strip_prefix(VERSION).unwrap_or(reference);
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
