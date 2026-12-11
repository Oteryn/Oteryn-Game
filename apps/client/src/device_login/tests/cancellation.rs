use super::*;

#[test]
fn review_3376_second_client_cannot_consume_a_process_session_revocation() -> TestResult {
    process_revocation(false)
}

#[cfg(target_os = "linux")]
#[test]
fn c2a_process_revocation_without_secret_service() -> TestResult {
    process_revocation(true)
}

fn process_revocation(unavailable: bool) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut enrollment: serde_json::Value =
                serde_json::from_slice(&enrollment_response()?)?;
            let deadline = now()? + 3600;
            enrollment["absolute_expires_at"] = deadline.into();
            enrollment["idle_expires_at"] = deadline.into();
            let server = Server::start(vec![
                (
                    200,
                    br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
                ),
                (200, serde_json::to_vec(&enrollment)?),
                (200, fixture("revoke-response.json")?),
            ])
            .await?;
            let root = tempfile::tempdir()?;
            let a = manager(Arc::new(MemoryVault::default()), root.path().into());
            #[cfg(not(target_os = "linux"))]
            let _ = unavailable;
            #[cfg(target_os = "linux")]
            let a = if unavailable {
                let mut a = a;
                a.journal = Arc::new(revocation_journal::Journal::with_vault(
                    Some(root.path().into()),
                    Arc::new({
                        let missing = root.path().join("missing-secret-tool");
                        move |_| vault::linux_with_secret_tool(missing.clone())
                    }),
                ));
                a
            } else {
                a
            };
            let b = manager(Arc::new(MemoryVault::default()), root.path().into());
            let mode = MiscellaneousPreferences {
                remember_device: false,
                ..options()
            };
            let token = server
                .client
                .exchange_code(
                    "code",
                    "verifier",
                    "http://127.0.0.1/callback",
                    CancellationToken::new(),
                )
                .await?;
            {
                let mut attempt = a
                    .begin(&server.client, mode, CancellationToken::new())
                    .await?
                    .ok_or("attempt")?;
                attempt
                    .enroll(&server.client, &token, CancellationToken::new())
                    .await?;
            }
            a.block_remembered()?;
            drop(
                b.begin(&server.client, mode, CancellationToken::new())
                    .await?,
            );
            a.finish_sign_out(&server.client).await?;
            assert_eq!(
                server.requests.lock().map_err(|_| "requests")?.len(),
                3,
                "the initiating credential must be sent"
            );
            server.finish().await
        })
}

#[test]
fn c2a_picker_dismissal_preserves_remembered_family() -> TestResult {
    picker_dismissal(false)
}

#[test]
fn c2a_explicit_picker_cancel_leaves_revoke_to_sign_out_worker() -> TestResult {
    picker_dismissal(true)
}

fn picker_dismissal(explicit: bool) -> TestResult {
    on_large_stack(move || {
        use crate::native_entry::test_support::{Stack, authorize_selection};
        let stack = Stack::start_two_channels()?;
        tokio::runtime::Runtime::new()?.block_on(async {
            let rotated = changed_response(&credential('A'), false)?;
            let server = Server::start(vec![
                (200, rotated),
                (200, fixture("revoke-response.json")?),
            ])
            .await?;
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            let mut config = stack.config();
            config.preference_path = Some(root.path().join("preferences.json"));
            let preferences = root.path().join("preferences.session-options.json");
            options().save(&preferences)?;
            config.device_sessions = Arc::new(manager(vault.clone(), root.path().into()));
            config.session_options = Some(options());
            config.require_character_picker = true;
            let device = config.device_sessions.clone();
            config.select_character = Arc::new(move |_, _, _| {
                if explicit {
                    assert!(device.block_remembered().is_ok());
                }
                crate::character_selection::SelectionAction::Cancel
            });
            assert!(authorize_selection(&server.client, &config).await.is_err());
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            if explicit {
                config
                    .device_sessions
                    .finish_sign_out(&server.client)
                    .await?;
                server.finish().await?;
            } else {
                assert!(MiscellaneousPreferences::read(&preferences)?.remember_device);
                assert!(
                    vault::Vault::read(vault.as_ref())
                        .map_err(std::io::Error::other)?
                        .is_some()
                );
            }
            Ok(())
        })
    })
}

#[cfg(target_os = "linux")]
#[test]
fn linux_credential_fallback_keeps_remembered_request_in_process_only() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let directory = tempfile::tempdir()?;
            let folder = directory.path();
            let mut enrollment: serde_json::Value =
                serde_json::from_slice(&enrollment_response()?)?;
            let deadline = now()? + 3600;
            enrollment["absolute_expires_at"] = deadline.into();
            enrollment["idle_expires_at"] = deadline.into();
            let bytes = serde_json::to_vec(&enrollment)?;
            let credential = DeviceSession::from_vault(&bytes, now()?)?.device_credential;
            let server = Server::start(vec![
                (
                    200,
                    br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
                ),
                (200, bytes),
            ])
            .await?;
            let vault = vault::linux_with_secret_tool(folder.join("missing-secret-tool"));
            let login = || DeviceLogin {
                vault: vault.clone(),
                journal: Arc::new(revocation_journal::Journal::new(Some(folder.into()))),
                ..manager(Arc::new(MemoryVault::default()), folder.into())
            };
            let first = login();
            assert!(!first.vault_available());
            let token = server
                .client
                .exchange_code(
                    "code",
                    "verifier",
                    "http://127.0.0.1/callback",
                    CancellationToken::new(),
                )
                .await?;
            {
                let mut attempt = first
                    .begin(&server.client, options(), CancellationToken::new())
                    .await?
                    .ok_or("process-only attempt")?;
                assert!(!attempt.remembered);
                assert!(first.take_storage_notice());
                assert!(!first.take_storage_notice());
                attempt
                    .enroll(&server.client, &token, CancellationToken::new())
                    .await?;
                assert!(attempt.has_session());
            }
            let process = first
                .begin(&server.client, options(), CancellationToken::new())
                .await?
                .ok_or("process-only retry")?;
            assert!(process.has_session());
            drop(process);
            drop(first);

            let restarted = login();
            let attempt = restarted
                .begin(&server.client, options(), CancellationToken::new())
                .await?
                .ok_or("restart attempt")?;
            assert!(!attempt.has_session());
            let requests = server.requests.lock().map_err(|_| "requests")?.clone();
            let body: serde_json::Value =
                serde_json::from_str(requests[1].split_once("\r\n\r\n").ok_or("body")?.1)?;
            assert_eq!(body["remember_device"], false);
            assert_eq!(body["device_public_key"].as_str().ok_or("key")?.len(), 43);

            let mut directories = vec![folder.to_path_buf()];
            while let Some(path) = directories.pop() {
                for entry in std::fs::read_dir(path)? {
                    let entry = entry?;
                    if entry.file_type()?.is_dir() {
                        directories.push(entry.path());
                    } else {
                        let contents = std::fs::read(entry.path())?;
                        let contents = String::from_utf8_lossy(&contents);
                        assert!(!contents.contains(credential.expose()));
                        assert!(!contents.contains("synthetic-access"));
                    }
                }
            }
            server.finish().await
        })
}

#[cfg(target_os = "linux")]
#[test]
fn linux_locked_keyring_retains_sign_out_intent() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir()?;
    let tool = root.path().join("secret-tool");
    std::fs::write(
        &tool,
        br#"#!/bin/sh
test -f "${0%/*}/revoke.pending" || exit 2
printf '%s\n' "$1" >> "$0.log"
exit 1
"#,
    )?;
    let bus = root.path().join("busctl");
    std::fs::write(&bus, br#"#!/bin/sh
case "$*" in
  *ReadAlias*) printf '%s\n' '{"type":"o","data":["/org/freedesktop/secrets/collection/default"]}' ;;
  *Locked*)
    if test -f "$0.unlocked"; then
      printf '%s\n' '{"type":"b","data":false}'
    else
      printf '%s\n' '{"type":"b","data":true}'
    fi ;;
  *SearchItems*)
    if test -f "$0.unlocked"; then
      printf '%s\n' '{"type":"aoao","data":[[],[]]}'
    else
      printf '%s\n' '{"type":"aoao","data":[[],["/org/freedesktop/secrets/collection/default/1"]]}'
    fi ;;
  *) exit 2 ;;
esac
"#)?;
    std::fs::set_permissions(&bus, std::fs::Permissions::from_mode(0o700))?;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700))?;
    let login = DeviceLogin {
        vault: vault::linux_with_secret_tool(tool),
        ..manager(Arc::new(MemoryVault::default()), root.path().into())
    };
    tokio::runtime::Runtime::new()?.block_on(async {
        let server = Server::start(vec![]).await?;
        login.block_remembered()?;
        assert!(root.path().join("revoke.pending").is_file());
        assert!(login.finish_sign_out(&server.client).await.is_err());
        assert!(root.path().join("revoke.pending").is_file());
        assert_eq!(
            std::fs::read_to_string(root.path().join("secret-tool.log"))?,
            "lookup\nclear\nlookup\n"
        );
        std::fs::write(root.path().join("busctl.unlocked"), b"")?;
        login.finish_sign_out(&server.client).await?;
        assert!(!root.path().join("revoke.pending").exists());
        server.finish().await
    })
}

#[cfg(target_os = "linux")]
#[test]
fn linux_missing_helper_cancellation_leaves_next_device_attempt_available() -> TestResult {
    let root = tempfile::tempdir()?;
    assert_process_only_cancellation(
        root.path(),
        vault::linux_with_secret_tool(root.path().join("missing")),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn linux_sandbox_cancellation_leaves_next_device_attempt_available() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    for environment in ["FLATPAK_ID", "SNAP"] {
        let root = tempfile::tempdir()?;
        let tool = root.path().join("secret-tool");
        std::fs::write(&tool, b"#!/bin/sh\ntouch \"$0.called\"\nexit 1\n")?;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700))?;
        assert_process_only_cancellation(
            root.path(),
            vault::linux_with_sandboxed_secret_tool(tool, environment),
        )?;
        assert!(
            !root.path().join("secret-tool.called").exists(),
            "{environment}"
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn assert_process_only_cancellation(
    folder: &std::path::Path,
    vault: Arc<dyn vault::Vault>,
) -> TestResult {
    let login = DeviceLogin {
        vault,
        ..manager(Arc::new(MemoryVault::default()), folder.into())
    };
    tokio::runtime::Runtime::new()?.block_on(async {
        let server = Server::start(vec![]).await?;
        login.block_remembered()?;
        assert!(!folder.join("revoke.pending").exists());
        assert!(login.finish_sign_out(&server.client).await.is_err());
        assert!(!folder.join("revoke.pending").exists());
        let next = login
            .begin(&server.client, options(), CancellationToken::new())
            .await?
            .ok_or("next device attempt")?;
        assert!(!next.has_session() && !next.remembered);
        server.finish().await
    })
}
