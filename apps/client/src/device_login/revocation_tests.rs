#[cfg(target_os = "linux")]
mod journal_recovery;
#[cfg(target_os = "linux")]
mod sign_out;

use super::test_server::*;
use super::*;
#[cfg(any(windows, target_os = "linux"))]
use sha2::Digest;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct Vault {
    bytes: Mutex<Option<Vec<u8>>>,
    denied_deletes: AtomicUsize,
    #[cfg(target_os = "linux")]
    clear_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    #[cfg(target_os = "linux")]
    clear_entered: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    #[cfg(target_os = "linux")]
    unreadable: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "linux")]
    read_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl vault::Vault for Vault {
    fn available(&self) -> bool {
        true
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        #[cfg(target_os = "linux")]
        if let Some(gate) = self.read_gate.lock().map_err(|_| "read gate")?.take() {
            gate.recv_timeout(Duration::from_secs(1))
                .map_err(|error| error.to_string())?;
        }
        #[cfg(target_os = "linux")]
        if self.unreadable.load(Ordering::Relaxed) {
            return Err("read refused".into());
        }
        Ok(self.bytes.lock().map_err(|_| "vault")?.clone())
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        *self.bytes.lock().map_err(|_| "vault")? = Some(bytes.to_vec());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let Some(gate) = self.clear_gate.lock().map_err(|_| "clear gate")?.take() {
            if let Some(entered) = self
                .clear_entered
                .lock()
                .map_err(|_| "clear entered")?
                .take()
            {
                let _ = entered.send(());
            }
            let _ = gate.recv_timeout(attempt::RECOVERY_REVOCATION_TIMEOUT * 2);
            return Err("slow delete refused".into());
        }
        if self
            .denied_deletes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err("delete refused".into());
        }
        *self.bytes.lock().map_err(|_| "vault")? = None;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cleanup {
    Retry,
    Restart,
    SignOut,
    SignOutFailure,
    LostSuccessorAfterReplay,
    LostSuccessor,
    LostSuccessorWithoutRestart,
}

#[cfg(target_os = "linux")]
impl Cleanup {
    fn loses_successor(self) -> bool {
        matches!(
            self,
            Self::LostSuccessor
                | Self::LostSuccessorWithoutRestart
                | Self::LostSuccessorAfterReplay
        )
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_ticket_rotation_retries_predecessor_clear_without_revoking_successor() -> TestResult {
    ticket_rotation_cleanup(Cleanup::Retry)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_slow_retired_clear_respects_replay_deadline_and_retries() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let folder = tempfile::tempdir()?;
        let remembered = Arc::new(Vault::default());
        let revocations = Arc::new(RevocationVaults::default());
        let login = login_with_revocation_vault(folder.path(), &remembered, &revocations);
        let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
        let item = revocations.for_credential(&session.device_credential);
        let marker = marker_path(folder.path(), &session.device_credential);
        login.journal.stage_rotation(&session)?;
        item.denied_deletes.store(1, Ordering::Relaxed);
        login.journal.discard_family(&session.family_id, None);
        assert!(!marker.exists());

        let server = Server::start(vec![]).await?;
        let (release, gate) = std::sync::mpsc::channel();
        *item.clear_gate.lock().map_err(|_| "clear gate")? = Some(gate);
        let deadline = tokio::time::Instant::now() + attempt::RECOVERY_REVOCATION_TIMEOUT;
        let result =
            tokio::time::timeout_at(deadline, login.journal.replay(&server.client, &[])).await;
        assert!(
            result.is_err(),
            "slow clear must yield to the replay deadline"
        );
        assert!(
            vault::Vault::read(item.as_ref())
                .map_err(std::io::Error::other)?
                .is_some()
        );
        release.send(())?;

        login.journal.replay(&server.client, &[]).await?;
        assert!(
            vault::Vault::read(item.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        server.finish().await
    })
}

#[cfg(target_os = "linux")]
#[test]
fn linux_sign_out_keeps_rotation_markers_when_active_revoke_fails() -> TestResult {
    ticket_rotation_cleanup(Cleanup::SignOutFailure)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_ticket_rotation_restarts_with_retained_predecessor() -> TestResult {
    ticket_rotation_cleanup(Cleanup::Restart)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_sign_out_retires_the_retained_rotation_marker() -> TestResult {
    ticket_rotation_cleanup(Cleanup::SignOut)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_ticket_rotation_revokes_after_restart_when_successor_is_lost() -> TestResult {
    ticket_rotation_cleanup(Cleanup::LostSuccessor)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_skipped_replay_keeps_predecessor_for_later_vault_loss() -> TestResult {
    ticket_rotation_cleanup(Cleanup::LostSuccessorAfterReplay)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_ticket_rotation_rechecks_vault_before_retrying_marker_removal() -> TestResult {
    ticket_rotation_cleanup(Cleanup::LostSuccessorWithoutRestart)
}

#[cfg(target_os = "linux")]
#[test]
fn linux_later_rotation_supersedes_only_its_own_family() -> TestResult {
    let folder = tempfile::tempdir()?;
    let revocations = Arc::new(RevocationVaults::default());
    let login =
        login_with_revocation_vault(folder.path(), &Arc::new(Vault::default()), &revocations);
    let previous = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
    let mut successor = previous.clone();
    successor.device_credential = DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
    let mut unrelated = previous.clone();
    unrelated.family_id = "00000000-0000-4000-8000-000000000001".into();
    unrelated.device_credential = DeviceCredential::parse(&format!("otd1.{}I", "A".repeat(42)))?;
    login.journal.stage_rotation(&previous)?;
    login.journal.stage_rotation(&unrelated)?;
    login.journal.stage_rotation(&successor)?;
    for (session, kept) in [(&previous, false), (&unrelated, true), (&successor, true)] {
        assert_eq!(
            marker_path(folder.path(), &session.device_credential).is_file(),
            kept
        );
        assert_eq!(
            vault::Vault::read(
                revocations
                    .for_credential(&session.device_credential)
                    .as_ref()
            )
            .map_err(std::io::Error::other)?
            .is_some(),
            kept
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn ticket_rotation_cleanup(cleanup: Cleanup) -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let folder = tempfile::tempdir()?;
        let enrolled = enrollment_response()?;
        let previous = DeviceSession::from_vault(&enrolled, now()?)?;
        let predecessor = &previous.device_credential;
        let successor = DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
        let replies = vec![
            (200, changed_response(successor.expose(), true)?),
            (
                if cleanup == Cleanup::SignOutFailure {
                    500
                } else {
                    200
                },
                if cleanup.loses_successor()
                    || matches!(cleanup, Cleanup::SignOut | Cleanup::SignOutFailure)
                {
                    fixture("revoke-response.json")?
                } else {
                    changed_response(&format!("otd1.{}I", "A".repeat(42)), true)?
                },
            ),
        ];
        let server = Server::start(replies).await?;
        let vault = Arc::new(Vault::default());
        vault::Vault::write(vault.as_ref(), &enrolled).map_err(std::io::Error::other)?;
        let revocations = Arc::new(RevocationVaults::default());
        let new_login = || login_with_revocation_vault(folder.path(), &vault, &revocations);
        let predecessor_marker = marker_path(folder.path(), predecessor);
        let predecessor_item = revocations.for_credential(predecessor);
        let successor_item = revocations.for_credential(&successor);
        let successor_marker = marker_path(folder.path(), &successor);
        let mut login = new_login();
        let options = MiscellaneousPreferences {
            stay_logged_in: true,
            remember_device: true,
            ..Default::default()
        };
        let cancel = CancellationToken::new();
        let mut attempt = login
            .begin(&server.client, options, cancel.clone())
            .await?
            .ok_or("remembered attempt")?;
        assert!(attempt.remembered);
        attempt.ticket(&server.client, cancel.clone()).await?;
        let saved = vault::Vault::read(vault.as_ref())
            .map_err(std::io::Error::other)?
            .ok_or("successor stored")?;
        assert_eq!(
            DeviceSession::from_vault(&saved, now()?)?
                .device_credential
                .expose(),
            successor.expose()
        );
        assert_eq!(
            vault::Vault::read(predecessor_item.as_ref()).map_err(std::io::Error::other)?,
            Some(format!("{} {}", predecessor.expose(), previous.family_id).into_bytes())
        );
        drop(attempt);
        {
            assert!(
                predecessor_marker.is_file(),
                "rotation must retain the marker"
            );
            let marker = std::fs::read_to_string(&predecessor_marker)?;
            assert!(!marker.contains(predecessor.expose()));
            assert!(!marker.contains(successor.expose()));
            let marker_name = predecessor_marker
                .file_name()
                .and_then(|name| name.to_str());
            assert_eq!(
                marker_name.and_then(|name| name.strip_prefix("revoke-credential-")),
                Some(marker.as_str())
            );
            if cleanup.loses_successor() && cleanup != Cleanup::LostSuccessorAfterReplay {
                vault::Vault::clear(vault.as_ref()).map_err(std::io::Error::other)?;
            }
            if matches!(
                cleanup,
                Cleanup::Restart | Cleanup::LostSuccessor | Cleanup::LostSuccessorAfterReplay
            ) {
                drop(login);
                login = new_login();
            }
        }

        if cleanup == Cleanup::LostSuccessorAfterReplay {
            let skipped = login
                .begin(&server.client, options, cancel.clone())
                .await?
                .ok_or("attempt with successor")?;
            assert!(skipped.has_session() && skipped.remembered);
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            assert!(predecessor_marker.is_file());
            assert!(
                vault::Vault::read(predecessor_item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_some()
            );
            drop(skipped);
            drop(login);
            vault::Vault::clear(vault.as_ref()).map_err(std::io::Error::other)?;
            login = new_login();
        }
        let next = login.begin(&server.client, options, cancel.clone()).await?;
        if cleanup.loses_successor() {
            assert!(!next.ok_or("attempt after revocation")?.has_session());
            assert_revocation_request(&server, predecessor, 1)?;
            assert!(!predecessor_marker.exists());
            assert!(
                vault::Vault::read(predecessor_item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            return server.finish().await;
        }
        assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
        let mut next = next.ok_or("next remembered attempt")?;
        assert!(next.has_session() && next.remembered);
        assert!(predecessor_marker.is_file());
        assert!(
            vault::Vault::read(predecessor_item.as_ref())
                .map_err(std::io::Error::other)?
                .is_some(),
            "skipped replay must retain the predecessor item"
        );
        if cleanup == Cleanup::SignOutFailure {
            drop(next);
            assert!(login.sign_out(&server.client).await.is_err());
            assert_revocation_request(&server, &successor, 1)?;
            assert!(predecessor_marker.is_file());
            assert!(successor_marker.is_file());
            assert!(folder.path().join(revocation_intent::INTENT_FILE).is_file());
            assert_eq!(
                vault::Vault::read(predecessor_item.as_ref()).map_err(std::io::Error::other)?,
                Some(format!("{} {}", predecessor.expose(), previous.family_id).into_bytes())
            );
            assert_eq!(
                vault::Vault::read(
                    revocations
                        .entry(&std::fs::read_to_string(&successor_marker)?)
                        .as_ref()
                )
                .map_err(std::io::Error::other)?,
                Some(format!("{} {}", successor.expose(), previous.family_id).into_bytes())
            );
            server.finish().await?;
            drop(login);
            let retry = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            new_login().sign_out(&retry.client).await?;
            assert_revocation_request(&retry, &successor, 0)?;
            assert!(!predecessor_marker.exists());
            assert!(!successor_marker.exists());
            assert!(!folder.path().join(revocation_intent::INTENT_FILE).exists());
            return retry.finish().await;
        }
        if cleanup == Cleanup::SignOut {
            drop(next);
            login.sign_out(&server.client).await?;
            assert!(!predecessor_marker.exists());
            assert!(!successor_marker.exists());
            assert!(
                vault::Vault::read(predecessor_item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(
                vault::Vault::read(successor_item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert_revocation_request(&server, &successor, 1)?;
            return server.finish().await;
        }
        if cleanup == Cleanup::Retry {
            predecessor_item.denied_deletes.store(1, Ordering::Relaxed);
        }
        next.ticket(&server.client, cancel).await?;
        drop(next);
        assert!(!predecessor_marker.exists());
        assert!(successor_marker.is_file());
        if cleanup == Cleanup::Retry {
            assert!(
                vault::Vault::read(predecessor_item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_some()
            );
            let _ = login
                .begin(&server.client, options, CancellationToken::new())
                .await?
                .ok_or("attempt after retry")?;
        }
        assert!(
            vault::Vault::read(predecessor_item.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        let requests = server.requests.lock().map_err(|_| "requests")?.clone();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].contains(&format!("OterynDevice {}", predecessor.expose())));
        assert!(requests[1].contains(&format!("OterynDevice {}", successor.expose())));
        server.finish().await
    })
}

#[cfg(target_os = "linux")]
fn marker_path(folder: &std::path::Path, credential: &DeviceCredential) -> PathBuf {
    folder.join(format!("revoke-credential-{}", reference(credential)))
}

#[cfg(target_os = "linux")]
fn reference(credential: &DeviceCredential) -> String {
    revocation_journal::reference::keyed_reference(TEST_MARKER_KEY, credential.expose())
}

#[cfg(any(windows, target_os = "linux"))]
const TEST_MARKER_KEY: &[u8; 64] =
    b"0000000000000000000000000000000000000000000000000000000000000000";

#[cfg(any(windows, target_os = "linux"))]
fn legacy_reference(credential: &DeviceCredential) -> String {
    sha2::Sha256::digest(credential.expose().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(any(windows, target_os = "linux"))]
struct RevocationVaults(Mutex<std::collections::HashMap<String, Arc<Vault>>>);

#[cfg(any(windows, target_os = "linux"))]
impl Default for RevocationVaults {
    fn default() -> Self {
        let mut entries = std::collections::HashMap::new();
        entries.insert(
            revocation_journal::reference::KEY_REFERENCE.to_owned(),
            Arc::new(Vault {
                bytes: Mutex::new(Some(TEST_MARKER_KEY.to_vec())),
                ..Vault::default()
            }),
        );
        Self(Mutex::new(entries))
    }
}

#[cfg(any(windows, target_os = "linux"))]
impl RevocationVaults {
    fn entry(&self, reference: &str) -> Arc<Vault> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(reference.to_owned())
            .or_default()
            .clone()
    }

    #[cfg(target_os = "linux")]
    fn for_credential(&self, credential: &DeviceCredential) -> Arc<Vault> {
        self.entry(&reference(credential))
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn assert_revocation_request(
    server: &Server,
    credential: &DeviceCredential,
    index: usize,
) -> TestResult {
    let requests = server.requests.lock().map_err(|_| "requests")?;
    assert_eq!(requests.len(), index + 1);
    assert!(requests[index].contains("/device-sessions/revoke"));
    assert!(requests[index].contains(&format!("OterynDevice {}", credential.expose())));
    Ok(())
}

#[cfg(windows)]
#[test]
fn v2_migration_retries_failed_vault_deletion_after_restart() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let vaults = Arc::new(RevocationVaults::default());
            let journal = || {
                let vaults = vaults.clone();
                Arc::new(revocation_journal::Journal::with_vault(
                    Some(folder.path().into()),
                    Arc::new(move |reference| vaults.entry(reference)),
                ))
            };
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            let digest = legacy_reference(&credential);
            let old = folder.path().join(format!("revoke-credential-{digest}"));
            let retired = folder.path().join(format!("retired-revocation-{digest}"));
            let keyed = revocation_journal::reference::keyed_reference(
                TEST_MARKER_KEY,
                credential.expose(),
            );
            let new = folder.path().join(format!("revoke-credential-{keyed}"));
            let item = vaults.entry(&digest);
            vault::Vault::write(item.as_ref(), credential.expose().as_bytes())
                .map_err(std::io::Error::other)?;
            crate::atomic_file::publish_durable(&old, digest.as_bytes())?;
            crate::atomic_file::fail_durable_rename_to(&new);
            let no_replay = Server::start(vec![]).await?;
            assert!(journal().replay(&no_replay.client, &[]).await.is_err());
            assert!(old.is_file());
            assert!(!new.exists());
            assert!(!retired.exists());
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_some()
            );
            no_replay.finish().await?;

            item.denied_deletes.store(1, Ordering::Relaxed);
            let refused = Server::start(vec![(503, Vec::new())]).await?;
            assert!(journal().replay(&refused.client, &[]).await.is_err());
            assert!(retired.is_file());
            assert!(!old.exists());
            assert_eq!(std::fs::read_to_string(&new)?, keyed);
            assert_revocation_request(&refused, &credential, 0)?;
            refused.finish().await?;

            let accepted = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            journal().replay(&accepted.client, &[]).await?;
            assert_revocation_request(&accepted, &credential, 0)?;
            assert!(!retired.exists());
            assert!(!new.exists());
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            accepted.finish().await
        })
}

#[cfg(target_os = "linux")]
fn login_with_revocation_vault(
    folder: &std::path::Path,
    vault: &Arc<Vault>,
    revocations: &Arc<RevocationVaults>,
) -> DeviceLogin {
    let resolve = revocations.clone();
    DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        storage_notice: Arc::default(),
        journal: Arc::new(
            revocation_journal::Journal::with_vault(
                Some(folder.into()),
                Arc::new(move |reference| resolve.entry(reference)),
            )
            .with_remembered_vault(vault.clone()),
        ),
        vault: vault.clone(),
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder.into()),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_interrupted_ticket_rotation_still_revokes_predecessor_after_restart() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let folder = tempfile::tempdir()?;
        let vault = Arc::new(Vault::default());
        let revocations = Arc::new(RevocationVaults::default());
        let previous = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
        let predecessor = &previous.device_credential;
        let first = login_with_revocation_vault(folder.path(), &vault, &revocations);
        first.journal.stage_rotation(&previous)?;
        drop(first);

        let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
        let restarted = login_with_revocation_vault(folder.path(), &vault, &revocations);
        let attempt = restarted
            .begin(
                &server.client,
                MiscellaneousPreferences::default(),
                CancellationToken::new(),
            )
            .await?
            .ok_or("attempt after replay")?;
        assert!(!attempt.has_session());
        assert_revocation_request(&server, predecessor, 0)?;
        assert!(!marker_path(folder.path(), predecessor).exists());
        assert!(
            vault::Vault::read(revocations.for_credential(predecessor).as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        server.finish().await
    })
}

#[cfg(target_os = "linux")]
#[test]
fn linux_edited_rotation_marker_cannot_suppress_revocation() -> TestResult {
    enum Remembered {
        Predecessor,
        OtherFamily,
        Unreadable,
        Expired,
    }

    tokio::runtime::Runtime::new()?.block_on(async {
        for (content, remembered) in [
            (b"\ncommitted".as_slice(), Remembered::Predecessor),
            (b"garbage", Remembered::OtherFamily),
            (b"\xff", Remembered::Unreadable),
            (b"", Remembered::Expired),
        ] {
            let folder = tempfile::tempdir()?;
            let vault = Arc::new(Vault::default());
            let revocations = Arc::new(RevocationVaults::default());
            let previous = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let predecessor = &previous.device_credential;
            let first = login_with_revocation_vault(folder.path(), &vault, &revocations);
            first.journal.stage_rotation(&previous)?;
            drop(first);
            let marker = marker_path(folder.path(), predecessor);
            if matches!(remembered, Remembered::Predecessor) {
                let mut forged = std::fs::read(&marker)?;
                forged.extend_from_slice(content);
                std::fs::write(&marker, forged)?;
            } else {
                std::fs::write(&marker, content)?;
            }

            let mut session = previous.clone();
            if !matches!(remembered, Remembered::Predecessor) {
                session.device_credential =
                    DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
            }
            match remembered {
                Remembered::Predecessor => {}
                Remembered::OtherFamily => {
                    session.family_id = "00000000-0000-4000-8000-000000000001".into();
                }
                Remembered::Unreadable => vault.unreadable.store(true, Ordering::Relaxed),
                Remembered::Expired => session.idle_expires_at = now()?,
            }
            vault::Vault::write(vault.as_ref(), &session.vault_bytes()?)
                .map_err(std::io::Error::other)?;

            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let restarted = login_with_revocation_vault(folder.path(), &vault, &revocations);
            let _ = restarted
                .begin(
                    &server.client,
                    MiscellaneousPreferences {
                        stay_logged_in: true,
                        remember_device: true,
                        ..Default::default()
                    },
                    CancellationToken::new(),
                )
                .await?;
            assert_revocation_request(&server, predecessor, 0)?;
            assert!(!marker.exists());
            server.finish().await?;
        }
        Ok(())
    })
}

#[test]
fn failed_vault_delete_still_revokes_and_never_reuses_the_session() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let vault = Arc::new(Vault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            vault.denied_deletes.store(1, Ordering::Relaxed);
            let login = DeviceLogin {
                enabled: true,
                forget_requested: Default::default(),
                #[cfg(target_os = "linux")]
                storage_notice: Arc::default(),
                journal: super::test_server::journal(None),
                vault,
                commerce: Default::default(),
                state: Default::default(),
                folder: None,
            };
            let attempt = login
                .begin(
                    &server.client,
                    MiscellaneousPreferences {
                        stay_logged_in: false,
                        remember_device: false,
                        ..Default::default()
                    },
                    CancellationToken::new(),
                )
                .await?;
            assert!(!attempt.is_some_and(|attempt| attempt.has_session()));
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            server.finish().await
        })
}

#[test]
fn sign_out_retries_every_pending_family() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::start(vec![
                (500, Vec::new()),
                (200, fixture("revoke-response.json")?),
                (200, fixture("revoke-response.json")?),
            ])
            .await?;
            let vault = Arc::new(Vault::default());
            let first = enrollment_response()?;
            let mut second: serde_json::Value = serde_json::from_slice(&first)?;
            let second_credential = format!("otd1.{}E", "A".repeat(42));
            second["device_credential"] = second_credential.clone().into();
            vault::Vault::write(vault.as_ref(), &first).map_err(std::io::Error::other)?;
            let login = DeviceLogin {
                enabled: true,
                forget_requested: Default::default(),
                #[cfg(target_os = "linux")]
                storage_notice: Arc::default(),
                journal: super::test_server::journal(None),
                vault: vault.clone(),
                commerce: Default::default(),
                state: Default::default(),
                folder: None,
            };
            assert!(login.sign_out(&server.client).await.is_err());
            vault::Vault::write(vault.as_ref(), &serde_json::to_vec(&second)?)
                .map_err(std::io::Error::other)?;
            login.sign_out(&server.client).await?;
            let requests = server.requests.lock().map_err(|_| "requests")?.clone();
            assert_eq!(requests.len(), 3);
            let original = DeviceSession::from_vault(&first, now()?)?;
            assert!(
                requests[1..]
                    .iter()
                    .any(|request| request.contains(original.device_credential.expose()))
            );
            assert!(
                requests[1..]
                    .iter()
                    .any(|request| request.contains(&second_credential))
            );
            server.finish().await
        })
}

#[cfg(target_os = "linux")]
#[test]
fn credential_lock_releases_with_inherited_descriptor() -> TestResult {
    use std::{
        io::BufRead,
        process::{Command, Stdio},
    };

    let folder = tempfile::tempdir()?;
    let login = login_with_revocation_vault(
        folder.path(),
        &Arc::new(Vault::default()),
        &Arc::new(RevocationVaults::default()),
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let guard = login.lock_credential().await?.ok_or("credential lock")?;
            let mut child = Command::new("sh")
                .args(["-c", "echo ready; exec sleep 60"])
                .stdin(Stdio::from(guard.try_clone()?))
                .stdout(Stdio::piped())
                .spawn()?;
            let result = async {
                let mut ready = String::new();
                std::io::BufReader::new(child.stdout.take().ok_or("child stdout")?)
                    .read_line(&mut ready)?;
                assert_eq!(ready.trim(), "ready");
                drop(guard);
                drop(login.lock_credential().await?.ok_or("credential lock")?);
                Ok(())
            }
            .await;
            child.kill()?;
            child.wait()?;
            result
        })
}

#[cfg(target_os = "linux")]
#[test]
fn credential_fifo_is_rejected_within_the_lock_deadline() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("credential.lock");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()?
            .success()
    );
    let login = DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        #[cfg(target_os = "linux")]
        storage_notice: Arc::default(),
        journal: super::test_server::journal(Some(folder.path().into())),
        vault: Arc::new(Vault::default()),
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder.path().into()),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), login.lock_credential()).await
    });
    // A regression can leave a blocking open in the pool. A temporary reader
    // releases it without an unbounded join during test teardown.
    let _unblock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    assert!(result?.is_err());
    Ok(())
}

#[test]
fn queued_revocation_survives_shutdown_before_the_worker_runs() -> TestResult {
    let folder = tempfile::tempdir()?;
    let vault = Arc::new(Vault::default());
    vault::Vault::write(vault.as_ref(), &enrollment_response()?).map_err(std::io::Error::other)?;
    let login = || DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        #[cfg(target_os = "linux")]
        storage_notice: Arc::default(),
        journal: super::test_server::journal(Some(folder.path().into())),
        vault: vault.clone(),
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder.path().into()),
    };
    let first = Arc::new(login());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let held = runtime.block_on(first.state.clone().lock_owned());
    let attempted = runtime.block_on(async {
        let server = Server::start(Vec::new()).await?;
        first.block_remembered()?;
        let first = first.clone();
        Ok::<_, Box<dyn std::error::Error>>(tokio::spawn(async move {
            first.finish_sign_out(&server.client).await
        }))
    })?;
    let marker = folder.path().join("revoke.pending");
    assert!(marker.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&marker)?.permissions().mode() & 0o777,
            0o600
        );
    }
    drop(runtime);
    assert!(attempted.is_finished());
    drop(held);
    assert!(
        vault::Vault::read(vault.as_ref())
            .map_err(std::io::Error::other)?
            .is_some()
    );

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let restarted = login();
            let attempt = restarted
                .begin(
                    &server.client,
                    MiscellaneousPreferences {
                        stay_logged_in: true,
                        remember_device: true,
                        ..Default::default()
                    },
                    CancellationToken::new(),
                )
                .await?
                .ok_or("device attempt")?;
            assert!(
                !attempt.has_session(),
                "an unprocessed sign-out must fence remembered admission"
            );
            assert!(
                vault::Vault::read(vault.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!marker.exists());
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            server.finish().await
        })
}

#[test]
fn rejected_platform_revocation_is_retried_after_restart() -> TestResult {
    let folder = tempfile::tempdir()?;
    let vault = Arc::new(Vault::default());
    let enrolled = enrollment_response()?;
    vault::Vault::write(vault.as_ref(), &enrolled).map_err(std::io::Error::other)?;
    let login = || DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        #[cfg(target_os = "linux")]
        storage_notice: Arc::default(),
        journal: super::test_server::journal(Some(folder.path().into())),
        vault: vault.clone(),
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder.path().into()),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let failed = Server::start(vec![(500, Vec::new())]).await?;
            assert!(login().sign_out(&failed.client).await.is_err());
            failed.finish().await?;
            assert!(folder.path().join("revoke.pending").is_file());

            let restored = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let attempt = login()
                .begin(
                    &restored.client,
                    MiscellaneousPreferences {
                        stay_logged_in: true,
                        remember_device: true,
                        ..Default::default()
                    },
                    CancellationToken::new(),
                )
                .await?;
            assert!(!attempt.is_some_and(|attempt| attempt.has_session()));
            let credential = DeviceSession::from_vault(&enrolled, now()?)?.device_credential;
            assert!(
                restored
                    .requests
                    .lock()
                    .map_err(|_| "requests")?
                    .iter()
                    .any(|request| request.contains(credential.expose()))
            );
            assert!(!folder.path().join("revoke.pending").exists());
            restored.finish().await
        })
}

#[test]
fn review_3376_exit_after_active_vault_clear_replays_without_token_in_marker() -> TestResult {
    let folder = tempfile::tempdir()?;
    let vault = Arc::new(Vault::default());
    let enrolled = enrollment_response()?;
    vault::Vault::write(vault.as_ref(), &enrolled).map_err(std::io::Error::other)?;
    let login = || DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        #[cfg(target_os = "linux")]
        storage_notice: Arc::default(),
        journal: super::test_server::journal(Some(folder.path().into())),
        vault: vault.clone(),
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder.path().into()),
    };
    let credential = DeviceSession::from_vault(&enrolled, now()?)?.device_credential;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (_release, blocked) = tokio::sync::oneshot::channel();
    let attempt = runtime.block_on(async {
        let server =
            Server::start_with_blocked_ack(fixture("revoke-response.json")?, blocked).await?;
        let request_received = server.request_received.clone();
        let first = login();
        let attempt = tokio::spawn(async move { first.sign_out(&server.client).await });
        tokio::time::timeout(REQUEST_ARRIVAL_TIMEOUT, request_received.notified()).await?;
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        assert!(folder.path().join("revoke.pending").exists());
        for file in std::fs::read_dir(folder.path())? {
            let bytes = std::fs::read(file?.path())?;
            assert!(
                !bytes
                    .windows(credential.expose().len())
                    .any(|window| window == credential.expose().as_bytes())
            );
        }
        Ok::<_, Box<dyn std::error::Error>>(attempt)
    })?;
    drop(runtime);
    assert!(attempt.is_finished());
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            drop(
                login()
                    .begin(
                        &server.client,
                        MiscellaneousPreferences::default(),
                        CancellationToken::new(),
                    )
                    .await?,
            );
            assert!(
                server
                    .requests
                    .lock()
                    .map_err(|_| "requests")?
                    .iter()
                    .any(|request| request.contains(credential.expose()))
            );
            assert!(!folder.path().join("revoke.pending").exists());
            server.finish().await
        })
}

#[test]
fn c2a_cancel_during_begin_preserves_family_for_retry() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let folder = tempfile::tempdir()?;
        let vault = Arc::new(Vault::default());
        vault::Vault::write(vault.as_ref(), &enrollment_response()?)
            .map_err(std::io::Error::other)?;
        let login = || DeviceLogin {
            commerce: Default::default(),
            enabled: true,
            forget_requested: Default::default(),
            #[cfg(target_os = "linux")]
            storage_notice: Arc::default(),
            journal: test_server::journal(Some(folder.path().into())),
            vault: vault.clone(),
            state: Default::default(),
            folder: Some(folder.path().into()),
        };
        let cancelled = CancellationToken::new();
        let failed = Server::start(vec![(500, Vec::new())]).await?;
        let options = MiscellaneousPreferences {
            stay_logged_in: true,
            remember_device: true,
            ..Default::default()
        };
        {
            let first = login();
            let held = first.state.lock().await;
            let attempt = first.begin(&failed.client, options, cancelled.clone());
            tokio::pin!(attempt);
            tokio::select! {
                biased;
                _ = &mut attempt => return Err("begin bypassed the credential guard".into()),
                () = tokio::task::yield_now() => cancelled.cancel(),
            }
            drop(held);
            assert!(attempt.await.is_err());
        }
        failed.finish().await?;
        let replay = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
        drop(
            login()
                .begin(&replay.client, options, CancellationToken::new())
                .await?,
        );
        assert_eq!(replay.requests.lock().map_err(|_| "requests")?.len(), 1);
        replay.finish().await
    })
}

#[cfg(windows)]
#[test]
fn round3_fixed_windows_slot_recovers_interrupted_publication_and_acknowledgement() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let vaults = Arc::new(RevocationVaults::default());
            let journal = || {
                let vaults = vaults.clone();
                Arc::new(revocation_journal::Journal::with_vault(
                    Some(folder.path().into()),
                    Arc::new(move |reference| vaults.entry(reference)),
                ))
            };
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            let keyed = revocation_journal::reference::keyed_reference(
                TEST_MARKER_KEY,
                credential.expose(),
            );
            let marker = folder.path().join(format!("revoke-credential-{keyed}"));
            let retired = folder.path().join(format!("retired-revocation-{keyed}"));
            let item = vaults.entry(&keyed);

            crate::atomic_file::fail_durable_rename_to(&marker);
            assert!(journal().stage(&credential).is_err());
            assert!(!marker.exists());
            assert!(retired.is_file());
            let idle = Server::start(vec![]).await?;
            journal().replay(&idle.client, &[]).await?;
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!retired.exists());

            journal().stage(&credential)?;
            item.denied_deletes.store(1, Ordering::Relaxed);
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            assert!(journal().replay(&server.client, &[]).await.is_err());
            assert_revocation_request(&server, &credential, 0)?;
            assert!(!marker.exists());
            assert!(retired.is_file());
            server.finish().await?;
            journal().replay(&idle.client, &[]).await?;
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!retired.exists());
            idle.finish().await
        })
}
