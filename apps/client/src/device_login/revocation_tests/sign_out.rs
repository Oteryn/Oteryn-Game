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
            let server = Server::start(vec![]).await?;
            {
                let begin = first.begin(&server.client, MiscellaneousPreferences::default(), CancellationToken::new());
                tokio::pin!(begin);
                tokio::time::timeout(Duration::from_secs(2), async {
                    tokio::select! {
                        ready = clearing => ready.map_err(|_| "worker left the keyring clear"),
                        _ = &mut begin => Err("begin returned before the worker entered the keyring clear"),
                    }
                }).await??;
                assert!(begin.await?.is_none());
            }

            let lock_path = folder.path().join("revocations");
            let assert_worker_holds_lock = || {
                let error = crate::atomic_file::try_lock(&lock_path).err().ok_or("worker released lock")?;
                assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            assert_worker_holds_lock()?;
            tokio::time::timeout(Duration::from_secs(1), first.sign_out(&server.client)).await??;
            assert_worker_holds_lock()?;
            assert!(
                vault::Vault::read(remembered.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            assert!(first.revocation_pending()?);
            let markers = std::fs::read_dir(folder.path())?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with("revoke-credential-"))
                .collect::<Vec<_>>();
            assert_eq!(markers.len(), 1);
            let marker = markers[0].path();
            let reference = std::fs::read_to_string(&marker)?;
            assert_eq!(
                vault::Vault::read(revocations.entry(&reference).as_ref())
                    .map_err(std::io::Error::other)?,
                Some(session.device_credential.expose().as_bytes().to_vec())
            );
            server.finish().await?;

            release.send(())?;
            drop(tokio::task::spawn_blocking(move || crate::atomic_file::lock(&lock_path)).await??);
            let retry = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            let restarted = login();
            let next = restarted
                .begin(&retry.client, MiscellaneousPreferences::default(), CancellationToken::new())
                .await?
                .ok_or("attempt after restart")?;
            assert!(!next.has_session());
            assert!(!restarted.revocation_pending()?);
            assert_revocation_request(&retry, &session.device_credential, 0)?;
            assert!(!marker.exists());
            assert!(
                vault::Vault::read(revocations.entry(&reference).as_ref())
                    .map_err(std::io::Error::other)?
                    .is_none()
            );
            retry.finish().await
        })
}
