use oteryn_client::character_selection::SelectionAction;
use oteryn_client::native_login::{LoginForm, LoginSettings};
use oteryn_client::{ClientBootstrap, GameplayEntryError, reentry::Reentry};
use oteryn_platform_client::native_login::{PublicClass, parse_uuid_v7};
use oteryn_protocol_oteryn::{
    ChannelId, FoundationProtocolError, ServerAcceptedValue, decode_wire_envelope,
    encode_protocol_error, encode_server_accepted,
};
use rustls::pki_types::PrivatePkcs8KeyDer;
use serde_json::{Value, json};
use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_rustls::TlsAcceptor;
use url::Url;

#[path = "../../../crates/client-play/src/native_entry/test_support/admitted.rs"]
mod recorded_join;

type Error = Box<dyn std::error::Error + Send + Sync>;
type TestResult = Result<(), Error>;
const WORLD: &str = "019a5f4a-3000-7000-8000-000000000004";
const CHANNEL: &str = "019a5f4a-3000-7000-8000-000000000005";
const OTHER_CHANNEL: &str = "019a5f4a-3000-7000-8000-000000000006";
const CHARACTER: &str = "019a5f4a-3000-7000-8000-000000000008";
const DIRECTORY: &str = include_str!(
    "../../../docs/contracts/fixtures/client-directory-v1/directory-three-channels.json"
);
const GRANT: &str = "eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl";
const DEADLINE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
enum Reply {
    Accepted,
    Expired,
    Used,
    WrongChannel,
    UntrustedTls,
    FullQueue,
}

#[test]
fn browser_authentication_precedes_roster_choice_and_playable_admission() -> TestResult {
    // Crystal 201189f8 src/server/network/protocol/protocollogin.cpp:53-100
    // authenticates before returning the roster. protocolgame.cpp:722-743,
    // 765-778 refuses before placement or enables play after successful placement.
    // Tibia manual §2.4.2, captured 2026-09-28 in
    // docs/reference/tibia-manual/starting.md:61-63, likewise requires character choice
    // after successful authentication. Oteryn supplies the identity via browser OAuth.
    browser_login(Reply::Accepted)
}

#[test]
fn expired_game_grant_clears_browser_admission_and_requests_fresh_login() -> TestResult {
    browser_login(Reply::Expired)
}

#[test]
fn used_game_grant_clears_browser_admission_and_requests_fresh_login() -> TestResult {
    browser_login(Reply::Used)
}

#[test]
fn acceptance_for_another_channel_does_not_enter_play() -> TestResult {
    browser_login(Reply::WrongChannel)
}

#[test]
fn untrusted_game_certificate_cannot_send_bootstrap_or_enter_play() -> TestResult {
    browser_login(Reply::UntrustedTls)
}

#[test]
fn full_wait_queue_refuses_login_after_the_single_capacity_retry() -> TestResult {
    browser_login(Reply::FullQueue)
}

fn browser_login(reply: Reply) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(reply))?
        .join()
        .map_err(|_| "browser admission thread panicked")?
}

fn scenario(reply: Reply) -> TestResult {
    let platform = TcpListener::bind("127.0.0.1:0")?;
    let game = TcpListener::bind("127.0.0.1:0")?;
    let platform_url = format!("http://{}/", platform.local_addr()?);
    let game_port = game.local_addr()?.port();
    platform.set_nonblocking(true)?;
    game.set_nonblocking(true)?;

    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("root.der");
    let trusted = if matches!(reply, Reply::UntrustedTls) {
        rcgen::generate_simple_self_signed(vec!["localhost".into()])?.cert
    } else {
        certificate.cert.clone()
    };
    std::fs::write(&root, trusted.der())?;
    let key = PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der());
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(vec![certificate.cert.der().clone()], key.into())?;
    tls.alpn_protocols = vec![b"oteryn-game/1".to_vec()];

    let selected = Arc::new(AtomicBool::new(false));
    let selected_by_client = Arc::clone(&selected);
    let mut form = LoginForm::new(LoginSettings::from_values([
        platform_url.clone(),
        platform_url,
        "native-public-client".into(),
        WORLD.into(),
        CHARACTER.into(),
        root.to_string_lossy().into_owned(),
    ]));
    let mut config = form.submit()?;
    config.channel_ref = CHANNEL.into();
    config.retry_unit = Duration::ZERO;
    config.device_sessions = Default::default();
    config.open_browser = Arc::new(|url| complete_browser(url).is_ok());
    config.select_character = Arc::new(move |roster, preselect, _| {
        assert_eq!(preselect, CHARACTER);
        assert_eq!(roster.len(), 1);
        assert_eq!(roster[0].character.character_id, CHARACTER);
        assert_eq!(roster[0].channels.len(), 1);
        assert_eq!(roster[0].channels[0].id, CHANNEL);
        assert!(!selected_by_client.swap(true, Ordering::SeqCst));
        SelectionAction::Play {
            character_id: CHARACTER.into(),
            channel_id: Some(CHANNEL.into()),
        }
    });

    let (finished, mut admission_finished) = tokio::sync::oneshot::channel();
    let server = std::thread::Builder::new().stack_size(64 << 20).spawn(
        move || -> Result<usize, Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let platform = tokio::net::TcpListener::from_std(platform)?;
                    let game = tokio::net::TcpListener::from_std(game)?;
                    tokio::time::timeout(DEADLINE, async {
                        serve_platform(platform, game_port, &selected).await?;
                        let acceptor = TlsAcceptor::from(Arc::new(tls));
                        let mut attempts = 0;
                        if matches!(reply, Reply::FullQueue) {
                            // Each bootstrap is counted before sending its refusal. Keep
                            // listening until admission ends or an extra retry arrives.
                            while attempts < 3 {
                                tokio::select! {
                                    biased;
                                    result = serve_game(&game, &acceptor, reply, || attempts += 1) => result?,
                                    _ = &mut admission_finished => break,
                                }
                            }
                        } else {
                            serve_game(&game, &acceptor, reply, || {}).await?;
                        }
                        Ok(attempts)
                    })
                    .await?
                })
        },
    )?;

    let mut entry = Reentry::new(ClientBootstrap::new()?.with_native_login(config));
    assert!(entry.request());
    let deadline = Instant::now() + DEADLINE;
    let result = loop {
        if let Some(result) = entry.poll_with_admission(|admitted| {
            (
                admitted.character_id().to_owned(),
                admitted.world_id().to_owned(),
                admitted.channel_id().to_owned(),
            )
        }) {
            break result;
        }
        assert!(
            Instant::now() < deadline,
            "native admission did not complete"
        );
        std::thread::yield_now();
    };
    assert!(!entry.is_entering());
    assert!(
        entry.poll().is_none(),
        "admission must publish exactly once"
    );
    let _ = finished.send(());
    let attempts = server.join().map_err(|_| "scripted peer panicked")??;
    if matches!(reply, Reply::FullQueue) {
        assert_eq!(attempts, 2, "one initial attempt and one capacity retry");
    }
    assert!(form.pending());
    form.finish(result.as_ref().map(|_| ()).map_err(Clone::clone));
    assert!(!form.pending());
    match reply {
        Reply::Accepted => {
            let (_, _, (character, world, channel)) = result?;
            assert_eq!(
                (character.as_str(), world.as_str(), channel.as_str()),
                (CHARACTER, WORLD, CHANNEL)
            );
            assert_eq!(form.message(), "Connected.");
            assert!(
                !entry.request(),
                "playing client cannot submit another login"
            );
        }
        Reply::Expired => {
            assert_eq!(
                result.err(),
                Some(GameplayEntryError::Rejected(PublicClass::RetryLogin))
            );
            assert_eq!(form.submit_caption(), "Retry sign-in");
        }
        Reply::Used => {
            assert_eq!(
                result.err(),
                Some(GameplayEntryError::Rejected(
                    PublicClass::SessionUnavailable
                ))
            );
            assert!(form.message().contains("sign in again"));
        }
        Reply::WrongChannel => {
            assert_eq!(result.err(), Some(GameplayEntryError::TopologyUnavailable));
            assert!(form.message().contains("World or Channel is unavailable"));
        }
        Reply::UntrustedTls | Reply::FullQueue => {
            assert_eq!(
                result.err(),
                Some(GameplayEntryError::Rejected(
                    PublicClass::TemporarilyUnavailable
                ))
            );
            assert!(form.message().contains("Connection unavailable."));
        }
    }
    entry.shutdown();
    Ok(())
}

fn complete_browser(url: &str) -> TestResult {
    let url = Url::parse(url)?;
    assert_eq!(url.path(), "/oauth/authorize");
    let params: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
    assert_eq!(
        params.get("scope").map(|scope| scope.as_ref()),
        Some("game:ticket")
    );
    let redirect = Url::parse(params.get("redirect_uri").ok_or("redirect URI")?)?;
    let state = params.get("state").ok_or("OAuth state")?;
    let host = redirect.host_str().ok_or("redirect host")?;
    let port = redirect.port().ok_or("redirect port")?;
    let mut connection = TcpStream::connect((host, port))?;
    connection.set_write_timeout(Some(DEADLINE))?;
    write!(
        connection,
        "GET {}?code=browser-code&state={state} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n",
        redirect.path()
    )?;
    // The runtime may be calling the opener on the same thread as the callback executor.
    // The loopback listener is already bound and will read this request after the opener returns.
    Ok(())
}

async fn serve_platform(
    listener: tokio::net::TcpListener,
    game_port: u16,
    selected: &AtomicBool,
) -> TestResult {
    for expected in [
        "GET /v1/client/directory",
        "POST /oauth/token",
        "GET /api/v1/game-auth/native-characters",
        "GET /v1/client/directory",
        "POST /api/v1/game-auth/tickets",
        "POST /v1/login",
    ] {
        let mut stream = loop {
            let (stream, _) = listener.accept().await?;
            let mut stream = BufReader::new(stream);
            if !optional_probe(&mut stream).await {
                break stream;
            }
        };
        let body = expect_platform_request(&mut stream, expected).await?;
        let response = match expected {
            "GET /v1/client/directory" => DIRECTORY.to_owned(),
            "POST /oauth/token" => {
                let body = std::str::from_utf8(&body)?;
                assert!(body.split('&').any(|part| part == "code=browser-code"));
                json!({"token_type":"Bearer","access_token":"browser-token","expires_in":300,"scope":"game:ticket"}).to_string()
            }
            "GET /api/v1/game-auth/native-characters" => json!({
                "protocol_version":2,"characters":[{"character_id":CHARACTER,"world_id":WORLD,"name":"Roster Knight","availability":"AVAILABLE"}]
            }).to_string(),
            "POST /api/v1/game-auth/tickets" => {
                assert!(selected.load(Ordering::SeqCst), "ticket issued before roster choice");
                json!({"protocol_version":1,"ticket":"browser-ticket","expires_in":60}).to_string()
            }
            "POST /v1/login" => {
                let request = serde_json::from_slice::<Value>(&body)?;
                assert_eq!(request["character_id"], CHARACTER);
                assert_eq!(request["channel_id"], CHANNEL);
                json!({
                    "protocol_version":2,"attempt_ref":request["attempt_ref"],"world_id":WORLD,"channel_id":CHANNEL,
                    "endpoint":{"host":"127.0.0.1","port":game_port,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
                    "grant":{"profile":"oteryn-pre-admission-v1","token":GRANT,"valid_for_seconds":30}
                }).to_string()
            }
            _ => return Err("unexpected fixture route".into()),
        };
        respond(stream.get_mut(), "200 OK", &response).await?;
    }
    Ok(())
}

/// Answers the optional latency probe request of the open picker. The picker may drop that
/// request at any time, so a connection without a request counts as one too.
async fn optional_probe(
    stream: &mut BufReader<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>,
) -> bool {
    let probe = match stream.fill_buf().await {
        Ok(start) => start.is_empty() || start.starts_with(b"GET /v1/client/channel-probes "),
        Err(_) => true,
    };
    if probe {
        let _ = respond(stream.get_mut(), "404 Not Found", "{}").await;
    }
    probe
}

async fn expect_platform_request(
    stream: &mut BufReader<impl tokio::io::AsyncRead + Unpin>,
    route: &str,
) -> Result<Vec<u8>, Error> {
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    assert_eq!(line.trim_end(), format!("{route} HTTP/1.1"));
    let mut length = 0;
    loop {
        line.clear();
        assert_ne!(
            stream.read_line(&mut line).await?,
            0,
            "truncated request headers"
        );
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse()?;
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    Ok(body)
}

async fn respond(
    stream: &mut (impl tokio::io::AsyncWrite + Unpin),
    status: &str,
    response: &str,
) -> TestResult {
    stream.write_all(format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()
    ).as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

async fn serve_game(
    listener: &tokio::net::TcpListener,
    acceptor: &TlsAcceptor,
    reply: Reply,
    on_bootstrap: impl FnOnce(),
) -> TestResult {
    let (mut tls, request) = loop {
        let (stream, _) = listener.accept().await?;
        let tls = acceptor.accept(stream).await;
        if matches!(reply, Reply::UntrustedTls) {
            assert!(
                tls.is_err(),
                "an untrusted TLS peer completed its handshake"
            );
            return Ok(());
        }
        let mut tls = tls?;
        let request = oteryn_session::read_frame(&mut tls).await?;
        // The Bevy caller also probes World information concurrently with admission.
        if let Some(world_id) = oteryn_protocol_oteryn::daily_boost::login::decode_request(&request)
        {
            assert_eq!(Some(world_id), parse_uuid_v7(WORLD));
            tls.shutdown().await?;
            continue;
        }
        break (tls, request);
    };
    let envelope = decode_wire_envelope(&request)?;
    let bootstrap = envelope.client_bootstrap()?;
    assert_eq!(
        Some(*bootstrap.character_id.as_bytes()),
        parse_uuid_v7(CHARACTER)
    );
    assert_eq!(bootstrap.admission_material, GRANT.as_bytes());
    on_bootstrap();

    let frames = match reply {
        Reply::Expired => vec![encode_protocol_error(
            FoundationProtocolError::AdmissionGrantExpired,
            0,
        )?],
        Reply::Used => vec![encode_protocol_error(
            FoundationProtocolError::AdmissionGrantReplayed,
            0,
        )?],
        Reply::FullQueue => vec![encode_protocol_error(
            FoundationProtocolError::AdmissionCapacityExceeded,
            0,
        )?],
        Reply::Accepted | Reply::WrongChannel => {
            let mut frames = recorded_join::admitted_frames();
            if matches!(reply, Reply::WrongChannel) {
                let accepted = decode_wire_envelope(&frames[0])?;
                let accepted = oteryn_protocol_oteryn::decode_server_accepted(accepted.payload())?;
                frames[0] = encode_server_accepted(&ServerAcceptedValue {
                    game_session_id: accepted.game_session_id,
                    world_id: accepted.world_id,
                    channel_id: ChannelId::decode(
                        &parse_uuid_v7(OTHER_CHANNEL).ok_or("fixture Channel ID")?,
                    )?,
                    connection_generation: accepted.connection_generation,
                    current_server_sequence: accepted.current_server_sequence,
                    next_command_id: accepted.next_command_id,
                    schema_revision: accepted.schema_revision,
                    selected_capabilities: &accepted.selected_capabilities,
                })?;
            }
            frames
        }
        Reply::UntrustedTls => return Err("unexpected trusted connection".into()),
    };
    for frame in frames {
        oteryn_session::write_frame(&mut tls, &frame).await?;
    }
    tls.shutdown().await?;
    Ok(())
}

mod device {
    use super::*;
    use oteryn_client::device_login::{DeviceLogin, vault::Vault};
    use oteryn_client::play::MiscellaneousPreferences;
    use oteryn_foundation::CancellationToken;
    use oteryn_platform_client::{
        PlatformClientConfig, device_sessions::now, native_login::NativeLoginClient,
    };
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    use std::sync::{Mutex, atomic::AtomicUsize};

    const CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";
    const DEVICE_ROSTER: &str = "POST /api/v1/game-auth/device-sessions/native-characters";
    const DEVICE_TICKET: &str = "POST /api/v1/game-auth/device-sessions/tickets";
    const ENROLL: &str = "POST /api/v1/game-auth/device-sessions";
    const REVOKE: &str = "POST /api/v1/game-auth/device-sessions/revoke";
    const DIRECTORY_ROUTE: &str = "GET /v1/client/directory";

    #[test]
    fn remembered_device_selects_roster_and_enters_play_without_browser() -> TestResult {
        // Oteryn's device route in ARCH-NATIVE-DEVICE-SESSION uses the Device roster
        // and a Device ticket in place of the browser bearer routes.
        device_login(false)
    }

    #[test]
    fn revoked_remembered_device_clears_sign_in_and_cannot_reach_game() -> TestResult {
        device_login(true)
    }

    #[derive(Default)]
    struct TestVault(Mutex<Option<Vec<u8>>>);

    impl Vault for TestVault {
        fn available(&self) -> bool {
            true
        }

        fn read(&self) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.lock().map_err(|error| error.to_string())?.clone())
        }

        fn write(&self, bytes: &[u8]) -> Result<(), String> {
            *self.0.lock().map_err(|error| error.to_string())? = Some(bytes.to_vec());
            Ok(())
        }

        fn clear(&self) -> Result<(), String> {
            *self.0.lock().map_err(|error| error.to_string())? = None;
            Ok(())
        }
    }

    fn device_login(revoked: bool) -> TestResult {
        const KEY: &str = "OTERYN_F_UILOGIN_DEVICE_KEY";
        const CERT: &str = "OTERYN_F_UILOGIN_DEVICE_CERT";
        // The Platform HTTPS client reads the system trust on creation. Give each
        // subprocess its own trust store, configuration and device vault.
        let (Some(key), Some(root)) = (std::env::var_os(KEY), std::env::var_os(CERT)) else {
            let fixture = tempfile::tempdir()?;
            let certificate =
                rcgen::generate_simple_self_signed(vec!["127.0.0.1".into(), "localhost".into()])?;
            let root = fixture.path().join("root.pem");
            let key = fixture.path().join("key.der");
            std::fs::write(&root, certificate_pem(certificate.cert.der()))?;
            std::fs::write(&key, certificate.signing_key.serialize_der())?;
            let thread = std::thread::current();
            let test = thread.name().ok_or("device test name")?;
            let child = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", test])
                .env(KEY, key)
                .env(CERT, &root)
                .env("SSL_CERT_FILE", &root)
                .env("XDG_CONFIG_HOME", fixture.path())
                .status()?;
            assert!(child.success(), "isolated device sign-in failed");
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                run_device(
                    revoked,
                    std::path::Path::new(&key),
                    std::path::Path::new(&root),
                )
            })?
            .join()
            .map_err(|_| "device sign-in thread panicked")?
    }

    fn certificate_pem(der: &[u8]) -> String {
        const BASE64: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
        for bytes in der.chunks(3) {
            let first = bytes[0];
            let second = bytes.get(1).copied().unwrap_or_default();
            let third = bytes.get(2).copied().unwrap_or_default();
            pem.push(char::from(BASE64[usize::from(first >> 2)]));
            pem.push(char::from(
                BASE64[usize::from((first & 3) << 4 | second >> 4)],
            ));
            pem.push(if bytes.len() > 1 {
                char::from(BASE64[usize::from((second & 15) << 2 | third >> 6)])
            } else {
                '='
            });
            pem.push(if bytes.len() > 2 {
                char::from(BASE64[usize::from(third & 63)])
            } else {
                '='
            });
        }
        pem.push_str("\n-----END CERTIFICATE-----\n");
        pem
    }

    fn run_device(revoked: bool, key: &std::path::Path, root: &std::path::Path) -> TestResult {
        let platform = TcpListener::bind("127.0.0.1:0")?;
        let game = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("https://{}/", platform.local_addr()?);
        let port = game.local_addr()?.port();
        platform.set_nonblocking(true)?;
        game.set_nonblocking(true)?;
        let untouched_game = game.try_clone()?;
        let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_file(root)?],
            PrivatePkcs8KeyDer::from(std::fs::read(key)?).into(),
        )?;
        let mut game_tls = tls.clone();
        game_tls.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
        let vault = Arc::new(TestVault::default());
        let profile = tempfile::tempdir()?;
        let mut form = LoginForm::new(LoginSettings::from_values([
            url.clone(),
            url.clone(),
            CLIENT.into(),
            WORLD.into(),
            CHARACTER.into(),
            root.to_string_lossy().into_owned(),
        ]));
        let mut config = form.submit()?;
        config.channel_ref = CHANNEL.into();
        let preferences_path = profile.path().join("preferences.json");
        config.preference_path = Some(preferences_path.clone());
        let options = MiscellaneousPreferences {
            stay_logged_in: true,
            remember_device: true,
            ..Default::default()
        };
        options.save(&preferences_path.with_extension("session-options.json"))?;
        config.device_sessions =
            Arc::new(DeviceLogin::configured(&url, CLIENT, true).with_storage(
                profile.path().join("devices"),
                vault.clone(),
                |_| Arc::new(TestVault::default()),
            ));
        let browser_calls = Arc::new(AtomicUsize::new(0));
        let browser = browser_calls.clone();
        config.open_browser = Arc::new(move |_| {
            browser.fetch_add(1, Ordering::SeqCst);
            false
        });
        let selected = Arc::new(AtomicBool::new(false));
        let picker = selected.clone();
        config.select_character = Arc::new(move |rows, _, _| {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].character.character_id, CHARACTER);
            assert_eq!(rows[0].channels[0].id, CHANNEL);
            assert!(!picker.swap(true, Ordering::SeqCst));
            SelectionAction::Play {
                character_id: CHARACTER.into(),
                channel_id: Some(CHANNEL.into()),
            }
        });
        let server =
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || -> TestResult {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
                            let platform = tokio::net::TcpListener::from_std(platform)?;
                            let game = tokio::net::TcpListener::from_std(game)?;
                            tokio::time::timeout(DEADLINE, async {
                                serve_device(
                                    &platform,
                                    TlsAcceptor::from(Arc::new(tls)),
                                    port,
                                    revoked,
                                    &selected,
                                )
                                .await?;
                                if !revoked {
                                    serve_game(
                                        &game,
                                        &TlsAcceptor::from(Arc::new(game_tls)),
                                        Reply::Accepted,
                                        || {},
                                    )
                                    .await?;
                                }
                                Ok(())
                            })
                            .await?
                        })
                })?;

        let platform = PlatformClientConfig::new(&url)?;
        let seed = NativeLoginClient::new(&platform, &platform, CLIENT)?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let cancel = CancellationToken::new();
                let token = seed
                    .exchange_code(
                        "seed",
                        "verifier",
                        "http://127.0.0.1/callback",
                        cancel.clone(),
                    )
                    .await?;
                let mut attempt = config
                    .device_sessions
                    .begin(&seed, options, cancel.clone())
                    .await?
                    .ok_or("device enrollment unavailable")?;
                attempt.enroll(&seed, &token, cancel).await?;
                assert!(attempt.has_session());
                Ok::<(), Error>(())
            })?;

        let client = ClientBootstrap::new()?.with_native_login(config);
        let result = client.request_gameplay_entry();
        server
            .join()
            .map_err(|_| "device Platform peer panicked")??;
        form.finish(result.as_ref().map(|_| ()).map_err(Clone::clone));
        assert!(!form.pending());
        if revoked {
            assert_eq!(
                result.err(),
                Some(GameplayEntryError::Rejected(PublicClass::RetryLogin))
            );
            assert!(matches!(
                untouched_game.accept(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
            ));
            assert_eq!(browser_calls.load(Ordering::SeqCst), 1);
            assert_eq!(form.submit_caption(), "Retry sign-in");
            assert!(vault.read()?.is_none());
        } else {
            let admitted = result?;
            assert_eq!(admitted.character_id(), CHARACTER);
            assert_eq!(admitted.channel_id(), CHANNEL);
            let _ = admitted.play_view()?;
            assert_eq!(browser_calls.load(Ordering::SeqCst), 0);
            assert_eq!(form.message(), "Connected.");
        }
        client.shutdown();
        Ok(())
    }

    async fn serve_device(
        platform: &tokio::net::TcpListener,
        acceptor: TlsAcceptor,
        port: u16,
        revoked: bool,
        selected: &AtomicBool,
    ) -> TestResult {
        let mut routes = vec!["POST /oauth/token", ENROLL, DIRECTORY_ROUTE, DEVICE_ROSTER];
        if revoked {
            routes.extend([REVOKE, DIRECTORY_ROUTE]);
        } else {
            routes.extend([DIRECTORY_ROUTE, DEVICE_TICKET, "POST /v1/login"]);
        }
        let now = now()?;
        for route in routes {
            let mut stream = loop {
                let (stream, _) = platform.accept().await?;
                // A picker that closed early drops its probe request during the handshake.
                let Ok(stream) = acceptor.accept(stream).await else {
                    continue;
                };
                let mut stream = BufReader::new(stream);
                if !optional_probe(&mut stream).await {
                    break stream;
                }
            };
            let request = expect_platform_request(&mut stream, route).await?;
            let mut status = "200 OK";
            let response = match route {
                "POST /oauth/token" => json!({"token_type":"Bearer","access_token":"seed-token","expires_in":300,"scope":"game:ticket"}).to_string(),
                DIRECTORY_ROUTE => DIRECTORY.to_owned(),
                DEVICE_ROSTER | REVOKE if revoked => {
                    status = "401 Unauthorized";
                    json!({"error":"device_authorization_unavailable"}).to_string()
                }
                ENROLL | DEVICE_ROSTER | DEVICE_TICKET => {
                    let suffix = match route { ENROLL => 'A', DEVICE_ROSTER => 'E', _ => 'I' };
                    let mut device = json!({
                        "protocol_version":1,"family_id":CLIENT,
                        "device_credential":format!("otd1.{}{suffix}", "A".repeat(42)),
                        "absolute_expires_at":now + 3600,"idle_expires_at":now + 1800
                    });
                    if route == DEVICE_ROSTER {
                        device["characters"] = json!([{
                            "character_id":CHARACTER,"world_id":WORLD,
                            "name":"Roster Knight","availability":"AVAILABLE"
                        }]);
                    }
                    if route == DEVICE_TICKET {
                        assert!(selected.load(Ordering::SeqCst));
                        device["ticket"] = "device-ticket".into();
                        device["expires_in"] = 60.into();
                        device["expires_at"] = (now + 59).into();
                    }
                    device.to_string()
                }
                "POST /v1/login" => {
                    let request: Value = serde_json::from_slice(&request)?;
                    assert_eq!(request["channel_id"], CHANNEL);
                    json!({
                        "protocol_version":2,"attempt_ref":request["attempt_ref"],"world_id":WORLD,"channel_id":CHANNEL,
                        "endpoint":{"host":"127.0.0.1","port":port,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
                        "grant":{"profile":"oteryn-pre-admission-v1","token":GRANT,"valid_for_seconds":30}
                    }).to_string()
                }
                _ => return Err("unexpected device fixture route".into()),
            };
            respond(stream.get_mut(), status, &response).await?;
        }
        Ok(())
    }
}
