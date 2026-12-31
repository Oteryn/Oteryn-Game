use super::test_server::*;
use super::*;
use std::sync::Mutex;

#[cfg(not(windows))]
mod picker;

#[derive(Default)]
struct MemoryVault {
    bytes: Mutex<Option<Vec<u8>>>,
    fail: std::sync::atomic::AtomicBool,
    unreadable: std::sync::atomic::AtomicBool,
    invalid: std::sync::atomic::AtomicBool,
}
impl vault::Vault for MemoryVault {
    fn available(&self) -> bool {
        true
    }
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        if self.unreadable.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("vault unreadable".into());
        }
        if self.invalid.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(vault::INVALID_BLOB.into());
        }
        Ok(self.bytes.lock().map_err(|_| "vault")?.clone())
    }
    fn write(&self, b: &[u8]) -> Result<(), String> {
        if self.fail.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("vault unavailable".into());
        }
        *self.bytes.lock().map_err(|_| "vault")? = Some(b.to_vec());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> {
        *self.bytes.lock().map_err(|_| "vault")? = None;
        Ok(())
    }
}
fn manager(vault: Arc<MemoryVault>, folder: PathBuf) -> DeviceLogin {
    let journal = journal_entries(Some(folder.clone()));
    #[cfg(target_os = "linux")]
    let journal = journal.with_remembered_vault(vault.clone());
    DeviceLogin {
        enabled: true,
        forget_requested: Default::default(),
        #[cfg(target_os = "linux")]
        storage_notice: Arc::default(),
        journal: Arc::new(journal),
        vault,
        commerce: Default::default(),
        state: Default::default(),
        folder: Some(folder),
    }
}
fn options() -> MiscellaneousPreferences {
    MiscellaneousPreferences {
        stay_logged_in: true,
        remember_device: true,
        quick_login: true,
        ..Default::default()
    }
}
fn credential(last: char) -> String {
    format!("otd1.{}{last}", "A".repeat(42))
}
fn on_large_stack(test: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "device login fixture thread failed")?
        .map_err(Into::into)
}
#[test]
fn remembered_login_enrolls_restarts_rotates_before_results_and_revokes_over_https() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
  let second=credential('A');let third=credential('E');
  let server=Server::start(vec![
   (200,br#"{"token_type":"Bearer","access_token":"synthetic-access","refresh_token":"never-persist-this"}"#.to_vec()),
   (200,enrollment_response()?),
   (200,changed_response(&second,false)?),
   (200,changed_response(&third,true)?),
   (200,fixture("revoke-response.json")?),
  ]).await?;
  let scratch = tempfile::tempdir()?;
  let path = scratch.path().to_path_buf();
  let vault=Arc::new(MemoryVault::default());
  let first=manager(vault.clone(),path.clone());
  let token=server.client.exchange_code("code","verifier","http://127.0.0.1/callback",CancellationToken::new()).await?;
  {let mut attempt=first.begin(&server.client,options(),CancellationToken::new()).await?.ok_or("attempt")?;
   attempt.enroll(&server.client,&token,CancellationToken::new()).await?;assert!(attempt.has_session());}
  let saved=vault::Vault::read(vault.as_ref()).map_err(std::io::Error::other)?.ok_or("saved")?;
  assert!(!String::from_utf8_lossy(&saved).contains("synthetic-access"));assert!(!String::from_utf8_lossy(&saved).contains("never-persist-this"));
  drop(first);
  let restarted=manager(vault.clone(),path.clone());
  {let mut attempt=restarted.begin(&server.client,options(),CancellationToken::new()).await?.ok_or("restart")?;
   let characters=attempt.characters(&server.client,CancellationToken::new()).await?;
   assert_eq!(characters[0].name,"Fixture Knight");
   let saved=DeviceSession::from_vault(&vault::Vault::read(vault.as_ref()).map_err(std::io::Error::other)?.ok_or("rotation saved")?,now()?)?;
   assert_eq!(saved.device_credential.expose(),second);
   let _ticket=attempt.ticket(&server.client,CancellationToken::new()).await?;
   let saved=DeviceSession::from_vault(&vault::Vault::read(vault.as_ref()).map_err(std::io::Error::other)?.ok_or("ticket saved")?,now()?)?;
   assert_eq!(saved.device_credential.expose(),third);
   attempt.sign_out(&server.client).await;
  }
  assert!(vault::Vault::read(vault.as_ref()).map_err(std::io::Error::other)?.is_none());
  let requests=server.requests.lock().map_err(|_|"requests")?.clone();
  assert_eq!(requests.len(),5);assert!(requests[1].ends_with(std::str::from_utf8(&fixture("enroll.json")?)?));
  assert!(requests[2].contains("/device-sessions/native-characters"));assert!(requests[3].contains(&format!("OterynDevice {second}")));
  assert!(requests[4].contains(&format!("OterynDevice {third}")));
  server.finish().await?;Ok(())
 })
}
#[test]
fn ticket_issued_after_request_clock_boundary_retains_the_rotated_session() -> TestResult {
    on_large_stack(|| {
        tokio::runtime::Runtime::new()?.block_on(async {
            let successor = credential('A');
            let server =
                Server::start_with_delayed_ticket(vec![(200, changed_response(&successor, true)?)])
                    .await?;
            let scratch = tempfile::tempdir()?;
            let path = scratch.path().to_path_buf();
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            let login = manager(vault.clone(), path.clone());
            {
                let mut attempt = login
                    .begin(&server.client, options(), CancellationToken::new())
                    .await?
                    .ok_or("attempt")?;
                let ticket = attempt
                    .ticket(&server.client, CancellationToken::new())
                    .await?;
                assert!(ticket.usable_until() > std::time::Instant::now());
                assert!(
                    ticket.usable_until()
                        <= std::time::Instant::now() + std::time::Duration::from_secs(60)
                );
                assert!(attempt.has_session());
                let saved = DeviceSession::from_vault(
                    &vault::Vault::read(vault.as_ref())
                        .map_err(std::io::Error::other)?
                        .ok_or("ticket rotation saved")?,
                    now()?,
                )?;
                assert_eq!(saved.device_credential.expose(), successor);
            }
            assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 1);
            server.finish().await?;
            Ok(())
        })
    })
}

#[test]
fn device_tickets_reject_expired_or_oversized_lifetimes() -> TestResult {
    on_large_stack(|| {
        tokio::runtime::Runtime::new()?.block_on(async {
            for (lifetime, remaining) in [(0, 30), (61, 30), (60, 0), (60, 120)] {
                let session = DeviceSession::from_vault(&enrollment_response()?, now()?)?;
                let mut reply: serde_json::Value =
                    serde_json::from_slice(&changed_response(&credential('A'), true)?)?;
                reply["expires_in"] = lifetime.into();
                reply["expires_at"] = (now()? + remaining).into();
                let server = Server::start(vec![(200, serde_json::to_vec(&reply)?)]).await?;
                assert_eq!(
                    server
                        .client
                        .device_ticket(&session, CancellationToken::new())
                        .await
                        .err(),
                    Some(NativeLoginError::Platform(
                        oteryn_platform_client::PlatformClientError::InvalidPayload
                    ))
                );
                server.finish().await?;
            }
            Ok(())
        })
    })
}

#[test]
fn failed_rotation_forgets_predecessor_without_retry_and_session_options_are_not_exported()
-> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let server = Server::start(vec![
            (401, fixture("denied.json")?),
            (200, fixture("revoke-response.json")?),
        ])
        .await?;
        let scratch = tempfile::tempdir()?;
        let path = scratch.path().to_path_buf();
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), &enrollment_response()?)
            .map_err(std::io::Error::other)?;
        let login = manager(vault.clone(), path.clone());
        {
            let mut attempt = login
                .begin(&server.client, options(), CancellationToken::new())
                .await?
                .ok_or("attempt")?;
            assert!(
                attempt
                    .characters(&server.client, CancellationToken::new())
                    .await
                    .is_err()
            );
            assert!(!attempt.has_session());
        }
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        assert_eq!(server.requests.lock().map_err(|_| "requests")?.len(), 2);
        let prefs = options();
        prefs.save(&path.join("options.json"))?;
        assert_eq!(
            MiscellaneousPreferences::read(&path.join("options.json"))?,
            prefs
        );
        let settings = crate::play::ReferencePreferences {
            miscellaneous: prefs,
            ..Default::default()
        };
        assert!(
            serde_json::to_value(settings)?
                .get("miscellaneous")
                .is_none()
        );
        server.finish().await?;
        Ok(())
    })
}

#[test]
fn a_successor_that_cannot_be_saved_is_revoked_before_any_result_is_used() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let successor = credential('A');
        let server = Server::start(vec![
            (200, changed_response(&successor, false)?),
            (200, fixture("revoke-response.json")?),
        ])
        .await?;
        let scratch = tempfile::tempdir()?;
        let path = scratch.path().to_path_buf();
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), &enrollment_response()?)
            .map_err(std::io::Error::other)?;
        let login = manager(vault.clone(), path.clone());
        {
            let mut attempt = login
                .begin(&server.client, options(), CancellationToken::new())
                .await?
                .ok_or("attempt")?;
            vault.fail.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(
                attempt
                    .characters(&server.client, CancellationToken::new())
                    .await
                    .is_err()
            );
            assert!(!attempt.has_session());
        }
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        let requests = server.requests.lock().map_err(|_| "requests")?.clone();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].contains(&format!("OterynDevice {successor}")));
        server.finish().await?;
        Ok(())
    })
}

#[test]
fn process_session_uses_bound_enrollment_keeps_no_vault_secret_and_quick_login_rechecks_availability()
-> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let deadline = now()? + 43_200;
        let mut enrollment: serde_json::Value = serde_json::from_slice(&enrollment_response()?)?;
        enrollment["absolute_expires_at"] = deadline.into();
        enrollment["idle_expires_at"] = deadline.into();
        let mut rotated: serde_json::Value =
            serde_json::from_slice(&changed_response(&credential('A'), false)?)?;
        rotated["absolute_expires_at"] = deadline.into();
        rotated["idle_expires_at"] = deadline.into();
        let server = Server::start(vec![
            (
                200,
                br#"{"token_type":"Bearer","access_token":"synthetic-access"}"#.to_vec(),
            ),
            (200, serde_json::to_vec(&enrollment)?),
            (200, serde_json::to_vec(&rotated)?),
            (200, fixture("revoke-response.json")?),
        ])
        .await?;
        let scratch = tempfile::tempdir()?;
        let path = scratch.path().to_path_buf();
        let vault = Arc::new(MemoryVault::default());
        let login = manager(vault.clone(), path.clone());
        let options = MiscellaneousPreferences {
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
            let mut attempt = login
                .begin(&server.client, options, CancellationToken::new())
                .await?
                .ok_or("attempt")?;
            attempt
                .enroll(&server.client, &token, CancellationToken::new())
                .await?;
        }
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        {
            let mut attempt = login
                .begin(&server.client, options, CancellationToken::new())
                .await?
                .ok_or("same process")?;
            assert!(attempt.has_session());
            let characters = attempt
                .characters(&server.client, CancellationToken::new())
                .await?;
            let mut rows = vec![crate::character_selection::CharacterRow {
                character: characters[0].clone(),
                world_name: "Fixture World".into(),
                channels: vec![],
                available: true,
            }];
            attempt.remember_selection(&characters[0].character_id, None);
            assert!(attempt.quick_selection(&rows).is_some());
            rows[0].available = false;
            assert!(attempt.quick_selection(&rows).is_none());
            attempt.sign_out(&server.client).await;
        }
        let requests = server.requests.lock().map_err(|_| "requests")?.clone();
        let body: serde_json::Value =
            serde_json::from_str(requests[1].split_once("\r\n\r\n").ok_or("body")?.1)?;
        assert_eq!(body["remember_device"], false);
        assert_eq!(body.as_object().ok_or("object")?.len(), 4);
        assert_eq!(body["device_public_key"].as_str().ok_or("key")?.len(), 43);
        for entry in std::fs::read_dir(&path)? {
            let bytes = std::fs::read(entry?.path())?;
            assert!(!String::from_utf8_lossy(&bytes).contains("otd1."));
        }
        server.finish().await?;
        Ok(())
    })
}

#[cfg(not(windows))]
#[test]
fn explicit_character_overrides_device_quick_login() -> TestResult {
    explicit_character_with_device_quick_login(false)
}

#[cfg(not(windows))]
#[test]
fn unknown_explicit_character_refuses_before_ticket_request() -> TestResult {
    explicit_character_with_device_quick_login(true)
}

#[cfg(not(windows))]
fn explicit_character_with_device_quick_login(unknown: bool) -> TestResult {
    on_large_stack(move || {
        use crate::native_entry::test_support::{Stack, authorize_selection};
        use crate::{NativeLoginConfig, reentry::Reentry};

        let stack = Stack::start_two_channels()?;
        let fixture = stack.config();
        tokio::runtime::Runtime::new()?.block_on(async {
            let mut roster: serde_json::Value =
                serde_json::from_slice(&changed_response(&credential('A'), false)?)?;
            let mut second = roster["characters"][0].clone();
            let second_id = "01890a5d-ac96-774b-bcce-b302099a805b";
            second["character_id"] = second_id.into();
            second["name"] = "Second Knight".into();
            roster["characters"]
                .as_array_mut()
                .ok_or("roster")?
                .push(second);
            let preselect = if unknown {
                "01890a5d-ac96-774b-bcce-b302099a8000"
            } else {
                second_id
            };
            let server = Server::start(vec![
                (200, serde_json::to_vec(&roster)?),
                (200, changed_response(&credential('E'), true)?),
            ])
            .await?;
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            let login = manager(vault, root.path().into());
            let attempt = login
                .begin(&server.client, options(), CancellationToken::new())
                .await?
                .ok_or("device login disabled")?;
            assert!(attempt.has_session());
            attempt.remember_selection(&fixture.character_id, None);
            drop(attempt);

            let mut config = NativeLoginConfig::from_env(|name| {
                match name {
                    "OTERYN_PLATFORM_URL" => Some(fixture.platform_url.as_str()),
                    "OTERYN_GATEWAY_URL" => Some(fixture.gateway_url.as_str()),
                    "OTERYN_OAUTH_CLIENT_ID" => Some(fixture.oauth_client_id.as_str()),
                    "OTERYN_WORLD" => Some(fixture.world_ref.as_str()),
                    "OTERYN_CHANNEL" => Some(fixture.channel_ref.as_str()),
                    "OTERYN_CHARACTER_ID" => Some(preselect),
                    _ => None,
                }
                .map(str::to_owned)
            })?
            .ok_or("missing native login config")?;
            config.device_sessions = Arc::new(login);
            config.session_options = Some(options());
            config.preference_path = None;
            let config = Reentry::prepare_attempt(config, false);

            let result = authorize_selection(&server.client, &config).await;
            let requests = server.requests.lock().map_err(|_| "requests")?.clone();
            assert!(
                requests[0]
                    .starts_with("POST /api/v1/game-auth/device-sessions/native-characters ")
            );
            if unknown {
                let error = result.err().ok_or("unknown character was selected")?;
                assert_eq!(
                    error,
                    crate::GameplayEntryError::PreselectedCharacterUnavailable
                );
                assert_eq!(
                    crate::native_login::error_text(error),
                    "Set OTERYN_CHARACTER_ID to an available character on this account."
                );
                assert_eq!(requests.len(), 1, "unexpected request after the roster");
            } else {
                assert_eq!(result?, (second_id.to_owned(), Some(fixture.channel_ref)));
                assert_eq!(requests.len(), 2);
                assert!(requests[1].starts_with("POST /api/v1/game-auth/device-sessions/tickets "));
                server.finish().await?;
            }
            Ok(())
        })
    })
}

#[cfg(not(windows))]
#[derive(Clone, Copy, PartialEq)]
enum QuickCase {
    Restored,
    ChannelGone,
    CharacterGone,
    OptionOff,
    TypedWorld,
}

#[cfg(not(windows))]
#[test]
fn quick_login_restores_the_saved_world_and_channel() -> TestResult {
    quick_login_topology(QuickCase::Restored)
}

#[cfg(not(windows))]
#[test]
fn quick_login_shows_the_chooser_when_the_saved_channel_or_character_is_gone() -> TestResult {
    quick_login_topology(QuickCase::ChannelGone)?;
    quick_login_topology(QuickCase::CharacterGone)
}

#[cfg(not(windows))]
#[test]
fn quick_login_off_keeps_both_choosers() -> TestResult {
    quick_login_topology(QuickCase::OptionOff)
}

#[cfg(not(windows))]
#[test]
fn quick_login_lets_a_typed_world_win_over_the_saved_one() -> TestResult {
    quick_login_topology(QuickCase::TypedWorld)
}

#[cfg(not(windows))]
fn quick_login_topology(case: QuickCase) -> TestResult {
    on_large_stack(move || {
        use crate::character_selection::{SelectionAction, TopologySelection};
        use crate::native_entry::test_support::{
            Stack, authorize_selection, channel_node::CHANNEL_B,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let stack = Stack::start_two_channels()?;
        let mut config = stack.config();
        tokio::runtime::Runtime::new()?.block_on(async {
            let roster = changed_response(&credential('A'), false)?;
            let mut responses = vec![(200, roster)];
            if case == QuickCase::CharacterGone {
                responses.push((200, changed_response(&credential('I'), false)?));
            }
            responses.push((200, changed_response(&credential('E'), true)?));
            let server = Server::start(responses).await?;
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            let character = config.character_id.clone();
            let saved_character = if case == QuickCase::CharacterGone {
                "01890a5d-ac96-774b-bcce-b302099a8000"
            } else {
                character.as_str()
            };
            let saved_channel = if case == QuickCase::ChannelGone {
                "01890a5d-ac96-774b-bcce-b302099a8001"
            } else {
                CHANNEL_B
            };
            std::fs::write(
                root.path().join("last-character.json"),
                serde_json::to_vec(&serde_json::json!({
                    "character": saved_character,
                    "world": &config.world_ref,
                    "channel": saved_channel,
                }))?,
            )?;
            let first = TopologySelection {
                world_id: config.world_ref.clone(),
                channel_id: config.channel_ref.clone(),
            };
            let topologies = Arc::new(AtomicUsize::new(0));
            let characters = Arc::new(AtomicUsize::new(0));
            let shown = topologies.clone();
            let pick = first.clone();
            config.select_topology = Some(Arc::new(move |_, _, _, _| {
                shown.fetch_add(1, Ordering::SeqCst);
                Some(pick.clone())
            }));
            let shown = characters.clone();
            let chosen = character.clone();
            config.select_character = Arc::new(move |_, _, _| {
                shown.fetch_add(1, Ordering::SeqCst);
                SelectionAction::Play {
                    character_id: chosen.clone(),
                    channel_id: None,
                }
            });
            config.character_id = String::new();
            let world = config.world_ref.clone();
            if case == QuickCase::TypedWorld {
                config.world_ref = "another-world".into();
            }
            config.device_sessions = Arc::new(manager(vault, root.path().into()));
            config.session_options = Some(MiscellaneousPreferences {
                quick_login: case != QuickCase::OptionOff,
                ..options()
            });
            config.preference_path = None;

            let result = authorize_selection(&server.client, &config).await?;
            let restored = case == QuickCase::Restored;
            let channel = if restored {
                CHANNEL_B.into()
            } else {
                first.channel_id
            };
            assert_eq!(result, (character, Some(channel)));
            let saved = config
                .device_sessions
                .saved_topology(MiscellaneousPreferences {
                    quick_login: true,
                    ..options()
                });
            assert_eq!(
                saved.map(|saved| (saved.world_id, saved.channel_id)),
                Some((world, saved_channel.to_owned())),
                "a selection without an admission must keep the last entry"
            );
            let presented = usize::from(!restored);
            assert_eq!(topologies.load(Ordering::SeqCst), presented);
            // A typed World shows the topology chooser; the last character is still quick.
            let character_chooser = if case == QuickCase::TypedWorld {
                0
            } else {
                presented
            };
            assert_eq!(characters.load(Ordering::SeqCst), character_chooser);
            server.finish().await?;
            Ok(())
        })
    })
}

impl DeviceLogin {
    pub async fn hold_session_for_reentry_test(&self) -> impl Sized {
        self.state.clone().lock_owned().await
    }
}

impl DeviceLogin {
    pub fn test_fixture(folder: PathBuf) -> Self {
        manager(Arc::new(MemoryVault::default()), folder)
    }

    #[cfg(all(target_os = "linux", bevy_shell))]
    pub fn test_fixture_without_secret_tool(folder: PathBuf) -> Self {
        Self {
            vault: vault::linux_with_secret_tool(folder.join("missing-secret-tool")),
            ..Self::test_fixture(folder)
        }
    }
}

#[test]
fn sign_out_stays_failed_until_it_can_lock_and_clear_the_vault() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let server = Server::start(vec![]).await?;
        let root = tempfile::tempdir()?;
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), b"invalid saved credential")
            .map_err(std::io::Error::other)?;
        let login = manager(vault.clone(), root.path().to_path_buf());
        let lock_path = root.path().join("credential.lock");
        std::fs::create_dir(&lock_path)?;
        assert!(login.sign_out(&server.client).await.is_err());
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_some()
        );
        std::fs::remove_dir(&lock_path)?;
        let held = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)?;
        held.try_lock()?;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            login.sign_out(&server.client),
        )
        .await;
        drop(held);
        assert!(
            result?.is_err(),
            "lock contention must report a failed revocation"
        );
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_some()
        );
        login.sign_out(&server.client).await?;
        assert!(
            vault::Vault::read(vault.as_ref())
                .map_err(std::io::Error::other)?
                .is_none()
        );
        server.finish().await?;
        Ok(())
    })
}

mod cancellation;

#[cfg(target_os = "linux")]
mod linux_storage;

#[test]
fn refused_device_ticket_authorizes_same_character_and_channel_in_browser() -> TestResult {
    device_ticket_falls_back(TicketFailure::Refused)
}

#[test]
fn device_ticket_expired_in_transit_reauthorizes_same_selection() -> TestResult {
    device_ticket_falls_back(TicketFailure::ExpiredInTransit)
}

#[test]
fn device_ticket_expired_before_gateway_reauthorizes_same_selection() -> TestResult {
    device_ticket_falls_back(TicketFailure::ExpiredBeforeGateway)
}

#[test]
fn device_gateway_401_reauthorizes_same_selection_once() -> TestResult {
    device_ticket_falls_back(TicketFailure::GatewayRefused { twice: false })
}

#[test]
fn second_gateway_401_after_device_recovery_preserves_authentication_required() -> TestResult {
    device_ticket_falls_back(TicketFailure::GatewayRefused { twice: true })
}

#[derive(PartialEq, Eq)]
enum TicketFailure {
    Refused,
    ExpiredInTransit,
    ExpiredBeforeGateway,
    GatewayRefused { twice: bool },
}

fn device_ticket_falls_back(case: TicketFailure) -> TestResult {
    on_large_stack(move || {
        use crate::native_entry::test_support::{
            Stack, authorize_selection, authorize_through_gateway, channel_node,
        };
        let stack = Stack::start_two_channels()?;
        tokio::runtime::Runtime::new()?.block_on(async {
            let rotated = changed_response(&credential('A'), false)?;
            let mut roster: serde_json::Value = serde_json::from_slice(&rotated)?;
            roster = serde_json::json!({"protocol_version": 2, "characters": roster["characters"].take()});
            let gateway_refusal = matches!(case, TicketFailure::GatewayRefused { .. });
            let use_gateway = gateway_refusal || case == TicketFailure::ExpiredBeforeGateway;
            let denied = br#"{"protocol_version":2,"error":{"code":"NATIVE_LOGIN_AUTHENTICATION_REQUIRED","public_class":"AUTHENTICATION_REQUIRED"},"attempt_ref":null}"#;
            let mut replies = vec![(200, rotated)];
            if case == TicketFailure::Refused {
                replies.push((401, fixture("denied.json")?));
            } else {
                let mut reply: serde_json::Value = serde_json::from_slice(&changed_response(&credential('E'), true)?)?;
                if case == TicketFailure::ExpiredInTransit {
                    reply["expires_at"] = now()?.into();
                } else if case == TicketFailure::ExpiredBeforeGateway {
                    reply["expires_in"] = 1.into();
                }
                replies.push((200, serde_json::to_vec(&reply)?));
            }
            if gateway_refusal {
                replies.push((401, denied.to_vec()));
            } else if !use_gateway {
                replies.push((200, fixture("revoke-response.json")?));
            }
            replies.extend([
                (200, br#"{"token_type":"Bearer","access_token":"fresh","expires_in":300,"scope":"game:ticket"}"#.to_vec()),
                (200, serde_json::to_vec(&roster)?),
                (200, br#"{"protocol_version":1,"ticket":"fresh-ticket","expires_in":60}"#.to_vec()),
            ]);
            if matches!(case, TicketFailure::GatewayRefused { twice: true }) {
                replies.push((401, denied.to_vec()));
            } else if use_gateway {
                replies.push((200, format!(
                    r#"{{"protocol_version":2,"attempt_ref":"__ATTEMPTID__","world_id":"01890a5d-ac96-774b-bcce-b302099a8059","channel_id":"{}","endpoint":{{"host":"127.0.0.1","port":1,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1}},"grant":{{"profile":"oteryn-pre-admission-v1","token":"eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl","valid_for_seconds":30}}}}"#,
                    channel_node::CHANNEL_B
                ).into_bytes()));
            }
            let server = Server::start(replies).await?;
            let scratch = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?).map_err(std::io::Error::other)?;
            let mut config = stack.config();
            config.device_sessions = Arc::new(manager(vault, scratch.path().to_owned()));
            config.session_options = Some(options());
            let character = config.character_id.clone();
            config.channel_switch = Some((character.clone(), channel_node::CHANNEL_B.into()));
            let result = if use_gateway {
                authorize_through_gateway(&server.client, &config, !gateway_refusal).await
            } else {
                authorize_selection(&server.client, &config).await
            };
            let requests = server.requests.lock().map_err(|_| "requests")?;
            assert!(requests[1].starts_with("POST /api/v1/game-auth/device-sessions/tickets "));
            if matches!(case, TicketFailure::GatewayRefused { twice: true }) {
                use oteryn_platform_client::{gameplay_entry::GameplayEntryError, native_login::PublicClass};
                assert!(matches!(result, Err(GameplayEntryError::Rejected(PublicClass::AuthenticationRequired))), "{result:?}");
            } else {
                assert!(matches!(result, Ok((ref id, Some(ref channel)))
                    if id == &character && channel == channel_node::CHANNEL_B), "{result:?}");
            }
            let oauth = if use_gateway && !gateway_refusal { 2 } else { 3 };
            assert!(requests[oauth].starts_with("POST /oauth/token "));
            assert!(requests[oauth + 1].starts_with("GET /api/v1/game-auth/native-characters "));
            assert!(requests[oauth + 2].starts_with("POST /api/v1/game-auth/tickets "));
            if use_gateway {
                let gateway_requests: Vec<_> = requests.iter().filter(|r| r.starts_with("POST /v1/login ")).collect();
                assert_eq!(gateway_requests.len(), if gateway_refusal { 2 } else { 1 });
                for request in gateway_requests {
                    let (_, body) = request.split_once("\r\n\r\n").ok_or("gateway body")?;
                    let login: serde_json::Value = serde_json::from_str(body)?;
                    assert_eq!(login["character_id"], character);
                    assert_eq!(login["channel_id"], channel_node::CHANNEL_B);
                }
            }
            Ok(())
        })
    })
}
mod expiry;

#[test]
fn cancel_during_rotation_replays_family_after_exit() -> TestResult {
    on_large_stack(|| tokio::runtime::Runtime::new()?.block_on(cancel_blocked_rotation()))
}

async fn cancel_blocked_rotation() -> TestResult {
    let folder = tempfile::tempdir()?;
    let vault = Arc::new(MemoryVault::default());
    let bytes = enrollment_response()?;
    let family = DeviceSession::from_vault(&bytes, now()?)?.device_credential;
    vault::Vault::write(vault.as_ref(), &bytes).map_err(std::io::Error::other)?;
    let login = || manager(vault.clone(), folder.path().to_owned());
    let (_release, blocked) = tokio::sync::oneshot::channel();
    let server =
        Server::start_with_blocked_ack(changed_response(&credential('A'), false)?, blocked).await?;
    {
        let first = login();
        let mut attempt = first
            .begin(&server.client, options(), CancellationToken::new())
            .await?
            .ok_or("attempt")?;
        let rotation = attempt.characters(&server.client, CancellationToken::new());
        tokio::pin!(rotation);
        tokio::select! {
            _ = &mut rotation => return Err("rotation finished before acknowledgement".into()),
            result = tokio::time::timeout(REQUEST_ARRIVAL_TIMEOUT, server.request_received.notified()) => result?,
        }
        first.block_remembered()?;
    }
    let restored = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
    let restarted = login();
    let attempt = restarted
        .begin(&restored.client, options(), CancellationToken::new())
        .await?;
    assert!(!attempt.is_some_and(|attempt| attempt.has_session()));
    assert!(
        restored
            .requests
            .lock()
            .map_err(|_| "requests")?
            .iter()
            .any(|request| request.contains(family.expose()))
    );
    restored.finish().await
}

/// A remembered login that the Platform fails opens the browser and keeps no more of the item.
#[cfg(not(windows))]
#[test]
fn a_failed_remembered_login_falls_back_to_the_browser() -> TestResult {
    on_large_stack(move || {
        use crate::native_entry::test_support::{Stack, authorize_selection};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let stack = Stack::start_two_channels()?;
        let mut config = stack.config();
        tokio::runtime::Runtime::new()?.block_on(async {
            // The roster read fails, and so does the revocation that follows it.
            let server = Server::start(vec![(500, Vec::new()), (500, Vec::new())]).await?;
            let root = tempfile::tempdir()?;
            let vault = Arc::new(MemoryVault::default());
            vault::Vault::write(vault.as_ref(), &enrollment_response()?)
                .map_err(std::io::Error::other)?;
            config.device_sessions = Arc::new(manager(vault, root.path().into()));
            config.session_options = Some(options());
            config.preference_path = None;
            let opened = Arc::new(AtomicUsize::new(0));
            let shown = opened.clone();
            config.open_browser = Arc::new(move |_| {
                shown.fetch_add(1, Ordering::SeqCst);
                false
            });
            assert!(authorize_selection(&server.client, &config).await.is_err());
            assert_eq!(opened.load(Ordering::SeqCst), 1);
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;
        stack.finish();
        Ok(())
    })
}

#[test]
fn an_unreadable_vault_keeps_the_stored_session() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), &enrollment_response()?)
            .map_err(std::io::Error::other)?;
        vault
            .unreadable
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let server = Server::start(vec![]).await?;
        let login = manager(vault.clone(), root.path().into());
        drop(
            login
                .begin(&server.client, options(), CancellationToken::new())
                .await?,
        );
        assert!(vault.bytes.lock().map_err(|_| "vault")?.is_some());
        server.finish().await
    })
}

#[test]
fn the_last_entry_is_remembered_without_a_device_attempt() -> TestResult {
    let root = tempfile::tempdir()?;
    let login = manager(Arc::new(MemoryVault::default()), root.path().into());
    let pair = crate::character_selection::TopologySelection {
        world_id: "world".into(),
        channel_id: "channel".into(),
    };
    login.remember_entry("character", &pair);
    let saved = login.saved_topology(MiscellaneousPreferences {
        quick_login: true,
        ..options()
    });
    assert_eq!(
        saved.map(|saved| (saved.world_id, saved.channel_id)),
        Some((pair.world_id, pair.channel_id))
    );
    Ok(())
}

#[test]
fn an_impossible_vault_blob_is_cleared() -> TestResult {
    tokio::runtime::Runtime::new()?.block_on(async {
        let root = tempfile::tempdir()?;
        let vault = Arc::new(MemoryVault::default());
        vault::Vault::write(vault.as_ref(), b"oversized stand-in")
            .map_err(std::io::Error::other)?;
        vault
            .invalid
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let server = Server::start(vec![]).await?;
        let login = manager(vault.clone(), root.path().into());
        drop(
            login
                .begin(&server.client, options(), CancellationToken::new())
                .await?,
        );
        assert!(vault.bytes.lock().map_err(|_| "vault")?.is_none());
        server.finish().await
    })
}
