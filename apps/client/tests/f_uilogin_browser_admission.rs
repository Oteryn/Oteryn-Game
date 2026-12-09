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

#[path = "../src/native_entry/test_support/admitted.rs"]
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
                            serve_platform(platform, game_port, &selected).await?;
                            let acceptor = TlsAcceptor::from(Arc::new(tls));
                            serve_game(&game, &acceptor, reply).await?;
                            if matches!(reply, Reply::FullQueue) {
                                serve_game(&game, &acceptor, reply).await?;
                            }
                            Ok(())
                        })
                        .await?
                    })
            })?;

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
    server.join().map_err(|_| "scripted peer panicked")??;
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
        let (stream, _) = listener.accept().await?;
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await?;
        assert_eq!(line.trim_end(), format!("{expected} HTTP/1.1"));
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
        stream.get_mut().write_all(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()
        ).as_bytes()).await?;
        stream.get_mut().shutdown().await?;
    }
    Ok(())
}

async fn serve_game(
    listener: &tokio::net::TcpListener,
    acceptor: &TlsAcceptor,
    reply: Reply,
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
    let bootstrap = decode_wire_envelope(&request)?.client_bootstrap()?;
    assert_eq!(
        Some(*bootstrap.character_id.as_bytes()),
        parse_uuid_v7(CHARACTER)
    );
    assert_eq!(bootstrap.admission_material, GRANT.as_bytes());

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
