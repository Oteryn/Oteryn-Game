use super::*;
use std::{os::unix::fs::PermissionsExt, path::Path};

fn helper(directory: &Path, script: &str) -> TestResult {
    let tool = directory.join("secret-tool");
    std::fs::write(&tool, script)?;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn login(directory: &Path) -> DeviceLogin {
    DeviceLogin {
        vault: vault::linux_with_secret_tool(directory.join("secret-tool")),
        ..manager(Arc::new(MemoryVault::default()), directory.to_owned())
    }
}

#[test]
fn linux_store_probe_failure_enrolls_a_bound_session_with_the_same_bearer() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        helper(
            root.path(),
            r#"#!/bin/sh
case "$1" in
  lookup) exit 1 ;;
  store) printf '%s\n' "$5" >> "$0.log"; exit 1 ;;
  clear) printf '%s\n' "$4" >> "$0.log"; exit 0 ;;
esac
exit 2
"#,
        )?;
        let mut enrollment: serde_json::Value = serde_json::from_slice(&enrollment_response()?)?;
        let expires = now()? + 3600;
        enrollment["absolute_expires_at"] = expires.into();
        enrollment["idle_expires_at"] = expires.into();
        let server = Server::start(vec![
            (
                200,
                br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
            ),
            (200, serde_json::to_vec(&enrollment)?),
        ])
        .await?;
        let login = login(root.path());
        let cancel = CancellationToken::new();
        let token = server
            .client
            .exchange_code(
                "code",
                "verifier",
                "http://127.0.0.1/callback",
                cancel.clone(),
            )
            .await?;
        let mut attempt = login
            .begin(&server.client, options(), cancel.clone())
            .await?
            .ok_or("attempt")?;
        attempt
            .enroll(&server.client, &token, cancel.clone())
            .await?;
        assert!(attempt.has_session());
        assert!(!attempt.remembered);
        assert!(login.take_storage_notice());
        let expected = attempt
            .state
            .key
            .as_ref()
            .ok_or("session key")?
            .enrollment("synthetic-access", CLIENT)?;
        drop(attempt);

        let requests = server.requests.lock().map_err(|_| "requests")?.clone();
        assert_eq!(requests.len(), 2);
        let body: serde_json::Value =
            serde_json::from_str(requests[1].split_once("\r\n\r\n").ok_or("body")?.1)?;
        assert_eq!(body, expected);
        assert_eq!(body["remember_device"], false);
        assert_eq!(
            body["device_public_key"].as_str().ok_or("bound key")?.len(),
            43
        );
        assert_eq!(
            std::fs::read_to_string(root.path().join("secret-tool.log"))?,
            "device-session-probe\n"
        );
        let retry = login
            .begin(&server.client, options(), cancel)
            .await?
            .ok_or("retry")?;
        assert!(retry.has_session() && !retry.remembered);
        server.finish().await
    })
}

#[test]
fn linux_lookup_error_does_not_clear_the_item() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        helper(
            root.path(),
            r#"#!/bin/sh
case "$1" in
  lookup)
    if [ "$(readlink "/proc/$$/fd/1")" != /dev/null ]; then
      printf '%s\n' 'service lookup failed' >&2
    fi
    exit 1 ;;
  clear) touch "$0.cleared"; exit 0 ;;
esac
exit 2
"#,
        )?;
        let server = Server::start(vec![]).await?;
        let login = login(root.path());
        let attempt = login
            .begin(&server.client, options(), CancellationToken::new())
            .await?
            .ok_or("process-only attempt")?;
        assert!(!attempt.remembered);
        assert!(!root.path().join("secret-tool.cleared").exists());
        assert!(login.take_storage_notice());
        server.finish().await
    })
}

#[test]
fn linux_store_failure_during_ticket_rotation_keeps_the_issued_ticket() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), &enrollment_response()?)
            .map_err(std::io::Error::other)?;
        let login = manager(vault.clone(), root.path().into());
        let server = Server::start(vec![(200, changed_response(&credential('A'), true)?)]).await?;
        let cancel = CancellationToken::new();
        let mut attempt = login
            .begin(&server.client, options(), cancel.clone())
            .await?
            .ok_or("remembered attempt")?;
        assert!(attempt.has_session() && attempt.remembered);
        vault.fail.store(true, Ordering::Relaxed);
        assert!(attempt.ticket(&server.client, cancel.clone()).await.is_ok());
        assert!(attempt.has_session() && !attempt.remembered);
        drop(attempt);
        let next = login
            .begin(&server.client, options(), cancel)
            .await?
            .ok_or("next device attempt")?;
        assert!(next.has_session() && !next.remembered);
        assert!(login.take_storage_notice());
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
        server.finish().await
    })
}

#[test]
fn linux_keyring_recovery_preserves_the_working_process_session() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        let mut enrollment: serde_json::Value = serde_json::from_slice(&enrollment_response()?)?;
        let expires = now()? + 3600;
        enrollment["absolute_expires_at"] = expires.into();
        enrollment["idle_expires_at"] = expires.into();
        let server = Server::start(vec![
            (
                200,
                br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
            ),
            (200, serde_json::to_vec(&enrollment)?),
        ])
        .await?;
        let login = login(root.path());
        let cancel = CancellationToken::new();
        let token = server
            .client
            .exchange_code(
                "code",
                "verifier",
                "http://127.0.0.1/callback",
                cancel.clone(),
            )
            .await?;
        let mut attempt = login
            .begin(&server.client, options(), cancel.clone())
            .await?
            .ok_or("attempt")?;
        attempt
            .enroll(&server.client, &token, cancel.clone())
            .await?;
        assert!(attempt.has_session() && !attempt.remembered);
        drop(attempt);

        helper(root.path(), "#!/bin/sh\nexit 1\n")?;
        assert!(login.vault_available());
        let retry = login
            .begin(&server.client, options(), cancel)
            .await?
            .ok_or("retry")?;
        assert!(retry.has_session() && !retry.remembered);
        assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 2);
        server.finish().await
    })
}

#[test]
fn linux_late_enrollment_store_error_does_not_reenroll_or_revoke_the_family() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        for committed in [false, true] {
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault.fail.store(true, Ordering::Relaxed);
            let login = manager(vault.clone(), root.path().into());
            let server = Server::start(vec![
                (
                    200,
                    br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
                ),
                (200, enrollment_response()?),
                (200, changed_response(&credential('A'), false)?),
            ])
            .await?;
            let cancel = CancellationToken::new();
            let token = server
                .client
                .exchange_code(
                    "code",
                    "verifier",
                    "http://127.0.0.1/callback",
                    cancel.clone(),
                )
                .await?;
            let mut attempt = login
                .begin(&server.client, options(), cancel.clone())
                .await?
                .ok_or("attempt")?;
            assert!(attempt.remembered);
            if committed {
                // Simulate the helper committing the item before reporting the write failure.
                *vault.bytes.lock().map_err(|_| "vault")? = Some(enrollment_response()?);
            }
            attempt
                .enroll(&server.client, &token, cancel.clone())
                .await?;
            assert!(attempt.has_session() && !attempt.remembered);
            drop(attempt);
            let mut next = login
                .begin(&server.client, options(), cancel.clone())
                .await?
                .ok_or("next device attempt")?;
            assert!(next.has_session() && !next.remembered);
            assert!(login.take_storage_notice());
            assert_eq!(
                vault::Vault::read(vault.as_ref())
                    .map_err(std::io::Error::other)?
                    .is_some(),
                committed
            );
            assert_eq!(root.path().join("revoke.pending").is_file(), committed);
            assert_eq!(next.characters(&server.client, cancel).await?.len(), 1);
            let requests = server.requests.lock().map_err(|_| "requests")?.clone();
            assert_eq!(requests.len(), 3);
            assert!(
                requests[2]
                    .starts_with("POST /api/v1/game-auth/device-sessions/native-characters ")
            );
            server.finish().await?;
        }
        Ok(())
    })
}
