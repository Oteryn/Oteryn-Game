use super::test_support::Stack;
use super::*;
use oteryn_platform_client::native_login::PublicClass;
use oteryn_session_tcp::connection::connect_any;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[cfg(not(windows))]
#[test]
fn env_preselected_character_controls_reentry() -> TestResult {
    use std::time::{Duration, Instant};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack = Stack::start_training()?;
                let fixture = stack.config();
                let root = fixture.dev_root.to_str().ok_or("non-Unicode test path")?;
                let roster: serde_json::Value =
                    serde_json::from_str(&super::training_batch_tests::roster())?;
                let second = roster["characters"][1]["character_id"]
                    .as_str()
                    .ok_or("second character")?;
                let unknown = "01890a5d-ac96-774b-bcce-b302099a8000";

                for preselect in [second, unknown] {
                    let mut config = NativeLoginConfig::from_env(|name| {
                        Some(
                            match name {
                                "OTERYN_PLATFORM_URL" => &fixture.platform_url,
                                "OTERYN_GATEWAY_URL" => &fixture.gateway_url,
                                "OTERYN_OAUTH_CLIENT_ID" => &fixture.oauth_client_id,
                                "OTERYN_WORLD" => &fixture.world_ref,
                                "OTERYN_CHANNEL" => &fixture.channel_ref,
                                "OTERYN_CHARACTER_ID" => preselect,
                                "OTERYN_DEV_ROOT" => root,
                                _ => return None,
                            }
                            .to_owned(),
                        )
                    })?
                    .ok_or("missing native login config")?;
                    config.open_browser = fixture.open_browser.clone();
                    config.callback_timeout = fixture.callback_timeout;
                    config.preference_path = None;

                    let client = crate::ClientBootstrap::new()?.with_native_login(config);
                    let mut entry = crate::reentry::Reentry::new(client);
                    assert!(entry.request());
                    let deadline = Instant::now() + Duration::from_secs(10);
                    let result = loop {
                        if let Some(result) =
                            entry.poll_with_admission(|admitted| admitted.character_id().to_owned())
                        {
                            break result;
                        }
                        if Instant::now() >= deadline {
                            return Err("entry timed out".into());
                        }
                        std::thread::yield_now();
                    };
                    if preselect == second {
                        let (_, link, admitted_character) = result?;
                        assert_eq!(admitted_character, second);
                        assert_eq!(link.party_panel().own_character_name, "Bo");
                    } else {
                        let error = result.err().ok_or("unowned preselection admitted")?;
                        assert_eq!(
                            crate::native_login::error_text(error),
                            "Set OTERYN_CHARACTER_ID to an available character on this account."
                        );
                    }
                    entry.shutdown();
                    assert_eq!(
                        test_support::count(&stack.requests(), "POST /api/v1/game-auth/tickets"),
                        1
                    );
                    assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
                }
                stack.finish();
                Ok(())
            };
            run().map_err(|error| format!("{error:?}"))
        })?
        .join()
        .map_err(|_| "preselected re-entry test thread failed")?
        .map_err(Into::into)
}

#[test]
fn temporarily_unavailable_entry_can_be_repeated_on_the_same_runtime() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack = Stack::start(vec![1115])?;
                let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
                let mut entry = crate::reentry::Reentry::new(client);
                for _ in 0..2 {
                    assert!(entry.request());
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    let result = loop {
                        if let Some(result) = entry.poll() {
                            break result;
                        }
                        if std::time::Instant::now() >= deadline {
                            return Err("entry timed out".into());
                        }
                        std::thread::yield_now();
                    };
                    assert_eq!(
                        result.err(),
                        Some(GameplayEntryError::Rejected(
                            PublicClass::TemporarilyUnavailable
                        ))
                    );
                }
                assert_eq!(stack.admissions.load(Ordering::SeqCst), 4);
                assert_eq!(
                    super::test_support::count(&stack.requests(), "POST /api/v1/game-auth/tickets"),
                    2
                );
                entry.shutdown();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "refused entry test thread failed")?
        .map_err(Into::into)
}

#[test]
fn premium_channel_trigger_reaches_the_native_login_error() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let frame = oteryn_session::premium_refusal::encode_premium_refusal(
                    PremiumTriggerKind::PremiumOnlyChannel,
                );
                let stack = Stack::start_with_frames(vec![], vec![frame])?;
                let error = stack.entry(stack.config())?;
                assert_eq!(
                    error,
                    GameplayEntryError::PremiumRequired {
                        feature: Some(PremiumAdmissionFeature::PremiumOnlyChannel)
                    }
                );
                assert_eq!(
                    crate::native_login::error_text(error),
                    "Premium is required to enter this channel."
                );
                assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Premium admission test thread failed")?
        .map_err(Into::into)
}

#[test]
fn same_client_enters_again_after_server_drops_the_session() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack =
                    Stack::start_with_frames(vec![], super::test_support::admitted_frames())?;
                let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
                let mut entry = crate::reentry::Reentry::new(client);
                for _ in 0..2 {
                    assert!(entry.request());
                    assert!(!entry.request());
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    let (mut view, link) = loop {
                        if let Some(result) = entry.poll() {
                            break result?;
                        }
                        if std::time::Instant::now() >= deadline {
                            return Err("entry timed out".into());
                        }
                        std::thread::yield_now();
                    };
                    assert_eq!(link.party_panel().own_character_name, "Ari");
                    assert_eq!(view.preference_character(), parse_uuid_v7(&stack.config().character_id), "preference scope comes from the admitted selected character, even without a spatial entity capability");
                    loop {
                        if let Err(end) = view.tick(&link) {
                            assert_eq!(
                                end,
                                crate::play::PlayEnd::Ended(PublicClass::SessionUnavailable)
                            );
                            break;
                        }
                        if std::time::Instant::now() >= deadline {
                            return Err("session end timed out".into());
                        }
                        std::thread::yield_now();
                    }
                    drop(link);
                    entry.leave_play();
                }
                assert_eq!(stack.admissions.load(Ordering::SeqCst), 2);
                for (target, expected) in [
                    ("GET /v1/client/directory", 4),
                    ("POST /oauth/token", 2),
                    ("POST /api/v1/game-auth/tickets", 2),
                    ("POST /v1/login", 2),
                ] {
                    assert_eq!(
                        super::test_support::count(&stack.requests(), target),
                        expected,
                        "{target}"
                    );
                }
                entry.shutdown();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "re-entry test thread failed")?
        .map_err(Into::into)
}

#[test]
fn an_unreachable_first_address_falls_through_to_the_next() -> TestResult {
    let stack = Stack::start(vec![1100])?;
    let root = CertificateDer::from(std::fs::read(&stack.root_path)?);
    let dead = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let live = SocketAddr::from(([127, 0, 0, 1], stack.game_port));
    let connected = stack.servers.block_on(async {
        (
            connect_any(&[dead], "localhost", &root).await.is_some(),
            connect_any(&[dead, live], "localhost", &root)
                .await
                .is_some(),
        )
    })?;
    stack.finish();
    assert_eq!(connected, (false, true));
    Ok(())
}

#[test]
fn configured_character_is_only_a_preselect() -> TestResult {
    let stack = Stack::start(vec![1105])?;
    let mut config = stack.config();
    config.character_id.clear();
    assert_eq!(
        stack.entry(config)?,
        GameplayEntryError::Rejected(PublicClass::SessionUnavailable)
    );
    let requests = stack.requests();
    let owner = requests
        .iter()
        .position(|r| r.starts_with("GET /api/v1/game-auth/native-characters"))
        .ok_or("owner read")?;
    let ticket = requests
        .iter()
        .position(|r| r.starts_with("POST /api/v1/game-auth/tickets"))
        .ok_or("ticket")?;
    assert!(owner < ticket);
    let gateway = requests
        .iter()
        .find(|r| r.starts_with("POST /v1/login"))
        .ok_or("gateway")?;
    assert!(gateway.contains("01890a5d-ac96-774b-bcce-b302099a8058"));
    assert!(gateway.contains(r#""channel_id":"01890a5d-ac96-774b-bcce-b302099a805a""#));
    stack.finish();
    Ok(())
}

#[test]
fn terminal_refusal_is_its_public_class_without_retry() -> TestResult {
    // 1105 ADMISSION_GRANT_REPLAYED: SECURITY_TERMINAL, SESSION_UNAVAILABLE.
    let stack = Stack::start(vec![1105])?;
    assert_eq!(
        stack.entry(stack.config())?,
        GameplayEntryError::Rejected(PublicClass::SessionUnavailable)
    );
    let requests = stack.requests();
    for (target, expected) in [
        ("GET /v1/client/directory", 2),
        ("POST /oauth/token", 1),
        ("POST /api/v1/game-auth/tickets", 1),
        ("POST /v1/login", 1),
    ] {
        assert_eq!(
            super::test_support::count(&requests, target),
            expected,
            "{target}"
        );
    }
    let token = requests
        .iter()
        .find(|request| request.starts_with("POST /oauth/token"))
        .cloned()
        .unwrap_or_default();
    assert!(token.contains("code=code-1"));
    assert!(token.contains("code_verifier="));
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
    stack.finish();
    Ok(())
}

#[test]
fn account_character_conflict_preserves_the_public_class_without_retry() -> TestResult {
    let stack = Stack::start(vec![1113])?;
    let error = stack.entry(stack.config())?;
    assert_eq!(error, GameplayEntryError::AccountCharacterConflict);
    assert_eq!(error.class(), "rejected_session_unavailable");
    assert_eq!(super::entry_log_class(&error), "play_unavailable");
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
    stack.finish();
    Ok(())
}

#[test]
fn not_yet_valid_retries_the_same_grant_three_times() -> TestResult {
    let stack = Stack::start(vec![1103])?;
    assert_eq!(
        stack.entry(stack.config())?,
        GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable)
    );
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 4);
    assert_eq!(
        super::test_support::count(&stack.requests(), "POST /v1/login"),
        1
    );
    stack.finish();
    Ok(())
}

#[test]
fn capacity_exceeded_retries_once() -> TestResult {
    let stack = Stack::start(vec![1115])?;
    assert_eq!(
        stack.entry(stack.config())?,
        GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable)
    );
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 2);
    stack.finish();
    Ok(())
}

#[test]
fn reconciliation_repeats_the_gateway_login_with_the_same_attempt() -> TestResult {
    let stack = Stack::start(vec![1106, 1105])?;
    assert_eq!(
        stack.entry(stack.config())?,
        GameplayEntryError::Rejected(PublicClass::SessionUnavailable)
    );
    let logins = stack
        .requests()
        .into_iter()
        .filter(|request| request.starts_with("POST /v1/login"))
        .collect::<Vec<_>>();
    assert_eq!(logins.len(), 2);
    assert_eq!(logins.first(), logins.get(1));
    assert_eq!(
        super::test_support::count(&stack.requests(), "POST /api/v1/game-auth/tickets"),
        1
    );
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 2);
    stack.finish();
    Ok(())
}

#[test]
fn configuration_is_read_only_when_the_platform_is_set() -> TestResult {
    assert!(NativeLoginConfig::from_env(|_name| None)?.is_none());
    let partial = NativeLoginConfig::from_env(|name| {
        (name == "OTERYN_PLATFORM_URL").then(|| "https://platform.test/".to_owned())
    });
    assert_eq!(
        partial.err(),
        Some(NativeLoginSettingError::Missing("OTERYN_GATEWAY_URL"))
    );
    let config =
        NativeLoginConfig::from_env(|name| Some(format!("{name}-value")))?.ok_or("configured")?;
    assert_eq!(config.character_id, "OTERYN_CHARACTER_ID-value");
    assert!(!format!("{config:?}").contains("OTERYN_OAUTH_CLIENT_ID"));
    Ok(())
}

#[test]
fn login_form_drives_existing_browser_gateway_and_admission() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                use crate::native_login::{LoginForm, LoginSettings};
                let stack = Stack::start_with_frames(Vec::new(), test_support::admitted_frames())?;
                let config = stack.config();
                let mut form = LoginForm::new(LoginSettings::from_values([
                    config.platform_url.clone(),
                    config.gateway_url.clone(),
                    config.oauth_client_id.clone(),
                    config.world_ref.clone(),
                    config.character_id.clone(),
                    config.dev_root.to_string_lossy().into_owned(),
                ]));
                let mut submitted = form.submit()?;
                // The fixture browser follows the real loopback OAuth callback, without launching a desktop browser.
                submitted.open_browser = config.open_browser;
                submitted.select_character = config.select_character;
                submitted.channel_ref = config.channel_ref;
                submitted.retry_unit = config.retry_unit;
                let mut entry = crate::reentry::Reentry::new(crate::ClientBootstrap::new()?);
                assert!(entry.configure(submitted.clone()));
                assert!(entry.request());
                assert!(!entry.configure(submitted));
                assert!(!entry.request());
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    if let Some(result) = entry.poll() {
                        form.finish(result.as_ref().map(|_| ()).map_err(Clone::clone));
                        assert!(result.is_ok());
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err("form admission timed out".into());
                    }
                    std::thread::yield_now();
                }
                assert_eq!(form.message(), "Connected.");
                assert_eq!(
                    test_support::count(&stack.requests(), "POST /api/v1/game-auth/tickets"),
                    1
                );
                assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
                entry.shutdown();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "login form scenario thread failed")?
        .map_err(Into::into)
}

#[test]
fn confirmed_gateway_update_refusal_reaches_the_login_form() -> TestResult {
    use crate::native_login::{LoginForm, LoginSettings};
    use oteryn_platform_client::{native_login::ReleaseIdentity, updates::UpdateChannel};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack = Stack::start(vec![])?;
                let config = stack.config();
                let release = ReleaseIdentity::new(UpdateChannel::Stable, "fixture-release", 4)
                    .ok_or("fixture release identity")?;
                let url = "https://oteryn.com/download";
                stack.refuse_login(409, r#"{"protocol_version":2,"attempt_ref":null,"error":{"code":"NATIVE_LOGIN_CLIENT_UPDATE_REQUIRED","public_class":"CLIENT_UPDATE_REQUIRED"},"update":{"update_channel":"stable","minimum_release_sequence":5,"current_release_sequence":6,"manual_download_url":"https://oteryn.com/download"}}"#)?;
                let mut form = LoginForm::new(LoginSettings::from_values([
                    config.platform_url.clone(),
                    config.gateway_url.clone(),
                    config.oauth_client_id.clone(),
                    config.world_ref.clone(),
                    config.character_id.clone(),
                    config.dev_root.to_string_lossy().into_owned(),
                ]));
                let mut submitted = form.submit()?;
                submitted.open_browser = config.open_browser;
                submitted.select_character = config.select_character;
                submitted.channel_ref = config.channel_ref;
                submitted.retry_unit = config.retry_unit;
                submitted.preference_path = config.preference_path;
                submitted.device_sessions = config.device_sessions;
                let result = stack.servers.block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        crate::build_info::LOGIN_RELEASE_FIXTURE.scope(
                            (submitted.gateway_url.clone(), release),
                            super::enter(&submitted, CancellationToken::new()),
                        ),
                    ).await
                })??;
                let error = result.err().ok_or("build gate admitted an old client")?;
                assert_eq!(error, GameplayEntryError::ClientUpdateRequired {
                    manual_download_url: url.to_owned(),
                    updater_started: false,
                });
                form.finish(Err(error));
                assert!(form.message().contains(url));
                assert!(form.submit().is_err());
                let requests = stack.requests();
                let mut logins = requests.iter().filter_map(|request| request.strip_prefix("POST /v1/login "));
                let request: serde_json::Value = serde_json::from_str(logins.next().ok_or("missing gateway login")?)?;
                assert_eq!(request["offer"]["release"]["release_id"], "fixture-release");
                assert!(logins.next().is_none());
                assert_eq!(stack.admissions.load(Ordering::SeqCst), 0);
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "build gate scenario thread failed")?
        .map_err(Into::into)
}

#[test]
fn empty_account_create_and_refresh_never_issue_a_ticket() -> TestResult {
    for suffix in ["", "?source=game#login"] {
        empty_account_create_and_refresh_case(suffix)?;
    }
    Ok(())
}

fn empty_account_create_and_refresh_case(suffix: &str) -> TestResult {
    use crate::character_selection::SelectionAction;
    use std::sync::{Arc, atomic::AtomicUsize};
    let stack = Stack::start_with_account(vec![], vec![], true)?;
    let mut config = stack.config();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    config.select_character = Arc::new(move |rows, _, _| {
        assert!(rows.is_empty());
        match seen.fetch_add(1, Ordering::SeqCst) {
            0 => SelectionAction::Create,
            1 => SelectionAction::Refresh,
            _ => SelectionAction::Cancel,
        }
    });
    let opener = config.open_browser.clone();
    let create_url = format!("{}account/characters/create", config.platform_url);
    config.platform_url.push_str(suffix);
    let opened = Arc::new(AtomicUsize::new(0));
    let created = opened.clone();
    config.open_browser = Arc::new(move |url| {
        if url == create_url {
            created.fetch_add(1, Ordering::SeqCst);
            true
        } else {
            opener(url)
        }
    });
    assert_eq!(
        stack.entry(config)?,
        GameplayEntryError::Rejected(PublicClass::RetryLogin)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    let requests = stack.requests();
    assert_eq!(
        test_support::count(&requests, "GET /api/v1/game-auth/native-characters"),
        3
    );
    assert_eq!(test_support::count(&requests, "POST /oauth/token"), 1);
    assert_eq!(
        test_support::count(&requests, "POST /api/v1/game-auth/tickets"),
        0
    );
    stack.finish();
    Ok(())
}

#[test]
fn selection_cannot_enter_an_unowned_character_or_channel() -> TestResult {
    use crate::character_selection::SelectionAction;
    use std::sync::Arc;
    for channel_id in [
        None,
        Some("01890a5d-ac96-774b-bcce-b302099a8000".to_owned()),
    ] {
        let stack = Stack::start(vec![])?;
        let mut config = stack.config();
        config.select_character = Arc::new(move |rows, _, _| SelectionAction::Play {
            character_id: if channel_id.is_none() {
                "01890a5d-ac96-774b-bcce-b302099a8000".into()
            } else {
                rows[0].character.character_id.clone()
            },
            channel_id: channel_id.clone(),
        });
        assert_eq!(
            stack.entry(config)?,
            GameplayEntryError::Rejected(PublicClass::RetryLogin)
        );
        assert_eq!(
            test_support::count(&stack.requests(), "POST /api/v1/game-auth/tickets"),
            0
        );
        stack.finish();
    }
    Ok(())
}

#[test]
fn missing_gameplay_root_does_not_preempt_gateway_refusal() -> TestResult {
    let stack = Stack::start(vec![])?;
    let config = stack.config();
    std::fs::remove_file(&config.dev_root)?;
    // An old build gets the existing refusal code when the gate is enforcing.
    stack.refuse_login(409, r#"{"protocol_version":2,"attempt_ref":null,"error":{"code":"NATIVE_LOGIN_OFFER_UNSUPPORTED","public_class":"CLIENT_UPDATE_REQUIRED"}}"#)?;
    let result = stack.entry(config)?;
    let requests = stack.requests();
    assert_eq!(test_support::count(&requests, "POST /v1/login"), 1);
    assert_eq!(stack.admissions.load(Ordering::SeqCst), 0);
    assert_eq!(
        result,
        GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired)
    );
    stack.finish();
    Ok(())
}

#[test]
fn c2d_picker_cancel_persists_opt_out_after_lock_timeout() -> TestResult {
    use crate::{character_selection::SelectionAction, play::MiscellaneousPreferences};
    use std::{sync::Arc, time::Duration};
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let sidecar = path.with_extension("session-options.json");
    MiscellaneousPreferences {
        remember_device: true,
        ..Default::default()
    }
    .save(&sidecar)?;
    let stack = Stack::start_with_account(vec![], vec![], true)?;
    let mut config = stack.config();
    config.preference_path = Some(path);
    let held = crate::atomic_file::lock(&sidecar)?;
    let (cancel, release) = std::sync::mpsc::channel();
    let unlock = std::thread::spawn(move || {
        if release.recv_timeout(Duration::from_secs(5)).is_ok() {
            std::thread::sleep(Duration::from_millis(1300));
        }
        drop(held);
    });
    let picker_config = config.clone();
    config.select_character = Arc::new(move |_, _, _| {
        assert!(cancel.send(()).is_ok());
        assert!(picker_config.record_picker_opt_out(|| ()).is_ok());
        SelectionAction::Cancel
    });
    assert_eq!(
        stack.entry(config)?,
        GameplayEntryError::Rejected(PublicClass::RetryLogin)
    );
    unlock.join().map_err(|_| "lock holder panicked")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while MiscellaneousPreferences::read(&sidecar)?.remember_device {
        assert!(
            std::time::Instant::now() < deadline,
            "opt-out retry timed out"
        );
        std::thread::yield_now();
    }
    assert!(!MiscellaneousPreferences::read(&sidecar)?.remember_device);
    stack.finish();
    Ok(())
}

#[test]
fn refused_admission_closes_world_updates_without_a_probe() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack = Stack::start(vec![1115])?;
                let config = stack.config();
                let runtime = oteryn_client_runtime::ClientRuntime::new()?;
                runtime.block_on(async {
                    let (sender, updates) = tokio::sync::watch::channel(None);
                    let result = tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        enter_observed(&config, CancellationToken::new(), None, Some(sender)),
                    )
                    .await?;
                    assert_eq!(
                        result.err(),
                        Some(GameplayEntryError::Rejected(
                            PublicClass::TemporarilyUnavailable
                        ))
                    );
                    assert!(updates.has_changed().is_err());
                    assert!(updates.borrow().is_none());
                    Ok::<_, Box<dyn std::error::Error>>(())
                })??;
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "refused World probe test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn native_login_admits_before_stalled_world_information() -> TestResult {
    use super::test_support::StalledWorldProbe;
    use std::{sync::Arc, time::Duration};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let probe = Arc::new(StalledWorldProbe::default());
                let stack = Stack::start_with_stalled_world_probe(Arc::clone(&probe))?;
                let config = stack.config();
                let runtime = oteryn_client_runtime::ClientRuntime::new()?;
                runtime.block_on(async {
                    let (info, mut updates) = tokio::sync::watch::channel(None);
                    let result = tokio::time::timeout(
                        Duration::from_secs(5),
                        enter_observed(&config, CancellationToken::new(), None, Some(info)),
                    )
                    .await?;
                    assert!(
                        result.is_ok(),
                        "short-lived grant expired while World information stalled"
                    );
                    assert!(
                        updates.borrow().is_none(),
                        "admission waited for World information"
                    );
                    tokio::time::timeout(Duration::from_secs(1), probe.started.notified()).await?;
                    assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
                    probe.release.notify_one();
                    let text = tokio::time::timeout(
                        Duration::from_secs(1),
                        updates.wait_for(Option::is_some),
                    )
                    .await??;
                    assert!(
                        text.as_deref()
                            .is_some_and(|text| text.contains("Players online: 17"))
                    );
                    Ok::<_, Box<dyn std::error::Error>>(())
                })??;
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "native World information test thread panicked")?
        .map_err(Into::into)
}

#[cfg(not(windows))]
/// Enters with `change` applied to the stack's settings; returns the Channel entered.
fn entered_channel(
    change: fn(&mut NativeLoginConfig),
    stack: fn() -> Result<Stack, Box<dyn std::error::Error>>,
) -> TestResult {
    use std::time::{Duration, Instant};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                let stack = stack()?;
                let mut config = stack.config();
                change(&mut config);
                let expected = config.channel_switch.as_ref().map_or_else(
                    || stack.config().channel_ref,
                    |(_, channel)| channel.clone(),
                );
                let client = crate::ClientBootstrap::new()?.with_native_login(config);
                let mut entry = crate::reentry::Reentry::new(client);
                assert!(entry.request());
                let deadline = Instant::now() + Duration::from_secs(10);
                let result = loop {
                    if let Some(result) =
                        entry.poll_with_admission(|admitted| admitted.channel_id().to_owned())
                    {
                        break result;
                    }
                    if Instant::now() >= deadline {
                        return Err("entry timed out".into());
                    }
                    std::thread::yield_now();
                };
                let (_, _link, channel) = result?;
                assert_eq!(channel, expected);
                entry.shutdown();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "entry panicked")?
        .map_err(Into::into)
}

#[cfg(not(windows))]
#[test]
fn headless_entry_takes_the_only_channel_of_the_world() -> TestResult {
    entered_channel(
        |config| config.channel_ref = String::new(),
        || Stack::start_with_frames(Vec::new(), super::test_support::admitted_frames()),
    )
}

#[cfg(not(windows))]
#[test]
fn a_channel_switch_keeps_its_character_over_the_preselected_one() -> TestResult {
    entered_channel(
        |config| {
            config.channel_switch = Some((
                config.character_id.clone(),
                super::test_support::channel_node::CHANNEL_B.into(),
            ));
            config.character_id = "01890a5d-ac96-774b-bcce-b302099a8000".into();
        },
        Stack::start_two_channels,
    )
}

/// Quick login needs a device attempt; without one the choosers come before the browser.
#[cfg(not(windows))]
#[test]
fn a_saved_channel_without_a_device_attempt_is_chosen_before_the_sign_in() -> TestResult {
    use crate::character_selection::TopologySelection;
    use std::sync::{Arc, Mutex};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> TestResult {
                let stack = Stack::start_two_channels()?;
                let folder = tempfile::tempdir()?;
                let mut config = stack.config();
                let device = Arc::new(crate::device_login::DeviceLogin::test_fixture(
                    folder.path().into(),
                ));
                device.remember_entry(
                    &config.character_id,
                    &TopologySelection {
                        world_id: config.world_ref.clone(),
                        channel_id: super::test_support::channel_node::CHANNEL_B.into(),
                    },
                );
                // Another entry holds the credential, so this one gets no device attempt.
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let held = runtime.block_on(device.hold_session_for_reentry_test());
                config.device_sessions = Arc::clone(&device);
                config.session_options = Some(crate::play::MiscellaneousPreferences {
                    stay_logged_in: true,
                    remember_device: true,
                    quick_login: true,
                    ..Default::default()
                });
                config.character_id = String::new();
                let pick = TopologySelection {
                    world_id: config.world_ref.clone(),
                    channel_id: config.channel_ref.clone(),
                };
                let order = Arc::new(Mutex::new(Vec::new()));
                let log = Arc::clone(&order);
                config.select_topology = Some(Arc::new(move |_, _, _, _| {
                    if let Ok(mut order) = log.lock() {
                        order.push("chooser");
                    }
                    Some(pick.clone())
                }));
                let log = Arc::clone(&order);
                config.open_browser = Arc::new(move |_| {
                    if let Ok(mut order) = log.lock() {
                        order.push("browser");
                    }
                    false
                });
                stack.entry(config)?;
                let shown = order.lock().map_err(|_| "order lock poisoned")?.clone();
                assert_eq!(shown, ["chooser", "browser"]);
                drop(held);
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "entry panicked")?
        .map_err(Into::into)
}

#[cfg(not(windows))]
#[test]
fn only_an_admitted_entry_replaces_the_one_quick_login_repeats() -> TestResult {
    use crate::account_services::test_server::test_thread;
    use crate::character_selection::TopologySelection;

    test_thread(|| {
        for admitted in [false, true] {
            let stack = if admitted {
                Stack::start_with_frames(Vec::new(), super::test_support::admitted_frames())?
            } else {
                Stack::start(vec![1105])?
            };
            let folder = tempfile::tempdir()?;
            let mut config = stack.config();
            config.device_sessions = std::sync::Arc::new(
                crate::device_login::DeviceLogin::test_fixture(folder.path().into()),
            );
            config.device_sessions.remember_entry(
                "last-working",
                &TopologySelection {
                    world_id: "old-world".into(),
                    channel_id: "old-channel".into(),
                },
            );
            let expected = if admitted {
                config.character_id.clone()
            } else {
                "last-working".into()
            };
            let client = crate::ClientBootstrap::new()?.with_native_login(config);
            let mut entry = crate::reentry::Reentry::new(client);
            assert!(entry.request());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let entered = loop {
                if let Some(result) = entry.poll() {
                    break result.is_ok();
                }
                if std::time::Instant::now() >= deadline {
                    return Err("entry timed out".into());
                }
                std::thread::yield_now();
            };
            assert_eq!(entered, admitted);
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(folder.path().join("last-character.json"))?)?;
            assert_eq!(saved["character"], expected.as_str());
            entry.shutdown();
            stack.finish();
        }
        Ok(())
    })
}
