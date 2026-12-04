use super::*;

#[test]
fn linux_sign_out_journals_while_retired_keyring_clear_holds_lock() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let revocations = Arc::new(RevocationVaults::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &revocations);
            let first = login();
            let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let item = revocations.for_credential(&session.device_credential);
            first.journal.stage_rotation(&session)?;
            item.denied_deletes.store(1, Ordering::Relaxed);
            first.journal.discard_family(&session.family_id, None);
            vault::Vault::write(remembered.as_ref(), &session.vault_bytes()?)
                .map_err(std::io::Error::other)?;

            let (release, gate) = std::sync::mpsc::channel();
            *item.clear_gate.lock().map_err(|_| "clear gate")? = Some(gate);
            let (entered, clearing) = tokio::sync::oneshot::channel();
            *item.clear_entered.lock().map_err(|_| "clear entered")? = Some(entered);
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            assert!(!marker_path(folder.path(), &session.device_credential).exists());
            {
                let replay = first.journal.replay(&server.client, &[]);
                tokio::pin!(replay);
                tokio::time::timeout(Duration::from_secs(2), async {
                    tokio::select! {
                        ready = clearing => ready.map_err(|_| "worker left the keyring clear"),
                        _ = &mut replay => Err("replay returned before the worker entered the keyring clear"),
                    }
                })
                .await
                .map_err(|_| "2 s worker-entry watchdog elapsed")??;
                // Dropping replay after the handshake leaves the blocking clear
                // running, just as when begin drops replay at its deadline.
            }

            let deadline = tokio::time::Instant::now() + attempt::RECOVERY_REVOCATION_TIMEOUT;
            let timed_out = first.begin(&server.client, MiscellaneousPreferences::default(), CancellationToken::new()).await?;
            assert!(timed_out.is_none());
            assert!(tokio::time::Instant::now() >= deadline);

            let lock_path = folder.path().join("revocations");
            let assert_worker_holds_lock = || {
                let error = crate::atomic_file::try_lock(&lock_path).err().ok_or("worker released lock")?;
                assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            assert_worker_holds_lock()?;
            // The worker signaled that it entered the clear, and we still own
            // its release gate. Sign-out must finish while it holds the lock.
            let Ok(result) = tokio::time::timeout(
                Duration::from_secs(2),
                first.sign_out(&server.client),
            ).await else {
                drop(release);
                return Err("sign-out deadlock guard elapsed".into());
            };
            assert_revocation_request(&server, &session.device_credential, 0)?;
            assert_eq!(result?, SignOutOutcome::DurableReplayDeferred);
            assert_worker_holds_lock()?;
            assert!(
                vault::Vault::read(remembered.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!first.revocation_pending()?);
            assert!(!marker_path(folder.path(), &session.device_credential).exists());
            let reference = reference(&session.device_credential);
            let retired = folder.path().join(format!("retired-revocation-{reference}"));
            assert!(retired.is_file());
            let mut retired_slots = std::fs::read_dir(folder.path())?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter_map(|name| {
                    let name = name.to_str()?.strip_prefix("retired-revocation-")?;
                    name.strip_prefix(&reference)?.starts_with('.').then(|| name.to_owned())
                });
            let active_slot = retired_slots.next().ok_or("acknowledged active slot")?;
            assert!(retired_slots.next().is_none());
            assert_eq!(
                vault::Vault::read(revocations.entry(&active_slot).as_ref())
                    .map_err(std::io::Error::other)?,
                Some(format!("{} {}", session.device_credential.expose(), session.family_id).into_bytes())
            );
            server.finish().await?;

            release.send(())?;
            drop(tokio::task::spawn_blocking(move || crate::atomic_file::lock(&lock_path)).await??);
            let retry = Server::start(vec![]).await?;
            let restarted = login();
            let next = restarted
                .begin(&retry.client, MiscellaneousPreferences::default(), CancellationToken::new())
                .await?
                .ok_or("attempt after restart")?;
            assert!(!next.has_session());
            assert!(!restarted.revocation_pending()?);
            assert!(!retired.exists());
            assert!(
                vault::Vault::read(item.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(!folder.path().join(format!("retired-revocation-{active_slot}")).exists());
            assert!(
                vault::Vault::read(revocations.entry(&active_slot).as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            retry.finish().await
        })
}

#[test]
fn linux_recovery_reuses_intent_after_crash_before_vault_clear() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(recover_after_interrupted_sign_out(true))?;
    runtime.block_on(recover_after_interrupted_sign_out(false))
}

async fn recover_after_interrupted_sign_out(begin_first: bool) -> TestResult {
    let folder = tempfile::tempdir()?;
    let remembered = Arc::new(Vault::default());
    let revocations = Arc::new(RevocationVaults::default());
    let login = || login_with_revocation_vault(folder.path(), &remembered, &revocations);
    let first = login();
    let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
    let credential = &session.device_credential;
    let bytes = session.vault_bytes()?;
    vault::Vault::write(remembered.as_ref(), &bytes).map_err(std::io::Error::other)?;
    first.block_remembered()?;
    {
        let _held = crate::atomic_file::try_lock(&folder.path().join("revocations"))?;
        first
            .journal
            .stage_sign_out(std::slice::from_ref(credential), None)?;
    }
    let marker = marker_path(folder.path(), credential);
    let slot = std::fs::read_to_string(&marker)?;
    assert!(slot.starts_with(&format!("{}.", reference(credential))));
    assert!(
        !folder
            .path()
            .join(format!(
                "revoke-credential-sign-out-{}",
                legacy_reference(credential)
            ))
            .exists()
    );
    assert_eq!(
        vault::Vault::read(remembered.as_ref()).map_err(std::io::Error::other)?,
        Some(bytes)
    );
    drop(first);

    let restarted = login();
    let server = server_rejecting_duplicate_revoke().await?;
    let begin = || {
        restarted.begin(
            &server.client,
            MiscellaneousPreferences::default(),
            CancellationToken::new(),
        )
    };
    if begin_first {
        let next = begin().await?;
        assert_revocation_request(&server, credential, 0)?;
        assert!(!next.ok_or("attempt after recovery")?.has_session());
        restarted.sign_out(&server.client).await?;
    } else {
        let result = restarted.sign_out(&server.client).await;
        assert_revocation_request(&server, credential, 0)?;
        result?;
        assert!(
            !begin()
                .await?
                .ok_or("attempt after sign-out")?
                .has_session()
        );
    }

    assert_revocation_request(&server, credential, 0)?;
    assert!(!restarted.revocation_pending()?);
    assert!(
        vault::Vault::read(remembered.as_ref())
            .map_err(std::io::Error::other)?
            .is_none()
    );
    assert!(
        vault::Vault::read(revocations.entry(&slot).as_ref())
            .map_err(std::io::Error::other)?
            .is_none()
    );
    assert_slots_cleared(folder.path(), &revocations, credential)
}

#[test]
fn linux_replay_acknowledges_both_slots_with_one_revoke() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let revocations = Arc::new(RevocationVaults::default());
            let login = login_with_revocation_vault(
                folder.path(),
                &Arc::new(Vault::default()),
                &revocations,
            );
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            let digest = legacy_reference(&credential);
            let legacy = format!("sign-out-{digest}");
            let legacy_marker = folder.path().join(format!("revoke-credential-{legacy}"));
            vault::Vault::write(
                revocations.entry(&legacy).as_ref(),
                credential.expose().as_bytes(),
            )
            .map_err(std::io::Error::other)?;
            std::fs::write(&legacy_marker, &legacy)?;
            // Older clients could stage the same credential in both slots.
            let old_marker = folder.path().join(format!("revoke-credential-{digest}"));
            vault::Vault::write(
                revocations.entry(&digest).as_ref(),
                credential.expose().as_bytes(),
            )
            .map_err(std::io::Error::other)?;
            std::fs::write(&old_marker, &digest)?;

            let rejected = Server::start(vec![(503, Vec::new())]).await?;
            assert!(login.journal.replay(&rejected.client, &[]).await.is_err());
            assert_revocation_request(&rejected, &credential, 0)?;
            rejected.finish().await?;
            assert!(!legacy_marker.exists());
            let canonical = marker_path(folder.path(), &credential);
            let slot = std::fs::read_to_string(&canonical)?;
            assert!(slot.starts_with(&format!("{}.", reference(&credential))));
            assert!(!old_marker.exists());
            assert_eq!(
                vault::Vault::read(revocations.entry(&slot).as_ref())
                    .map_err(std::io::Error::other)?,
                Some(credential.expose().as_bytes().to_vec())
            );

            let server = server_rejecting_duplicate_revoke().await?;
            let replay = login.journal.replay(&server.client, &[]).await;
            assert_revocation_request(&server, &credential, 0)?;
            replay?;
            assert_slots_cleared(folder.path(), &revocations, &credential)
        })
}

#[test]
fn linux_process_and_remembered_sign_out_reuse_the_existing_slot() -> TestResult {
    for fallback_first in [true, false] {
        let folder = tempfile::tempdir()?;
        let revocations = Arc::new(RevocationVaults::default());
        let login =
            login_with_revocation_vault(folder.path(), &Arc::new(Vault::default()), &revocations);
        let credential =
            DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
        login
            .journal
            .observe_process_credential(Some(&credential))?;
        let lock_path = folder.path().join("revocations");
        let canonical = marker_path(folder.path(), &credential);
        let slot;
        if fallback_first {
            {
                let _held = crate::atomic_file::try_lock(&lock_path)?;
                login
                    .journal
                    .stage_sign_out(std::slice::from_ref(&credential), None)?;
            }
            slot = std::fs::read_to_string(&canonical)?;
            assert!(login.journal.record_process_intent()?);
        } else {
            assert!(login.journal.record_process_intent()?);
            slot = std::fs::read_to_string(&canonical)?;
            let _held = crate::atomic_file::try_lock(&lock_path)?;
            login
                .journal
                .stage_sign_out(std::slice::from_ref(&credential), None)?;
        }
        assert_eq!(std::fs::read_to_string(&canonical)?, slot);
        assert_eq!(
            vault::Vault::read(revocations.entry(&slot).as_ref()).map_err(std::io::Error::other)?,
            Some(credential.expose().as_bytes().to_vec())
        );
        assert!(
            !folder
                .path()
                .join(format!(
                    "revoke-credential-sign-out-{}",
                    legacy_reference(&credential)
                ))
                .exists()
        );
    }
    Ok(())
}

async fn server_rejecting_duplicate_revoke() -> Result<Server, Box<dyn std::error::Error>> {
    Server::start(vec![
        (200, fixture("revoke-response.json")?),
        (401, Vec::new()),
    ])
    .await
}

fn assert_slots_cleared(
    folder: &std::path::Path,
    revocations: &RevocationVaults,
    credential: &DeviceCredential,
) -> TestResult {
    let digest = reference(credential);
    let legacy = legacy_reference(credential);
    let alternate = format!("sign-out-{legacy}");
    for slot in [&digest, &legacy, &alternate] {
        assert!(!folder.join(format!("revoke-credential-{slot}")).exists());
        assert!(
            vault::Vault::read(revocations.entry(slot).as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn s6_journal_acknowledged_family_restarts_with_cleanup_only() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let entries = Arc::new(RevocationVaults::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let predecessor = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let mut active = predecessor.clone();
            active.device_credential =
                DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
            login().journal.stage_rotation(&predecessor)?;
            vault::Vault::write(remembered.as_ref(), &active.vault_bytes()?)
                .map_err(std::io::Error::other)?;
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            {
                let _busy = crate::atomic_file::try_lock(&folder.path().join("revocations"))?;
                assert_eq!(
                    login().sign_out(&server.client).await?,
                    SignOutOutcome::DurableReplayDeferred
                );
                assert_revocation_request(&server, &active.device_credential, 0)?;
            }
            // Give a duplicate request a response so the request count detects it.
            let restarted = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            login().journal.replay(&restarted.client, &[]).await?;
            assert!(
                restarted
                    .requests
                    .lock()
                    .map_err(|_| "requests")?
                    .is_empty()
            );
            assert!(
                vault::Vault::read(
                    entries
                        .for_credential(&predecessor.device_credential)
                        .as_ref()
                )
                .map_err(std::io::Error::other)?
                .is_none()
            );
            server.finish().await
        })
}

#[test]
fn s6_journal_v2_and_v3_have_one_replay_owner_when_publication_is_busy() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let entries = Arc::new(RevocationVaults::default());
            let remembered = Arc::new(Vault::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            login()
                .journal
                .stage_sign_out(std::slice::from_ref(&credential), None)?;
            let digest = legacy_reference(&credential);
            let old = folder.path().join(format!("revoke-credential-{digest}"));
            let slot = format!("{digest}.{}", "a".repeat(32));
            vault::Vault::write(
                entries.entry(&slot).as_ref(),
                credential.expose().as_bytes(),
            )
            .map_err(std::io::Error::other)?;
            crate::atomic_file::publish_durable(&old, slot.as_bytes())?;

            let server = server_rejecting_duplicate_revoke().await?;
            {
                let _busy = crate::atomic_file::try_lock(&folder.path().join("revocations"))?;
                assert_eq!(
                    login().journal.replay_sign_out(&server.client).await?,
                    SignOutOutcome::DurableReplayDeferred
                );
            }
            login().journal.replay(&server.client, &[]).await?;
            assert_revocation_request(&server, &credential, 0)?;
            assert!(!old.exists());
            assert!(!marker_path(folder.path(), &credential).exists());
            Ok(())
        })
}

#[test]
fn s6_journal_interrupted_sign_out_publication_leaves_no_keyring_item() -> TestResult {
    recover_interrupted_nonce_publication(false)
}

#[test]
fn s6_journal_interrupted_v2_migration_leaves_no_keyring_item() -> TestResult {
    recover_interrupted_nonce_publication(true)
}

fn recover_interrupted_nonce_publication(migrate: bool) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let entries = Arc::new(RevocationVaults::default());
            let remembered = Arc::new(Vault::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let credential =
                DeviceSession::from_vault(&enrollment_response()?, now()?)?.device_credential;
            let marker = marker_path(folder.path(), &credential);
            let before = Server::start(vec![]).await?;
            if migrate {
                let digest = legacy_reference(&credential);
                let slot = format!("{digest}.{}", "a".repeat(32));
                vault::Vault::write(
                    entries.entry(&slot).as_ref(),
                    credential.expose().as_bytes(),
                )
                .map_err(std::io::Error::other)?;
                crate::atomic_file::publish_durable(
                    &folder.path().join(format!("revoke-credential-{digest}")),
                    slot.as_bytes(),
                )?;
            }
            crate::atomic_file::fail_durable_rename_to(&marker);
            if migrate {
                assert!(login().journal.replay(&before.client, &[]).await.is_err());
            } else {
                assert!(
                    login()
                        .journal
                        .stage_sign_out(std::slice::from_ref(&credential), None)
                        .is_err()
                );
            }
            assert!(!marker.exists());
            before.finish().await?;

            let restarted = login();
            if !migrate {
                restarted
                    .journal
                    .stage_sign_out(std::slice::from_ref(&credential), None)?;
            }
            let after = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            restarted.journal.replay(&after.client, &[]).await?;
            assert_revocation_request(&after, &credential, 0)?;
            after.finish().await?;
            for (slot, item) in entries.0.lock().map_err(|_| "entries")?.iter() {
                if slot.starts_with(&reference(&credential)) {
                    assert!(
                        vault::Vault::read(item.as_ref())
                            .map_err(std::io::Error::other)?
                            .is_none(),
                        "orphaned nonce slot after migration={migrate}"
                    );
                }
            }
            Ok(())
        })
}

#[test]
fn round3_slow_predecessor_cannot_block_active_revoke() -> TestResult {
    round3_family_sign_out(false, false, true)
}

#[test]
fn round3_slow_predecessor_cannot_block_queued_active_revoke() -> TestResult {
    round3_family_sign_out(false, true, true)
}

#[test]
fn round3_restart_after_vault_clear_revokes_only_the_active_family_member() -> TestResult {
    round3_family_sign_out(true, false, false)
}

fn round3_family_sign_out(restart: bool, queued: bool, timeout: bool) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let folder = tempfile::tempdir()?;
            let remembered = Arc::new(Vault::default());
            let entries = Arc::new(RevocationVaults::default());
            let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
            let mut predecessor = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
            let mut active = predecessor.clone();
            active.device_credential =
                DeviceCredential::parse(&format!("otd1.{}E", "A".repeat(42)))?;
            if (reference(&active.device_credential) < reference(&predecessor.device_credential)) == restart {
                std::mem::swap(&mut predecessor, &mut active);
            }
            assert_eq!(reference(&active.device_credential) < reference(&predecessor.device_credential), !restart);
            login().journal.stage_rotation(&predecessor)?;
            vault::Vault::write(remembered.as_ref(), &active.vault_bytes()?)
                .map_err(std::io::Error::other)?;
            if timeout {
                let item = entries.for_credential(&predecessor.device_credential);
                let (_release, gate) = std::sync::mpsc::channel();
                *item.read_gate.lock().map_err(|_| "read gate")? = Some(gate);
                let first = login();
                if queued {
                    first.journal.observe_process_credential(Some(&active.device_credential))?;
                    {
                        let _busy = crate::atomic_file::try_lock(&folder.path().join("revocation-intents"))?;
                        assert!(first.journal.record_process_intent()?);
                        assert!(!marker_path(folder.path(), &active.device_credential).exists());
                    }
                    first.journal.observe_process_credential(None)?;
                    first.block_remembered()?;
                }
                let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
                let outcome = first.sign_out(&server.client).await;
                assert_revocation_request(&server, &active.device_credential, 0)?;
                assert_eq!(outcome?, SignOutOutcome::DurableReplayDeferred);
                assert!(marker_path(folder.path(), &predecessor.device_credential).exists());
                server.finish().await?;
                // Retry the deferred cleanup with a readable predecessor.
                let retry = Server::start(vec![]).await?;
                login().journal.replay(&retry.client, &[]).await?;
                assert!(!marker_path(folder.path(), &predecessor.device_credential).exists());
                return retry.finish().await;
            }
            if restart {
                let (_release, blocked) = tokio::sync::oneshot::channel();
                let server =
                    Server::start_with_blocked_ack(fixture("revoke-response.json")?, blocked)
                        .await?;
                let first = login();
                let sign_out = first.sign_out(&server.client);
                tokio::pin!(sign_out);
                tokio::select! {
                    result = &mut sign_out => return Err(format!("sign-out ended before interruption: {result:?}").into()),
                    result = tokio::time::timeout(REQUEST_ARRIVAL_TIMEOUT, server.request_received.notified()) => result?,
                }
                assert!(vault::Vault::read(remembered.as_ref()).map_err(std::io::Error::other)?.is_none());
            }
            let server = server_rejecting_duplicate_revoke().await?;
            login().journal.replay(&server.client, &[]).await?;
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            assert_revocation_request(&server, &active.device_credential, 0)?;
            assert!(!marker_path(folder.path(), &predecessor.device_credential).exists());
            Ok(())
        })
}

#[test]
fn round3_interrupted_fixed_publications_are_cleaned_after_sign_out() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            for migrate in [false, true] {
                let folder = tempfile::tempdir()?;
                let entries = Arc::new(RevocationVaults::default());
                let remembered = Arc::new(Vault::default());
                let login = || login_with_revocation_vault(folder.path(), &remembered, &entries);
                let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
                let credential = &session.device_credential;
                let marker = marker_path(folder.path(), credential);
                let retired = folder
                    .path()
                    .join(format!("retired-revocation-{}", reference(credential)));
                crate::atomic_file::fail_durable_rename_to(&marker);
                let before = Server::start(vec![]).await?;
                if migrate {
                    let old = legacy_reference(credential);
                    vault::Vault::write(
                        entries.entry(&old).as_ref(),
                        credential.expose().as_bytes(),
                    )
                    .map_err(std::io::Error::other)?;
                    crate::atomic_file::publish_durable(
                        &folder.path().join(format!("revoke-credential-{old}")),
                        old.as_bytes(),
                    )?;
                    assert!(login().journal.replay(&before.client, &[]).await.is_err());
                } else {
                    assert!(login().journal.stage_rotation(&session).is_err());
                }
                before.finish().await?;
                assert!(!marker.exists());
                assert!(retired.is_file());
                let item = entries.for_credential(credential);
                assert!(
                    vault::Vault::read(item.as_ref())
                        .map_err(std::io::Error::other)?
                        .is_some()
                );
                vault::Vault::write(remembered.as_ref(), &session.vault_bytes()?)
                    .map_err(std::io::Error::other)?;
                let after = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
                assert_eq!(
                    login().sign_out(&after.client).await?,
                    SignOutOutcome::Complete
                );
                assert_revocation_request(&after, credential, 0)?;
                after.finish().await?;
                assert!(!retired.exists());
                assert!(
                    vault::Vault::read(item.as_ref())
                        .map_err(std::io::Error::other)?
                        .is_none(),
                    "fixed slot orphaned after migration={migrate}"
                );
            }
            Ok(())
        })
}
