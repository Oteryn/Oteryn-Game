//! T067 consumer: browser bootstrap, process sessions and opt-in OS-vault families.
mod attempt;
mod commerce;
mod revocation_intent;
mod revocation_journal;
pub mod vault;
use crate::play::MiscellaneousPreferences;
pub use attempt::DeviceAttempt;
use oteryn_foundation::CancellationToken;
use oteryn_platform_client::{
    device_sessions::{DeviceCredential, DeviceSession, SessionKey, now},
    native_login::{NativeLoginClient, NativeLoginError},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const CREDENTIAL_LOCK_TIMEOUT: Duration = Duration::from_secs(1);
#[derive(Default)]
struct State {
    session: Option<DeviceSession>,
    pending: Vec<DeviceCredential>,
    vault_clear_failed: bool,
    key: Option<SessionKey>,
    remembered: bool,
    #[cfg(target_os = "linux")]
    storage_failed: bool,
    #[cfg(target_os = "linux")]
    unverified_store: bool,
}
pub struct DeviceLogin {
    commerce: commerce::Commerce,
    enabled: bool,
    forget_requested: AtomicBool,
    #[cfg(target_os = "linux")]
    storage_notice: Arc<AtomicBool>,
    journal: Arc<revocation_journal::Journal>,
    vault: Arc<dyn vault::Vault>,
    state: Arc<tokio::sync::Mutex<State>>,
    folder: Option<PathBuf>,
}
impl Default for DeviceLogin {
    fn default() -> Self {
        Self {
            enabled: false,
            forget_requested: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            storage_notice: Arc::default(),
            journal: Arc::new(revocation_journal::Journal::new(None)),
            #[cfg(not(target_os = "linux"))]
            vault: vault::system("Oteryn/native-disabled".into()),
            #[cfg(target_os = "linux")]
            vault: Arc::new(vault::Unavailable),
            commerce: Default::default(),
            state: Default::default(),
            folder: None,
        }
    }
}
impl DeviceLogin {
    pub fn configured(origin: &str, client: &str, enabled: bool) -> Self {
        let Ok(key) = oteryn_platform_client::device_sessions::vault_key(origin, client) else {
            return Self::default();
        };
        let folder = crate::play::PreferenceStore::path().and_then(|p| {
            p.parent()
                .map(|parent| parent.join("native-sessions").join(&key))
        });
        let Some(folder) = folder else {
            return Self::default();
        };
        Self {
            enabled,
            forget_requested: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            storage_notice: Arc::default(),
            journal: Arc::new(revocation_journal::Journal::new(Some(folder.clone()))),
            vault: vault::system(format!("Oteryn/NativeDevice/{key}")),
            commerce: Default::default(),
            state: Default::default(),
            folder: Some(folder),
        }
    }
    /// Use a caller-provided vault and profile directory for an isolated client host.
    #[must_use]
    pub fn with_storage(
        mut self,
        folder: PathBuf,
        vault: Arc<dyn vault::Vault>,
        revocations: impl Fn(&str) -> Arc<dyn vault::Vault> + Send + Sync + 'static,
    ) -> Self {
        let journal =
            revocation_journal::Journal::with_vault(Some(folder.clone()), Arc::new(revocations));
        #[cfg(target_os = "linux")]
        let journal = journal.with_remembered_vault(vault.clone());
        self.journal = Arc::new(journal);
        self.folder = Some(folder);
        self.vault = vault;
        self
    }

    /// Whether this run holds a sign-in. A credential that is in use right now counts as none.
    #[cfg(bevy_shell)]
    pub(crate) fn holds_session(&self) -> bool {
        self.state
            .try_lock()
            .is_ok_and(|state| state.session.is_some())
    }
    pub async fn begin(
        &self,
        client: &NativeLoginClient,
        options: MiscellaneousPreferences,
        cancel: CancellationToken,
    ) -> Result<Option<DeviceAttempt>, NativeLoginError> {
        if !self.enabled && self.folder.as_ref().is_none_or(|folder| !folder.exists()) {
            return Ok(None);
        }
        let deadline = tokio::time::Instant::now() + attempt::RECOVERY_REVOCATION_TIMEOUT;
        if cancel.is_cancelled() {
            return tokio::time::timeout_at(deadline, self.cancel_begin(client))
                .await
                .unwrap_or_else(|_| Err(storage_error()));
        }
        let Ok(mut state) =
            tokio::time::timeout(CREDENTIAL_LOCK_TIMEOUT, self.state.clone().lock_owned()).await
        else {
            return Ok(None);
        };
        let Ok(lock) = self.lock_credential().await else {
            return Ok(None);
        };
        let pending = self.revocation_pending()?;
        let requested = self.forget_requested.load(Ordering::Acquire);
        let deferred = if requested {
            &[][..]
        } else {
            state.pending.as_slice()
        };
        if !pending
            && !matches!(
                tokio::time::timeout_at(deadline, self.journal.replay(client, deferred)).await,
                Ok(Ok(()))
            )
        {
            return Ok(None);
        }
        if requested && !pending && self.journal.has_folder() {
            state.session = None;
            state.key = None;
            state.remembered = false;
            self.journal.finish()?;
            self.forget_requested.store(false, Ordering::Release);
        }
        #[cfg(target_os = "linux")]
        let pending_forget = pending
            && !(state.unverified_store
                && state.session.is_some()
                && options.stay_logged_in
                && !requested);
        #[cfg(not(target_os = "linux"))]
        let pending_forget = pending;
        let forget =
            pending_forget || (requested && !self.journal.has_folder()) || state.vault_clear_failed;
        #[cfg(target_os = "linux")]
        // A process-bound family stays process-bound when the service recovers.
        let remembered = if forget || (state.session.is_some() && !state.remembered) {
            false
        } else {
            let available = !state.storage_failed && self.load_remembered(&mut state).is_ok();
            if !available && options.remember_device {
                self.storage_notice.store(true, Ordering::Release);
            }
            options.remember_device && available
        };
        #[cfg(not(target_os = "linux"))]
        let remembered = {
            if !forget && self.load_remembered(&mut state).is_err() {
                return Ok(None);
            }
            !forget && options.remember_device && self.vault.available()
        };
        let mut attempt = DeviceAttempt {
            state,
            vault: self.vault.clone(),
            #[cfg(target_os = "linux")]
            storage_notice: self.storage_notice.clone(),
            _lock: lock,
            remembered,
            options,
            folder: self.folder.clone(),
            journal: self.journal.clone(),
        };
        if forget {
            let drain = async {
                if !pending && attempt.state.vault_clear_failed {
                    #[cfg(target_os = "linux")]
                    self.fence_remembered_revocation()?;
                    #[cfg(not(target_os = "linux"))]
                    return attempt.revoke_before_vault_clear(client).await;
                }
                self.finish_attempt_sign_out(&mut attempt, client).await
            };
            if !matches!(tokio::time::timeout_at(deadline, drain).await, Ok(Ok(true))) {
                return Ok(None);
            }
        } else {
            let sign_out = !options.stay_logged_in || attempt.state.remembered != remembered;
            #[cfg(target_os = "linux")]
            let sign_out = sign_out && attempt.has_session();
            let revoke_first = sign_out && self.folder.is_some() && attempt.state.remembered;
            let drain = async {
                if revoke_first {
                    #[cfg(target_os = "linux")]
                    {
                        self.fence_remembered_revocation()?;
                        return self.finish_attempt_sign_out(&mut attempt, client).await;
                    }
                    #[cfg(not(target_os = "linux"))]
                    return attempt.revoke_before_vault_clear(client).await;
                } else if sign_out {
                    attempt.sign_out(client).await;
                } else {
                    let _ = attempt.revoke_pending(client).await;
                }
                Ok(true)
            };
            if let Ok(result) = tokio::time::timeout_at(deadline, drain).await {
                if !result? {
                    return Ok(None);
                }
            } else if revoke_first {
                return Ok(None);
            }
        }
        if cancel.is_cancelled() {
            drop(attempt);
            let _ = tokio::time::timeout_at(deadline, self.cancel_begin(client)).await;
            return Err(storage_error());
        }
        Ok(self.enabled.then_some(attempt))
    }
    async fn cancel_begin(
        &self,
        client: &NativeLoginClient,
    ) -> Result<Option<DeviceAttempt>, NativeLoginError> {
        // Explicit UI cancellation has already queued its own worker.
        if !self.forget_requested.load(Ordering::Acquire) {
            self.sign_out(client).await?;
        }
        Err(storage_error())
    }

    async fn lock_credential(&self) -> Result<Option<std::fs::File>, NativeLoginError> {
        let Some(folder) = self.folder.clone() else {
            return Ok(None);
        };
        let deadline = std::time::Instant::now() + CREDENTIAL_LOCK_TIMEOUT;
        let worker = tokio::task::spawn_blocking(move || {
            use std::{fs::TryLockError, time::Instant};

            std::fs::create_dir_all(&folder).map_err(|_| storage_error())?;
            let path = folder.join("credential.lock");
            match std::fs::symlink_metadata(&path) {
                Ok(metadata) if !metadata.is_file() => return Err(storage_error()),
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(storage_error());
                }
                _ => {}
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path)
                .map_err(|_| storage_error())?;
            if !file.metadata().map_err(|_| storage_error())?.is_file() {
                return Err(storage_error());
            }
            while Instant::now() < deadline {
                match file.try_lock() {
                    Ok(()) => return Ok(Some(file)),
                    Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return Err(storage_error()),
                }
            }
            Err(storage_error())
        });
        tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), worker)
            .await
            .map_err(|_| storage_error())?
            .map_err(|_| storage_error())?
    }

    fn load_remembered(&self, state: &mut State) -> Result<(), NativeLoginError> {
        if state.remembered {
            state.session = None;
            #[cfg(target_os = "linux")]
            {
                state.remembered = false;
            }
        }
        if state.session.is_none() {
            match self.vault.read() {
                Ok(Some(bytes)) => match DeviceSession::from_vault(&bytes, now()?) {
                    Ok(value) => {
                        state.session = Some(value);
                        state.remembered = true;
                    }
                    Err(_) => {
                        self.vault.clear().map_err(|_| storage_error())?;
                    }
                },
                Ok(None) => {}
                Err(error) if error == vault::INVALID_BLOB => {
                    self.vault.clear().map_err(|_| storage_error())?;
                }
                // An unclear read error keeps the stored item.
                Err(_) => return Err(storage_error()),
            }
        }
        Ok(())
    }

    pub async fn sign_out(&self, client: &NativeLoginClient) -> Result<(), NativeLoginError> {
        self.block_remembered()?;
        self.finish_sign_out(client).await
    }

    pub(crate) async fn finish_sign_out(
        &self,
        client: &NativeLoginClient,
    ) -> Result<(), NativeLoginError> {
        let mut state =
            tokio::time::timeout(CREDENTIAL_LOCK_TIMEOUT, self.state.clone().lock_owned())
                .await
                .map_err(|_| storage_error())?;
        let lock = self.lock_credential().await?;
        if let Some(path) = self.intent_path()
            && !self.revocation_pending()?
        {
            #[cfg(target_os = "linux")]
            let unavailable = self.vault.process_only();
            #[cfg(target_os = "linux")]
            let memory_only = unavailable
                || state.storage_failed
                || (state.session.is_some() && !state.remembered);
            #[cfg(not(target_os = "linux"))]
            self.journal.replay(client, &[]).await?;
            state.session = None;
            state.remembered = false;
            state.key = None;
            #[cfg(target_os = "linux")]
            {
                self.journal.replay(client, &[]).await?;
                if memory_only {
                    self.journal.finish()?;
                    self.forget_requested.store(false, Ordering::Release);
                    return if unavailable {
                        Err(storage_error())
                    } else {
                        Ok(())
                    };
                }
                revocation_intent::publish_intent(&path)?;
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = path;
                self.journal.finish()?;
                self.forget_requested.store(false, Ordering::Release);
                return Ok(());
            }
        }
        let mut attempt = DeviceAttempt {
            state,
            vault: self.vault.clone(),
            #[cfg(target_os = "linux")]
            storage_notice: self.storage_notice.clone(),
            _lock: lock,
            remembered: false,
            options: MiscellaneousPreferences::default(),
            folder: self.folder.clone(),
            journal: self.journal.clone(),
        };
        self.finish_attempt_sign_out(&mut attempt, client)
            .await
            .map(|_| ())
    }

    async fn finish_attempt_sign_out(
        &self,
        attempt: &mut DeviceAttempt,
        client: &NativeLoginClient,
    ) -> Result<bool, NativeLoginError> {
        if self.journal.has_folder() && !self.revocation_pending()? {
            #[cfg(not(target_os = "linux"))]
            self.journal.replay(client, &[]).await?;
            attempt.state.session = None;
            attempt.state.key = None;
            attempt.state.remembered = false;
            #[cfg(target_os = "linux")]
            self.journal.replay(client, &[]).await?;
        } else {
            if !attempt.revoke_before_vault_clear(client).await? {
                return Ok(false);
            }
            self.complete_local_revocation()?;
            #[cfg(target_os = "linux")]
            {
                attempt.state.unverified_store = false;
            }
        }
        self.journal.finish()?;
        self.forget_requested.store(false, Ordering::Release);
        Ok(true)
    }

    #[cfg(all(target_os = "linux", any(bevy_shell, test, feature = "test-support")))]
    pub fn take_storage_notice(&self) -> bool {
        self.storage_notice.swap(false, Ordering::AcqRel)
    }

    pub fn vault_available(&self) -> bool {
        self.vault.available()
    }
}
fn storage_error() -> NativeLoginError {
    oteryn_platform_client::PlatformClientError::Request.into()
}

#[cfg(windows)]
#[path = "device_login/confirmation.rs"]
mod confirmation;
#[cfg(windows)]
pub use confirmation::confirm_action;

#[cfg(any(test, feature = "test-support"))]
mod revocation_tests;
#[cfg(any(test, feature = "test-support"))]
mod test_server;
#[cfg(any(test, feature = "test-support"))]
mod tests;
