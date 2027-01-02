use oteryn_client::character_selection::{SelectionAction, TopologySelection};
use oteryn_client::native_login::error_text;
use oteryn_client::reentry::Reentry;
use oteryn_client::{ClientBootstrap, GameplayEntryError, NativeLoginConfig};
use oteryn_platform_client::native_login::{PublicClass, parse_uuid_v7};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use url::Url;

const WAIT: Duration = Duration::from_secs(10);
const WORLD: &str = "019a5f4a-3000-7000-8000-000000000004";
const CHANNEL: &str = "019a5f4a-3000-7000-8000-000000000006";
const ANTICA: &str = "019a5f4a-3000-7000-8000-000000000005";
const ALDRIC: &str = "019a5f4a-4000-7000-8000-000000000005";
const BRENNA: &str = "019a5f4a-4000-7000-8000-000000000006";
const ZOE: &str = "019a5f4a-3000-7000-8000-000000000009";
const MISSING: &str = "019a5f4a-3000-7000-8000-000000000010";
const TICKET: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const RECORDED_ROSTER: &str = include_str!(
    "../../../docs/contracts/fixtures/platform-native-characters-v1/characters-response.json"
);
const RECORDED_TICKET: &str = include_str!(
    "../../../docs/contracts/fixtures/platform-native-oauth-ticket-v1/ticket-response.json"
);
const DIRECTORY: &str = include_str!(
    "../../../docs/contracts/fixtures/client-directory-v1/directory-three-channels.json"
);
const DIRECTORY_ROUTE: &str = "GET /v1/client/directory";
const ROSTER_ROUTE: &str = "GET /api/v1/game-auth/native-characters";
const TICKET_ROUTE: &str = "POST /api/v1/game-auth/tickets";
const LOGIN_ROUTE: &str = "POST /v1/login";
/// The open picker may ask for optional latency probes, and may drop that request at any time.
const PROBES_ROUTE: &str = "GET /v1/client/channel-probes";
const STOP: &str = "stop\n";
const RETRY: GameplayEntryError = GameplayEntryError::Rejected(PublicClass::RetryLogin);
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type Reply = (&'static str, Value);
type Transcript = Vec<(String, Vec<u8>)>;

fn on_large_stack(test: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "native selection test panicked")?;
    Ok(result?)
}

fn character(id: &str, world: &str, name: &str, availability: &str) -> Value {
    json!({"character_id":id,"world_id":world,"name":name,"availability":availability})
}

fn roster() -> TestResult<Value> {
    let mut response: Value = serde_json::from_str(RECORDED_ROSTER)?;
    let characters = response["characters"]
        .as_array_mut()
        .ok_or("recorded characters")?;
    characters.extend([
        character(
            MISSING,
            "019a5f4a-3000-7000-8000-000000000011",
            "Missing",
            "AVAILABLE",
        ),
        character(ZOE, WORLD, "Zoe", "AVAILABLE"),
    ]);
    Ok(response)
}

fn responses(roster: Value) -> TestResult<Vec<Reply>> {
    let directory: Value = serde_json::from_str(DIRECTORY)?;
    Ok(vec![
        (DIRECTORY_ROUTE, directory.clone()),
        (
            "POST /oauth/token",
            json!({
                "token_type":"Bearer",
                "access_token":"QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVpbXF1eX2A",
                "expires_in":300,"scope":"game:ticket"
            }),
        ),
        (ROSTER_ROUTE, roster),
        (DIRECTORY_ROUTE, directory),
    ])
}

fn complete_oauth(raw: &str) -> TestResult {
    let url = Url::parse(raw)?;
    let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
    let redirect = Url::parse(query.get("redirect_uri").ok_or("redirect URI")?)?;
    let port = redirect.port().ok_or("callback port")?;
    let mut callback = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        callback,
        "GET /callback?code=synthetic&state={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
        query.get("state").ok_or("OAuth state")?
    )?;
    Ok(())
}

struct Wire {
    address: std::net::SocketAddr,
    transcript: std::thread::JoinHandle<Result<Transcript, String>>,
}

impl Wire {
    fn start(replies: Vec<Reply>) -> TestResult<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let transcript = std::thread::spawn(move || {
            serve(listener, replies.into()).map_err(|error| error.to_string())
        });
        Ok(Self {
            address,
            transcript,
        })
    }

    fn config(&self, scratch: &std::path::Path) -> TestResult<NativeLoginConfig> {
        let url = format!("http://{}", self.address);
        let mut config = NativeLoginConfig::from_env(|key| match key {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" => Some(url.clone()),
            "OTERYN_OAUTH_CLIENT_ID" => Some("019a5f4a-1000-7000-8000-000000000001".into()),
            "OTERYN_WORLD" => Some(WORLD.into()),
            "OTERYN_CHANNEL" => Some(CHANNEL.into()),
            _ => None,
        })?
        .ok_or("native login configuration")?;
        config.preference_path = Some(scratch.join("preferences.json"));
        config.callback_timeout = WAIT;
        config.open_browser = Arc::new(|url| complete_oauth(url).is_ok());
        Ok(config)
    }

    fn finish(self) -> TestResult<Transcript> {
        TcpStream::connect(self.address)?.write_all(STOP.as_bytes())?;
        Ok(self
            .transcript
            .join()
            .map_err(|_| "HTTP server panicked")??)
    }
}

fn serve(listener: TcpListener, mut replies: VecDeque<Reply>) -> TestResult<Transcript> {
    let mut transcript = Vec::new();
    for stream in listener.incoming() {
        let mut stream = stream?;
        stream.set_read_timeout(Some(WAIT))?;
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        if matches!(reader.read_line(&mut line), Ok(0) | Err(_)) {
            continue;
        }
        if line == STOP {
            break;
        }
        if line.starts_with(PROBES_ROUTE) {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            );
            continue;
        }
        let route = line
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        let mut length = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                return Err("incomplete HTTP headers".into());
            }
            if line == "\r\n" {
                break;
            }
            if let Some((key, value)) = line.split_once(':')
                && key.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse()?;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let (status, reply) = match replies.pop_front() {
            Some((expected, mut reply)) if expected == route => {
                if route == LOGIN_ROUTE {
                    let request: Value = serde_json::from_slice(&body)?;
                    reply["attempt_ref"] = request["attempt_ref"].clone();
                }
                ("200 OK", reply)
            }
            _ => ("400 Bad Request", json!({})),
        };
        transcript.push((route, body));
        let reply = serde_json::to_vec(&reply)?;
        write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            reply.len()
        )?;
        stream.write_all(&reply)?;
    }
    assert!(replies.is_empty(), "unreached replies: {replies:?}");
    Ok(transcript)
}

fn ticket_reply() -> TestResult<Reply> {
    Ok((TICKET_ROUTE, serde_json::from_str(RECORDED_TICKET)?))
}

fn grant(channel: &str, port: u16) -> Reply {
    (
        LOGIN_ROUTE,
        json!({
            "protocol_version":2,"attempt_ref":null,"world_id":WORLD,"channel_id":channel,
            "endpoint":{"host":"127.0.0.1","port":port,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
            "grant":{"profile":"oteryn-pre-admission-v1","token":"eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl","valid_for_seconds":30}
        }),
    )
}

fn play(id: &str, channel: &str) -> SelectionAction {
    SelectionAction::Play {
        character_id: id.into(),
        channel_id: Some(channel.into()),
    }
}

fn poll<T>(
    entry: &mut Reentry,
    project: impl Fn(&oteryn_client::AdmittedSession) -> T,
) -> TestResult<Result<T, GameplayEntryError>> {
    let until = Instant::now() + WAIT;
    loop {
        if let Some(outcome) = entry.poll_with_admission(&project) {
            return Ok(outcome.map(|(_, _, admission)| admission));
        }
        if Instant::now() >= until {
            return Err("entry result deadline exceeded".into());
        }
        std::thread::yield_now();
    }
}

fn routes(transcript: &[(String, Vec<u8>)]) -> Vec<&str> {
    transcript.iter().map(|(route, _)| route.as_str()).collect()
}

const THROUGH_PICKER: [&str; 4] = [
    DIRECTORY_ROUTE,
    "POST /oauth/token",
    ROSTER_ROUTE,
    DIRECTORY_ROUTE,
];

#[test]
fn recorded_picker_choices_reach_exact_ticket_handoff_and_reject_mismatched_grant() -> TestResult {
    on_large_stack(|| {
        let scratch = tempfile::tempdir()?;
        let mut replies = responses(roster()?)?;
        replies.extend([ticket_reply()?, grant(ANTICA, 1)]);
        let wire = Wire::start(replies)?;
        let mut config = wire.config(scratch.path())?;
        config.select_topology = Some(Arc::new(|worlds, _, invalid, _| {
            assert!(!invalid);
            assert_eq!(worlds.len(), 1);
            assert_eq!(worlds[0].name, "Aurora");
            assert_eq!(
                worlds[0]
                    .channels
                    .iter()
                    .map(|channel| channel.label())
                    .collect::<Vec<_>>(),
                [
                    "Antica · Optional PvP · eu-central",
                    "Obscura · Open PvP · eu-central",
                    "Pythera · Optional PvP · eu-central",
                ]
            );
            Some(TopologySelection {
                world_id: worlds[0].id.clone(),
                channel_id: worlds[0].channels[1].id.clone(),
            })
        }));
        config.select_character = Arc::new(|rows, preselect, _| {
            // Crystal 201189f8 src/account/account_repository_db.cpp:263 orders names ASC.
            assert_eq!(
                rows.iter()
                    .map(|row| row.character.name.as_str())
                    .collect::<Vec<_>>(),
                ["Aldric", "Zoe"]
            );
            assert!(preselect.is_empty());
            assert!(rows.iter().all(|row| row.available
                && row.channels.len() == 1
                && row.channels[0].id == CHANNEL));
            play(&rows[1].character.character_id, &rows[1].channels[0].id)
        });
        let client = ClientBootstrap::new()?.with_native_login(config);
        let error = client
            .request_gameplay_entry()
            .err()
            .ok_or("mismatched grant admitted")?;
        client.shutdown();
        assert_eq!(error, GameplayEntryError::TopologyUnavailable);
        assert_eq!(
            error_text(error),
            "The selected World or Channel is unavailable. Choose again when signing in."
        );
        let transcript = wire.finish()?;
        assert_eq!(
            routes(&transcript),
            [THROUGH_PICKER.as_slice(), &[TICKET_ROUTE, LOGIN_ROUTE]].concat()
        );
        let request: Value =
            serde_json::from_slice(&transcript.last().ok_or("Gateway request")?.1)?;
        assert_eq!(request["character_id"], ZOE);
        assert_eq!(request["channel_id"], CHANNEL);
        assert_eq!(request["game_login_ticket"], TICKET);
        Ok(())
    })
}

#[test]
fn unavailable_or_cancelled_picker_actions_never_request_a_ticket() -> TestResult {
    on_large_stack(|| {
        for action in [
            play(MISSING, CHANNEL),
            play(BRENNA, CHANNEL),
            play(ALDRIC, ANTICA),
            SelectionAction::Cancel,
        ] {
            let scratch = tempfile::tempdir()?;
            let wire = Wire::start(responses(roster()?)?)?;
            let mut config = wire.config(scratch.path())?;
            config.select_character = Arc::new(move |_, _, _| action.clone());
            let client = ClientBootstrap::new()?.with_native_login(config);
            let error = client
                .request_gameplay_entry()
                .err()
                .ok_or("invalid action admitted")?;
            client.shutdown();
            assert_eq!(error, RETRY);
            assert_eq!(
                error_text(error),
                "Browser sign-in failed or expired. Check the OAuth client ID and complete a fresh browser sign-in within five minutes."
            );
            assert_eq!(routes(&wire.finish()?), THROUGH_PICKER);
        }
        Ok(())
    })
}

#[test]
fn refreshing_a_picker_after_channel_rotation_requires_a_new_choice() -> TestResult {
    on_large_stack(|| {
        let scratch = tempfile::tempdir()?;
        let mut replies = responses(roster()?)?;
        let mut rotated: Value = serde_json::from_str(DIRECTORY)?;
        rotated["epoch"] = 8.into();
        rotated["worlds"][0]["channels"]
            .as_array_mut()
            .ok_or("channels")?
            .remove(1);
        replies.extend([(ROSTER_ROUTE, roster()?), (DIRECTORY_ROUTE, rotated)]);
        let wire = Wire::start(replies)?;
        let mut config = wire.config(scratch.path())?;
        config.select_character = Arc::new(|_, _, _| SelectionAction::Refresh);
        let client = ClientBootstrap::new()?.with_native_login(config);
        let error = client
            .request_gameplay_entry()
            .err()
            .ok_or("removed Channel admitted")?;
        client.shutdown();
        assert_eq!(error, GameplayEntryError::TopologyUnavailable);
        assert_eq!(
            error_text(error),
            "The selected World or Channel is unavailable. Choose again when signing in."
        );
        assert_eq!(
            routes(&wire.finish()?),
            [THROUGH_PICKER.as_slice(), &[ROSTER_ROUTE, DIRECTORY_ROUTE]].concat()
        );
        Ok(())
    })
}

#[test]
fn double_play_and_abandoned_picker_cannot_publish_an_obsolete_selection() -> TestResult {
    on_large_stack(|| {
        let scratch = tempfile::tempdir()?;
        let mut replies = responses(roster()?)?;
        replies.extend(responses(roster()?)?);
        let wire = Wire::start(replies)?;
        let mut config = wire.config(scratch.path())?;
        let (ready, pending) = mpsc::channel();
        let (resume, released) = mpsc::channel();
        let released = std::sync::Mutex::new(Some(released));
        config.select_character = Arc::new(move |_, _, _| {
            let first = released
                .lock()
                .ok()
                .and_then(|mut receiver| receiver.take());
            if let Some(first) = first {
                assert!(ready.send(()).is_ok());
                assert!(first.recv_timeout(WAIT).is_ok());
                play(ZOE, CHANNEL)
            } else {
                SelectionAction::Cancel
            }
        });
        let mut entry = Reentry::new(ClientBootstrap::new()?.with_native_login(config));
        assert!(entry.request());
        pending.recv_timeout(WAIT)?;
        assert!(
            !entry.request(),
            "a second Play started while the picker was pending"
        );
        assert!(entry.cancel_entry());
        assert_eq!(
            poll(&mut entry, |_| ())?,
            Err(GameplayEntryError::Rejected(
                PublicClass::SessionUnavailable
            ))
        );
        assert!(entry.request());
        resume.send(())?;
        assert_eq!(poll(&mut entry, |_| ())?, Err(RETRY));
        entry.shutdown();
        assert_eq!(
            routes(&wire.finish()?),
            [THROUGH_PICKER, THROUGH_PICKER].concat()
        );
        Ok(())
    })
}

#[path = "../../../crates/client-play/src/native_entry/test_support/admitted.rs"]
mod admission_fixture;

#[test]
fn chosen_character_and_channel_reach_game_admission_once() -> TestResult {
    on_large_stack(|| {
        let scratch = tempfile::tempdir()?;
        let (game, tls, root, port) = game_endpoint(scratch.path())?;
        let peer = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                scripted_game(game, tls, admission_fixture::admitted_frames())
                    .map_err(|error| error.to_string())
            })?;
        let mut replies = responses(roster()?)?;
        replies.extend([ticket_reply()?, grant(CHANNEL, port)]);
        let wire = Wire::start(replies)?;
        let mut config = wire.config(scratch.path())?;
        config.dev_root = root;
        config.select_topology = Some(Arc::new(|worlds, _, _, _| {
            assert_eq!(worlds[0].channels[0].id, ANTICA);
            Some(TopologySelection {
                world_id: worlds[0].id.clone(),
                channel_id: worlds[0].channels[1].id.clone(),
            })
        }));
        config.select_character =
            Arc::new(|rows, _, _| play(&rows[1].character.character_id, &rows[1].channels[0].id));
        let client = ClientBootstrap::new()?.with_native_login(config);
        let result = client.request_gameplay_entry();
        let game = peer.join().map_err(|_| "Game peer panicked")?;
        let admitted = result?;
        assert_eq!(
            (
                admitted.character_id(),
                admitted.world_id(),
                admitted.channel_id()
            ),
            (ZOE, WORLD, CHANNEL)
        );
        assert_eq!(admitted.character_name(), "Zoe");
        game?;
        drop(admitted);
        client.shutdown();
        let transcript = wire.finish()?;
        assert_eq!(
            routes(&transcript),
            [THROUGH_PICKER.as_slice(), &[TICKET_ROUTE, LOGIN_ROUTE]].concat()
        );
        let request: Value =
            serde_json::from_slice(&transcript.last().ok_or("Gateway request")?.1)?;
        assert_eq!(request["character_id"], ZOE);
        assert_eq!(request["channel_id"], CHANNEL);
        assert_eq!(request["game_login_ticket"], TICKET);
        Ok(())
    })
}

fn scripted_game(
    listener: TcpListener,
    tls: rustls::ServerConfig,
    frames: Vec<Vec<u8>>,
) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(WAIT, async {
                let listener = tokio::net::TcpListener::from_std(listener)?;
                let (stream, _) = listener.accept().await?;
                let mut stream = tokio_rustls::TlsAcceptor::from(Arc::new(tls))
                    .accept(stream)
                    .await?;
                let frame = oteryn_session::read_frame(&mut stream).await?;
                let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
                let bootstrap = envelope.client_bootstrap()?;
                assert_eq!(Some(*bootstrap.character_id.as_bytes()), parse_uuid_v7(ZOE));
                assert_eq!(
                    bootstrap.admission_material,
                    b"eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl"
                );
                for frame in frames {
                    oteryn_session::write_frame(&mut stream, &frame).await?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await?
        })
}

fn game_endpoint(
    scratch: &std::path::Path,
) -> TestResult<(TcpListener, rustls::ServerConfig, std::path::PathBuf, u16)> {
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let root = scratch.join("root.der");
    std::fs::write(&root, certificate.cert.der())?;
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![certificate.cert.der().clone()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der()).into(),
    )?;
    tls.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
    let game = TcpListener::bind("127.0.0.1:0")?;
    game.set_nonblocking(true)?;
    let port = game.local_addr()?.port();

    Ok((game, tls, root, port))
}

#[test]
fn abandoning_server_queue_produces_one_ticket_and_no_admission() -> TestResult {
    on_large_stack(|| {
        let scratch = tempfile::tempdir()?;
        let (game, tls, root, port) = game_endpoint(scratch.path())?;
        let queued = oteryn_session::admission_queue::encode_queue_refusal(
            oteryn_session::admission_queue::AdmissionQueue {
                position: 3,
                retry_after_ms: 20_000,
            },
        )?;
        let peer = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                scripted_game(game, tls, vec![queued]).map_err(|error| error.to_string())
            })?;
        let mut replies = responses(roster()?)?;
        replies.extend([ticket_reply()?, grant(CHANNEL, port)]);
        let wire = Wire::start(replies)?;
        let mut config = wire.config(scratch.path())?;
        config.dev_root = root;
        config.retry_unit = Duration::from_secs(10);
        config.select_character = Arc::new(|_, _, _| play(ZOE, CHANNEL));
        let mut entry = Reentry::new(ClientBootstrap::new()?.with_native_login(config));
        assert!(entry.request());
        let until = Instant::now() + WAIT;
        let text = loop {
            if let Some(text) = entry.poll_wait(Instant::now()) {
                break text;
            }
            if Instant::now() >= until {
                return Err("server queue position deadline exceeded".into());
            }
            std::thread::yield_now();
        };
        assert!(text.starts_with("Queue position 3."), "{text}");
        assert!(entry.cancel_entry());
        assert_eq!(
            poll(&mut entry, |_| ())?,
            Err(GameplayEntryError::Rejected(
                PublicClass::SessionUnavailable
            ))
        );
        entry.shutdown();
        peer.join().map_err(|_| "Game queue peer panicked")??;
        assert_eq!(
            routes(&wire.finish()?),
            [THROUGH_PICKER.as_slice(), &[TICKET_ROUTE, LOGIN_ROUTE]].concat()
        );
        Ok(())
    })
}

#[cfg(not(windows))]
#[test]
fn headless_picker_requires_an_available_preselection() -> TestResult {
    on_large_stack(|| {
        for saved in ["", MISSING] {
            let scratch = tempfile::tempdir()?;
            let wire = Wire::start(responses(roster()?)?)?;
            let mut config = wire.config(scratch.path())?;
            config.character_id = saved.into();
            let client = ClientBootstrap::new()?.with_native_login(config);
            let error = client
                .request_gameplay_entry()
                .err()
                .ok_or("unavailable default admitted")?;
            client.shutdown();
            assert_eq!(error, GameplayEntryError::PreselectedCharacterUnavailable);
            assert_eq!(routes(&wire.finish()?), THROUGH_PICKER);
        }
        Ok(())
    })
}
