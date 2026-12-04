use super::*;

#[test]
fn linux_auto_sign_out_recovers_before_replaying_the_remembered_credential() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(recover_auto_sign_out(200))?;
    runtime.block_on(recover_auto_sign_out(401))
}

async fn recover_auto_sign_out(status: u16) -> TestResult {
    let root = tempfile::tempdir()?;
    let remembered = Arc::new(Vault::default());
    let entries = Arc::new(RevocationVaults::default());
    let enrolled = enrollment_response()?;
    let credential = DeviceSession::from_vault(&enrolled, now()?)?.device_credential;
    vault::Vault::write(remembered.as_ref(), &enrolled).map_err(std::io::Error::other)?;
    let login = || login_with_revocation_vault(root.path(), &remembered, &entries);
    let first = login();
    remembered.denied_deletes.store(1, Ordering::Relaxed);
    let interrupted = Server::start(vec![(503, Vec::new())]).await?;
    assert!(
        first
            .begin(
                &interrupted.client,
                MiscellaneousPreferences::default(),
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    assert!(marker_path(root.path(), &credential).is_file());
    assert_eq!(
        vault::Vault::read(remembered.as_ref()).map_err(std::io::Error::other)?,
        Some(enrolled)
    );
    drop(first);

    let restarted = login();
    let replies = if status == 200 {
        vec![(200, fixture("revoke-response.json")?), (401, Vec::new())]
    } else {
        // The previous process may already have reached the server.
        vec![(401, Vec::new())]
    };
    let server = Server::start(replies).await?;
    let next = restarted
        .begin(
            &server.client,
            MiscellaneousPreferences::default(),
            CancellationToken::new(),
        )
        .await;
    assert_revocation_request(&server, &credential, 0)?;
    assert!(!next?.ok_or("attempt after recovery")?.has_session());
    assert!(!restarted.revocation_pending()?);
    assert!(!marker_path(root.path(), &credential).exists());
    Ok(())
}

#[test]
fn linux_sign_out_repairs_an_unreadable_journal_entry_before_revoke() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let root = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let entries = Arc::new(RevocationVaults::default());
            let enrolled = enrollment_response()?;
            let credential = DeviceSession::from_vault(&enrolled, now()?)?.device_credential;
            vault::Vault::write(remembered.as_ref(), &enrolled).map_err(std::io::Error::other)?;
            let login = || login_with_revocation_vault(root.path(), &remembered, &entries);
            let first = login();
            first.journal.stage(&credential)?;
            entries
                .for_credential(&credential)
                .unreadable
                .store(true, Ordering::Relaxed);
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let result = first.sign_out(&server.client).await;
            assert_revocation_request(&server, &credential, 0)?;
            assert!(
                !first.revocation_pending()?,
                "acknowledged revoke left a pending fence"
            );
            assert!(!marker_path(root.path(), &credential).exists());
            result?;
            server.finish().await?;

            let no_requests = Server::start(vec![]).await?;
            let next = login()
                .begin(
                    &no_requests.client,
                    MiscellaneousPreferences::default(),
                    CancellationToken::new(),
                )
                .await?;
            assert!(!next.ok_or("attempt after sign-out")?.has_session());
            assert!(
                no_requests
                    .requests
                    .lock()
                    .map_err(|_| "requests")?
                    .is_empty()
            );
            no_requests.finish().await
        })
}

#[test]
fn linux_recovery_finishes_a_legacy_alias_after_remote_ack() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            for status in [401, 404] {
                let root = tempfile::tempdir()?;
                let remembered = Arc::new(Vault::default());
                let entries = Arc::new(RevocationVaults::default());
                let login = login_with_revocation_vault(root.path(), &remembered, &entries);
                let credential =
                    DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
                login.block_remembered()?;
                let legacy = format!("sign-out-{}", legacy_reference(&credential));
                let marker = root.path().join(format!("revoke-credential-{legacy}"));
                vault::Vault::write(
                    entries.entry(&legacy).as_ref(),
                    credential.expose().as_bytes(),
                )
                .map_err(std::io::Error::other)?;
                // Old cleanup unlinked the canonical marker before this alias.
                std::fs::write(&marker, &legacy)?;
                let server = Server::start(vec![(status, Vec::new())]).await?;
                let next = login
                    .begin(
                        &server.client,
                        MiscellaneousPreferences::default(),
                        CancellationToken::new(),
                    )
                    .await?;
                assert_revocation_request(&server, &credential, 0)?;
                assert!(
                    !login.revocation_pending()?,
                    "terminal response {status} left a pending fence"
                );
                assert!(!next.ok_or("attempt after legacy cleanup")?.has_session());
                assert!(!marker.exists());
                assert!(!marker_path(root.path(), &credential).exists());
                assert!(
                    vault::Vault::read(entries.entry(&legacy).as_ref())
                        .map_err(std::io::Error::other)?
                        .is_none()
                );
                server.finish().await?;
            }
            Ok(())
        })
}

#[derive(Default)]
struct HeldWrite {
    vault: Vault,
    gate: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

impl vault::Vault for HeldWrite {
    fn available(&self) -> bool {
        true
    }
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        self.vault.read()
    }
    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        if let Some((ready, release)) = self.gate.lock().map_err(|_| "write gate")?.take() {
            ready.send(()).map_err(|_| "write readiness")?;
            release
                .recv_timeout(Duration::from_secs(3))
                .map_err(|_| "write gate timed out")?;
        }
        self.vault.write(bytes)
    }
    fn clear(&self) -> Result<(), String> {
        self.vault.clear()
    }
}

#[test]
fn linux_process_sign_out_queues_during_another_journal_keyring_write() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let root = tempfile::tempdir()?;
            let gated = Arc::new(HeldWrite::default());
            let (ready, written) = std::sync::mpsc::channel();
            let (release, gate) = std::sync::mpsc::channel();
            *gated.gate.lock().map_err(|_| "write gate")? = Some((ready, gate));
            let mut session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let prior = session.device_credential.clone();
            let prior_digest = reference(&prior);
            session.device_credential =
                DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
            let entries = Arc::new(RevocationVaults::default());
            let shared_entries = entries.clone();
            let resolve = Arc::new(move |slot: &str| -> Arc<dyn vault::Vault> {
                if slot.starts_with(&prior_digest) {
                    gated.clone()
                } else {
                    shared_entries.entry(slot)
                }
            });
            let first =
                revocation_journal::Journal::with_vault(Some(root.path().into()), resolve.clone());
            let worker_credential = prior.clone();
            let worker = tokio::task::spawn_blocking(move || {
                first.stage_sign_out(&[worker_credential], None)
            });
            written.recv_timeout(Duration::from_secs(2))?;

            let mut login =
                login_with_revocation_vault(root.path(), &Arc::new(Vault::default()), &entries);
            login.journal = Arc::new(revocation_journal::Journal::with_vault(
                Some(root.path().into()),
                resolve,
            ));
            login
                .journal
                .observe_process_credential(Some(&session.device_credential))?;
            login.state.lock().await.session = Some(session.clone());
            let result = login.block_remembered();
            release.send(())?;
            worker.await??;
            result?;
            assert!(marker_path(root.path(), &session.device_credential).is_file());
            let server = Server::start(vec![
                (200, fixture("revoke-response.json")?),
                (200, fixture("revoke-response.json")?),
            ])
            .await?;
            login.finish_sign_out(&server.client).await?;
            assert!(login.state.lock().await.session.is_none());
            assert!(!login.revocation_pending()?);
            {
                let requests = server.requests.lock().map_err(|_| "requests")?;
                assert_eq!(requests.len(), 2);
                for credential in [&prior, &session.device_credential] {
                    assert_eq!(
                        requests
                            .iter()
                            .filter(|request| request.contains(credential.expose()))
                            .count(),
                        1
                    );
                    assert!(!marker_path(root.path(), credential).exists());
                }
            }
            server.finish().await
        })
}

#[test]
fn linux_replays_pending_keyring_delete_after_restart() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let entries = Arc::new(RevocationVaults::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let first = login();
            let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let item = entries.for_credential(&session.device_credential);
            first.journal.stage_rotation(&session)?;
            item.denied_deletes.store(1, Ordering::Relaxed);
            first.journal.discard_family(&session.family_id, None);
            let retired = folder.path().join(format!(
                "retired-revocation-{}",
                reference(&session.device_credential)
            ));
            assert!(retired.is_file());
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_some()
            );
            drop(first);

            let server = Server::start(vec![]).await?;
            login().journal.replay(&server.client, &[]).await?;
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!retired.exists());
            server.finish().await
        })
}

#[test]
fn linux_new_revocation_marker_has_versioned_keyed_name() -> TestResult {
    let credential = DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
    let mut keys = Vec::new();
    let mut markers = Vec::new();
    for _ in 0..2 {
        let folder = tempfile::tempdir()?;
        let entries = Arc::new(RevocationVaults(Mutex::default()));
        let login =
            login_with_revocation_vault(folder.path(), &Arc::new(Vault::default()), &entries);
        login.journal.stage(&credential)?;
        let key: [u8; 64] = vault::Vault::read(
            entries
                .entry(revocation_journal::reference::KEY_REFERENCE)
                .as_ref(),
        )
        .map_err(std::io::Error::other)?
        .ok_or("missing marker key")?
        .try_into()
        .map_err(|_| "invalid marker key")?;
        let marker = revocation_journal::reference::keyed_reference(&key, credential.expose());
        assert!(marker.starts_with("v3-"));
        assert!(
            folder
                .path()
                .join(format!("revoke-credential-{marker}"))
                .is_file()
        );
        assert!(
            !folder
                .path()
                .join(format!(
                    "revoke-credential-{}",
                    legacy_reference(&credential)
                ))
                .exists()
        );
        keys.push(key);
        markers.push(marker);
    }
    assert_ne!(keys[0], keys[1]);
    assert_ne!(markers[0], markers[1]);
    Ok(())
}

#[test]
fn linux_v2_marker_migrates_before_replay_acknowledgment() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let entries = Arc::new(RevocationVaults::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            let digest = legacy_reference(&credential);
            let old_marker = folder.path().join(format!("revoke-credential-{digest}"));
            let old_slot = format!("{digest}.{}", "a".repeat(32));
            vault::Vault::write(
                entries.entry(&old_slot).as_ref(),
                credential.expose().as_bytes(),
            )
            .map_err(std::io::Error::other)?;
            crate::atomic_file::publish_durable(&old_marker, old_slot.as_bytes())?;

            let refused = Server::start(vec![(503, Vec::new())]).await?;
            assert!(login().journal.replay(&refused.client, &[]).await.is_err());
            assert_revocation_request(&refused, &credential, 0)?;
            refused.finish().await?;
            assert!(!old_marker.exists());
            assert!(marker_path(folder.path(), &credential).is_file());

            let acknowledged = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            login().journal.replay(&acknowledged.client, &[]).await?;
            assert_revocation_request(&acknowledged, &credential, 0)?;
            assert!(!marker_path(folder.path(), &credential).exists());
            assert!(
                vault::Vault::read(entries.entry(&old_slot).as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            acknowledged.finish().await
        })
}
