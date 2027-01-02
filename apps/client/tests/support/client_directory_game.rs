//! Native directory fixture shared by the client and the PostgreSQL Game listener case.
use super::Url;
use oteryn_client::character_selection::{SelectionAction, TopologySelection};
use oteryn_client::{
    ClientBootstrap, GameplayEntryError,
    native_login::{LoginForm, LoginSettings},
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const VECTOR: &[u8] = include_bytes!(
    "../../../../docs/contracts/fixtures/client-directory-v1/directory-three-channels.json"
);
const FIXTURE_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const TOKEN: &str = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVpbXF1eX2A";
const OAUTH_CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";

fn field<'a>(input: &'a Value, key: &str) -> TestResult<&'a str> {
    input[key]
        .as_str()
        .ok_or_else(|| format!("missing {key}").into())
}

fn accept(listener: &TcpListener) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + FIXTURE_TIMEOUT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => return Ok(stream),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "Platform fixture did not receive its next request",
                    ));
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn join_before_deadline<T>(
    thread: std::thread::JoinHandle<T>,
    name: &str,
) -> TestResult<T> {
    let deadline = Instant::now() + FIXTURE_TIMEOUT;
    while !thread.is_finished() {
        if Instant::now() >= deadline {
            return Err(format!("{name} thread did not finish before its deadline").into());
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    thread
        .join()
        .map_err(|_| format!("{name} thread failed").into())
}

fn without_selected_channel(directory: &Value, channel_id: &Value) -> TestResult<Value> {
    let mut refreshed = directory.clone();
    refreshed["epoch"] = json!(directory["epoch"].as_u64().ok_or("directory epoch")? + 1);
    let channels = refreshed["worlds"][0]["channels"]
        .as_array_mut()
        .ok_or("directory channels")?;
    let original_count = channels.len();
    channels.retain(|channel| channel["id"] != *channel_id);
    assert_eq!(channels.len() + 1, original_count);
    assert!(!channels.is_empty());
    Ok(refreshed)
}

/// The next scripted request with its request line. The optional channel probes of the open
/// picker come at any time, and the client may drop one unsent: neither is a scripted step.
fn next_request(listener: &TcpListener) -> TestResult<(BufReader<TcpStream>, String)> {
    loop {
        let stream = accept(listener)?;
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let read = reader.read_line(&mut line);
        if matches!(read, Ok(0)) || (read.is_err() && line.is_empty()) {
            continue;
        }
        read?;
        if !line.starts_with("GET /v1/client/channel-probes") {
            return Ok((reader, line));
        }
        let _ = write!(
            reader.get_mut(),
            "HTTP/1.1 404 Test\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
    }
}

fn serve(listener: &TcpListener, directory: Value, input: &Value, removed: bool) -> TestResult {
    for (index, expected) in [
        "GET /v1/client/directory",
        "POST /oauth/token",
        "GET /api/v1/game-auth/native-characters",
        "GET /v1/client/directory",
        "POST /api/v1/game-auth/tickets",
        "POST /v1/login",
    ]
    .into_iter()
    .take(if removed { 4 } else { 6 })
    .enumerate()
    {
        let (mut reader, mut line) = next_request(listener)?;
        assert_eq!(line.trim_end().strip_suffix(" HTTP/1.1"), Some(expected));
        let mut length = 0;
        let mut bearer = false;
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse()?;
                }
                if name.eq_ignore_ascii_case("authorization") {
                    bearer = value.trim() == format!("Bearer {TOKEN}");
                }
            }
        }
        assert_eq!(bearer, matches!(index, 2..=4));
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let response = match index {
            3 if removed => without_selected_channel(&directory, &input["channel_id"])?,
            0 | 3 => directory.clone(),
            1 => json!({"token_type":"Bearer","access_token":TOKEN,"expires_in":300,"scope":"game:ticket"}),
            2 => json!({"protocol_version":2,"characters":[{"character_id":input["character_id"],"world_id":input["world_id"],"name":"Directory Knight","availability":"AVAILABLE"}]}),
            4 => json!({"protocol_version":1,"ticket":"synthetic-ticket","expires_in":60}),
            _ => {
                let login: Value = serde_json::from_slice(&body)?;
                assert_eq!(login["character_id"], input["character_id"]);
                assert_eq!(login["channel_id"], input["channel_id"]);
                json!({
                    "protocol_version":2,"attempt_ref":login["attempt_ref"],
                    "world_id":input["world_id"],"channel_id":input["channel_id"],
                    "endpoint":{"host":"127.0.0.1","port":input["port"],"tls_server_name":"source.test","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
                    "grant":{"profile":"oteryn-pre-admission-v1","token":input["grant"],"valid_for_seconds":15}
                })
            }
        }.to_string();
        write!(
            reader.get_mut(),
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )?;
    }
    Ok(())
}

fn browser_callback(url: &str) -> TestResult {
    let url = Url::parse(url)?;
    let parameters: std::collections::HashMap<_, _> = url.query_pairs().collect();
    let mut redirect = Url::parse(parameters.get("redirect_uri").ok_or("redirect URI")?)?;
    redirect
        .query_pairs_mut()
        .append_pair("code", "synthetic")
        .append_pair("state", parameters.get("state").ok_or("OAuth state")?);
    let port = redirect.port().ok_or("loopback port")?;
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let query = redirect.query().ok_or("callback query")?;
    write!(
        stream,
        "GET {}?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
        redirect.path()
    )?;
    Ok(())
}

pub(super) fn enter(
    scratch: &Path,
    game_input: Option<Value>,
    verify_live_session: impl FnOnce() -> TestResult,
) -> TestResult {
    let mut directory: Value = serde_json::from_slice(VECTOR)?;
    let removed = game_input.is_none();
    let input = game_input.unwrap_or_else(|| {
        json!({
            "world_id": directory["worlds"][0]["id"],
            "channel_id": directory["worlds"][0]["channels"][1]["id"],
            "character_id": "019a5f4a-3000-7000-8000-000000000008",
        })
    });
    let world = field(&input, "world_id")?;
    let channel = field(&input, "channel_id")?;
    let character = field(&input, "character_id")?;
    if !removed {
        // The Game harness owns the seeded UUIDs. Bind its scope to Obscura in memory.
        directory["worlds"][0]["id"] = world.into();
        directory["worlds"][0]["channels"][1]["id"] = channel.into();
    }

    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let base = format!("http://{}", listener.local_addr()?);
    let root = scratch.join("game.der");
    let mut form = LoginForm::new(LoginSettings::from_values([
        base.clone(),
        base,
        OAUTH_CLIENT.into(),
        world.into(),
        character.into(),
        root.to_string_lossy().into_owned(),
    ]));
    let mut config = form.submit()?;
    config.preference_path = None;
    config.callback_timeout = Duration::from_secs(5);
    config.open_browser = Arc::new(|url| browser_callback(url).is_ok());
    config.select_topology = Some(Arc::new(|worlds, _, invalid, _| {
        assert!(!invalid);
        let [world] = worlds else { return None };
        assert_eq!(world.name, "Aurora");
        let channel = world
            .channels
            .iter()
            .find(|channel| channel.name == "Obscura")?;
        Some(TopologySelection {
            world_id: world.id.clone(),
            channel_id: channel.id.clone(),
        })
    }));
    config.select_character = Arc::new(move |rows, _, _| {
        assert!(!removed, "removed channel reached character selection");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].available);
        SelectionAction::Play {
            character_id: rows[0].character.character_id.clone(),
            channel_id: None,
        }
    });
    let server = std::thread::spawn({
        let input = input.clone();
        move || serve(&listener, directory, &input, removed)
    });
    let client = ClientBootstrap::new()?.with_native_login(config);
    let admitted = client.request_gameplay_entry();
    join_before_deadline(server, "Platform fixture")??;
    form.finish(admitted.as_ref().map(|_| ()).map_err(Clone::clone));
    if removed {
        assert_eq!(
            admitted.err(),
            Some(GameplayEntryError::TopologyUnavailable)
        );
        // The scripted server completed at the owner directory read, before any
        // ticket or Gateway route could be used to open a Game session.
        assert_eq!(
            form.alert(),
            Some((
                "Login Error",
                "The selected World or Channel is unavailable. Choose again when signing in."
            ))
        );
        client.shutdown();
        return Ok(());
    }
    let admitted = admitted?;
    assert_eq!(
        (
            admitted.world_id(),
            admitted.channel_id(),
            admitted.character_id()
        ),
        (world, channel, character)
    );
    let (view, link) = client.start_play(admitted)?;
    assert_eq!(form.message(), "Connected.");
    assert_eq!(
        view.floor(),
        i16::try_from(input["floor"].as_i64().ok_or("entry floor")?)?
    );
    verify_live_session()?;
    drop(link);
    client.shutdown();
    Ok(())
}
