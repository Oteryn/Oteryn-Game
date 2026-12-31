//! OS credential-vault boundary. Ordinary files contain only locks and selection metadata.
use std::sync::Arc;
/// Read error for a stored blob of an impossible size: no retry can make it usable.
pub(super) const INVALID_BLOB: &str = "Invalid OS vault blob";
pub trait Vault: Send + Sync {
    fn available(&self) -> bool;
    fn read(&self) -> Result<Option<Vec<u8>>, String>;
    fn write(&self, bytes: &[u8]) -> Result<(), String>;
    /// A process-only family can retain its retry credential in memory when
    /// the optional persistent backend is unavailable.
    fn write_process(&self, bytes: &[u8]) -> Result<bool, String> {
        if self.available() {
            self.write(bytes)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    #[cfg(target_os = "linux")]
    fn process_only(&self) -> bool {
        false
    }

    #[cfg(target_os = "linux")]
    fn probe_write(&self) -> bool {
        true
    }

    #[cfg(target_os = "linux")]
    fn credential_absent(&self) -> Result<bool, String> {
        Ok(self.read()?.is_none())
    }

    fn clear(&self) -> Result<(), String>;
}
#[cfg(windows)]
#[path = "vault_windows.rs"]
mod windows;
pub fn system(target: String) -> Arc<dyn Vault> {
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsVault(target))
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(secret_service::SecretService::login(target))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = target;
        Arc::new(Unavailable)
    }
}
#[cfg(not(windows))]
pub(super) struct Unavailable;
#[cfg(not(windows))]
impl Vault for Unavailable {
    #[cfg(target_os = "linux")]
    fn process_only(&self) -> bool {
        true
    }

    fn available(&self) -> bool {
        false
    }
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn write(&self, _: &[u8]) -> Result<(), String> {
        Err("OS credential vault unavailable".into())
    }
    fn clear(&self) -> Result<(), String> {
        Ok(())
    }
}

pub(super) fn revocations(target: String) -> Arc<dyn Vault> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(secret_service::SecretService::revocation(target))
    }
    #[cfg(not(target_os = "linux"))]
    {
        system(target)
    }
}

#[cfg(target_os = "linux")]
#[path = "vault_secret_service.rs"]
mod secret_service;

#[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
pub(super) fn linux_with_secret_tool(path: std::path::PathBuf) -> Arc<dyn Vault> {
    Arc::new(secret_service::SecretService::with_tool(path))
}

#[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
pub(super) fn linux_with_sandboxed_secret_tool(
    path: std::path::PathBuf,
    environment: &str,
) -> Arc<dyn Vault> {
    Arc::new(secret_service::SecretService::with_sandboxed_tool(
        path,
        environment,
    ))
}
