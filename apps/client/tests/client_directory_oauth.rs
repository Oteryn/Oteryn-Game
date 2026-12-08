//! Native entry contract tests through the production Reentry worker.
use oteryn_client::character_selection::{SelectionAction, TopologySelection};
use oteryn_client::{
    ClientBootstrap, GameplayEntryError, NativeLoginConfig, native_login::LoginForm,
    reentry::Reentry,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

type TestResult = Result<(), Box<dyn std::error::Error>>;
const WORLD: &str = "019a5f4a-3000-7000-8000-000000000004";
const ANTICA: &str = "019a5f4a-3000-7000-8000-000000000005";
const OBSCURA: &str = "019a5f4a-3000-7000-8000-000000000006";
const PYTHERA: &str = "019a5f4a-3000-7000-8000-000000000007";
const CHARACTER: &str = "019a5f4a-3000-7000-8000-000000000008";
const CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";
const TOKEN: &str = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVpbXF1eX2A";
const PUBLIC: &str = "GET /v1/client/directory anonymous";
const OWNER: &str = "GET /v1/client/directory bearer";
const ROSTER: &str = "GET /api/v1/game-auth/native-characters bearer";
const EXCHANGE: &str = "POST /oauth/token anonymous";
const TICKET: &str = "POST /api/v1/game-auth/tickets bearer";
const GATEWAY: &str = "POST /v1/login anonymous";
const BROWSER: &str = "browser game:ticket";
const ENROLL: &str = "POST /api/v1/game-auth/device-sessions bearer";
const DEVICE_ROSTER: &str = "POST /api/v1/game-auth/device-sessions/native-characters device";
const DEVICE_TICKET: &str = "POST /api/v1/game-auth/device-sessions/tickets device";
const REVOKE: &str = "POST /api/v1/game-auth/device-sessions/revoke device";
const PICKER: &str = "character picker";

struct Response {
    status: u16,
    body: Vec<u8>,
    headers: String,
}

impl Response {
    fn json(body: Value) -> Self {
        Self::new(200, body.to_string())
    }
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            headers: "content-type: application/json\r\n".into(),
        }
    }
}

fn vector(name: &str) -> Result<Response, Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/contracts/fixtures/client-directory-v1");
    let manifest: Value = serde_json::from_slice(&std::fs::read(root.join("manifest.json"))?)?;
    assert_eq!(
        manifest["supplemental_platform_commit"],
        "da5db26e09a6bf035206c569cb31d746c6f32ccf"
    );
    let body = std::fs::read(root.join(name))?;
    let pin = manifest["files"]
        .as_array()
        .ok_or("pins")?
        .iter()
        .find(|pin| pin["file"] == name)
        .ok_or("fixture pin")?;
    let case = manifest["cases"]
        .as_array()
        .ok_or("cases")?
        .iter()
        .find(|case| case["response"] == name)
        .ok_or("fixture case")?;
    let digest: String = Sha256::digest(&body)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(pin["bytes"], body.len());
    assert_eq!(pin["sha256"], digest);
    if let Some((bytes, sha)) = match name {
        "directory-three-channels.json" => Some((
            441,
            "3623f27e207a8929c1c9e42e10d391ad790b48458d079e3132ba96a007d2e8a2",
        )),
        "directory-empty.json" => Some((
            23,
            "ced22e85b1788d4839a3573f07b70550b13af5c82ebef33f1c99652e42715916",
        )),
        "directory-unavailable.json" => Some((
            50,
            "ef859c75c386dc394381bf18f06e7c8189057a1d10729b7e32039f56d5d48595",
        )),
        _ => None,
    } {
        assert_eq!(body.len(), bytes);
        assert_eq!(digest, sha);
    }
    let status = u16::try_from(case["status"].as_u64().ok_or("status")?)?;
    if name == "directory-unavailable.json" {
        assert_eq!(status, 503);
        assert_eq!(case["response_headers"]["retry-after"], "60");
        assert_eq!(
            case["response_headers"]["cache-control"],
            "no-store, private"
        );
        assert_eq!(
            body,
            br#"{"error":"directory_unavailable","retryable":true}"#
        );
    }
    let mut response = Response::new(status, body);
    response.headers.clear();
    for (key, value) in case["response_headers"].as_object().ok_or("headers")? {
        let value = value.as_str().ok_or("header value")?;
        response.headers.push_str(&format!("{key}: {value}\r\n"));
    }
    Ok(response)
}

fn public() -> Result<Response, Box<dyn std::error::Error>> {
    vector("directory-three-channels.json")
}

fn owner() -> Result<Response, Box<dyn std::error::Error>> {
    public()
}

fn token() -> Response {
    Response::json(
        json!({"token_type":"Bearer","access_token":TOKEN,"expires_in":300,"scope":"game:ticket"}),
    )
}

fn roster(world: &str) -> Response {
    Response::json(
        json!({"protocol_version":2,"characters":[{"character_id":CHARACTER,"world_id":world,"name":"Roster Knight","availability":"AVAILABLE"}]}),
    )
}

fn empty_roster() -> Response {
    Response::json(json!({"protocol_version":2,"characters":[]}))
}

fn ticket() -> Response {
    Response::json(json!({"protocol_version":1,"ticket":"synthetic-ticket","expires_in":60}))
}

fn gateway_refused() -> Response {
    Response::new(401, br#"{"protocol_version":2,"error":{"code":"NATIVE_LOGIN_AUTHENTICATION_REQUIRED","public_class":"AUTHENTICATION_REQUIRED"},"attempt_ref":null}"#)
}

enum Step {
    Http(&'static str, Response),
    Browser(&'static str, bool),
    Hold(
        Response,
        std::sync::mpsc::Sender<()>,
        std::sync::mpsc::Receiver<()>,
    ),
    Topology(bool, Option<TopologySelection>),
    HoldCharacter(CancelSignal, SelectionAction),
    Select(Vec<&'static str>, SelectionAction),
}

impl Step {
    fn event(&self) -> &str {
        match self {
            Self::Http(event, _) | Self::Browser(event, _) => event,
            Self::Hold(..) => PUBLIC,
            Self::Topology(false, _) => "topology picker",
            Self::Topology(true, _) => "topology picker with feedback",
            Self::HoldCharacter(..) | Self::Select(..) => PICKER,
        }
    }
}

#[derive(Default)]
struct Script {
    steps: VecDeque<Step>,
    trace: Vec<String>,
    browser: Vec<Url>,
    gateway: Vec<Value>,
}

impl Script {
    fn take(&mut self, event: String) -> Option<Step> {
        let matches = self.steps.front().is_some_and(|step| step.event() == event);
        self.trace.push(event);
        matches.then(|| self.steps.pop_front()).flatten()
    }
}

fn serve(script: &Mutex<Script>, mut stream: impl Read + Write) -> TestResult {
    let mut reader = BufReader::new(&mut stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let request = line
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    let mut auth = "anonymous";
    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                auth = match value.trim().split_once(' ') {
                    Some(("Bearer", TOKEN)) => "bearer",
                    Some(("OterynDevice", _)) => "device",
                    _ => "unexpected authorization",
                };
            } else if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse()?;
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let step = {
        let mut script = script.lock().map_err(|_| "script lock")?;
        if request == "POST /v1/login" {
            script.gateway.push(serde_json::from_slice(&body)?);
        }
        if request == "POST /oauth/token"
            && let Some(url) = script.browser.last()
        {
            let auth: std::collections::HashMap<_, _> = url.query_pairs().collect();
            let form: std::collections::HashMap<_, _> =
                url::form_urlencoded::parse(&body).collect();
            assert_eq!(form["code"], "synthetic");
            assert_eq!(form["redirect_uri"], auth["redirect_uri"]);
            let challenge = base64(&Sha256::digest(form["code_verifier"].as_bytes()))
                .replace('+', "-")
                .replace('/', "_");
            assert_eq!(challenge.trim_end_matches('='), auth["code_challenge"]);
        }
        if request == "GET /v1/client/directory" {
            assert!(body.is_empty(), "directory request must have no body");
        }
        script.take(format!("{request} {auth}"))
    };
    let mut response = match step {
        Some(Step::Http(_, response)) => response,
        Some(Step::Hold(response, ready, released)) => {
            ready.send(())?;
            released.recv_timeout(Duration::from_secs(3))?;
            response
        }
        _ => Response::new(400, "{}"),
    };
    if request == "POST /v1/login" && response.status == 200 {
        let login: Value = serde_json::from_slice(&body)?;
        let mut grant: Value = serde_json::from_slice(&response.body)?;
        grant["attempt_ref"] = login["attempt_ref"].clone();
        response.body = serde_json::to_vec(&grant)?;
    }
    if response.status != 0 {
        let response_write = write!(
            stream,
            "HTTP/1.1 {} Test\r\n{}content-length: {}\r\nconnection: close\r\n\r\n",
            response.status,
            response.headers,
            response.body.len()
        )
        .and_then(|()| stream.write_all(&response.body));
        if let Err(error) = response_write
            && !matches!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
            )
        {
            return Err(error.into());
        }
    }
    Ok(())
}

fn callback(url: &Url) -> bool {
    let pairs: std::collections::HashMap<_, _> = url.query_pairs().collect();
    let Some(redirect) = pairs
        .get("redirect_uri")
        .and_then(|uri| Url::parse(uri).ok())
    else {
        return false;
    };
    let Some(port) = redirect.port() else {
        return false;
    };
    let Some(state) = pairs.get("state") else {
        return false;
    };
    std::thread::spawn({
        let state = state.to_string();
        move || {
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = write!(
                    stream,
                    "GET /callback?code=synthetic&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
                );
                let _ = stream.read_to_end(&mut Vec::new());
            }
        }
    });
    true
}

fn run(
    channel: &str,
    attempts: Vec<Vec<Step>>,
) -> Result<(Vec<GameplayEntryError>, Script), Box<dyn std::error::Error>> {
    run_with(channel, attempts, DeviceMode::Off, None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeviceMode {
    Off,
    Enroll,
    Remembered,
    Quick,
}

type CancelBarrier = (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>);
type CancelSignal = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

fn run_with(
    channel: &str,
    attempts: Vec<Vec<Step>>,
    mode: DeviceMode,
    mut cancel: Option<CancelBarrier>,
) -> Result<(Vec<GameplayEntryError>, Script), Box<dyn std::error::Error>> {
    let tls = if mode == DeviceMode::Off {
        None
    } else {
        Some(tls_config()?)
    };
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let url = format!(
        "{}://{}",
        if tls.is_some() { "https" } else { "http" },
        listener.local_addr()?
    );
    let script = Arc::new(Mutex::new(Script::default()));
    let (stop, stopped) = std::sync::mpsc::channel();
    let server = {
        let script = script.clone();
        std::thread::spawn(move || {
            while matches!(
                stopped.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            ) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .map_err(|e| e.to_string())?;
                        if let Some(tls) = &tls {
                            let conn = rustls::ServerConnection::new(tls.clone())
                                .map_err(|e| e.to_string())?;
                            serve(&script, rustls::StreamOwned::new(conn, stream))
                        } else {
                            serve(&script, stream)
                        }
                        .map_err(|err| err.to_string())?;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(err) => return Err(err.to_string()),
                }
            }
            Ok::<_, String>(())
        })
    };
    let scratch = tempfile::tempdir()?;
    let mut config = NativeLoginConfig::from_env(|key| match key {
        "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" => Some(url.clone()),
        "OTERYN_OAUTH_CLIENT_ID" => Some(CLIENT.into()),
        "OTERYN_WORLD" => Some(WORLD.into()),
        "OTERYN_CHANNEL" => Some(channel.into()),
        "OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED" if mode != DeviceMode::Off => {
            Some("true".into())
        }
        _ => None,
    })?
    .ok_or("configuration")?;
    config.preference_path = Some(scratch.path().join("preferences.json"));
    config.callback_timeout = Duration::from_secs(2);
    config.retry_unit = Duration::from_millis(1);
    if mode != DeviceMode::Off {
        use oteryn_client::device_login::vault::Vault;
        let revocations = Mutex::new(std::collections::HashMap::<String, Arc<MemoryVault>>::new());
        config.device_sessions = Arc::new(
            oteryn_client::device_login::DeviceLogin::configured(&url, CLIENT, true).with_storage(
                scratch.path().join("devices"),
                Arc::new(MemoryVault::default()),
                move |reference| {
                    let mut vaults = revocations
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    vaults.entry(reference.to_owned()).or_default().clone() as Arc<dyn Vault>
                },
            ),
        );
        let options = oteryn_client::play::MiscellaneousPreferences {
            stay_logged_in: true,
            remember_device: true,
            quick_login: mode == DeviceMode::Quick,
            ..Default::default()
        };
        if let Some(path) = &config.preference_path {
            options.save(&path.with_extension("session-options.json"))?;
        }
        if matches!(mode, DeviceMode::Remembered | DeviceMode::Quick) {
            let platform = oteryn_platform_client::PlatformClientConfig::new(&url)?;
            let client = oteryn_platform_client::native_login::NativeLoginClient::new(
                &platform, &platform, CLIENT,
            )?;
            {
                let mut state = script.lock().map_err(|_| "script lock")?;
                state.steps = [
                    Step::Http(EXCHANGE, token()),
                    Step::Http(ENROLL, device_response('A', None)?),
                ]
                .into();
            }
            tokio::runtime::Runtime::new()?.block_on(async {
                let cancel = oteryn_foundation::CancellationToken::new();
                let token = client
                    .exchange_code(
                        "seed",
                        "verifier",
                        "http://127.0.0.1/callback",
                        cancel.clone(),
                    )
                    .await?;
                let mut attempt = config
                    .device_sessions
                    .begin(&client, options, cancel.clone())
                    .await?
                    .ok_or("device setup")?;
                attempt.enroll(&client, &token, cancel).await?;
                assert!(attempt.has_session());
                if mode == DeviceMode::Quick {
                    attempt.remember_selection(CHARACTER, Some(OBSCURA));
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            })?;
        }
    }
    config.open_browser = Arc::new({
        let script = script.clone();
        move |url| {
            let Ok(url) = Url::parse(url) else {
                return false;
            };
            let event = if url.path() == "/account/characters/create" {
                "browser create".into()
            } else {
                let scope = url
                    .query_pairs()
                    .find(|(key, _)| key == "scope")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                format!("browser {scope}")
            };
            let Ok(mut state) = script.lock() else {
                return false;
            };
            state.browser.push(url.clone());
            let action = state.take(event);
            drop(state);
            if matches!(action, Some(Step::Browser("browser create", true))) {
                return true;
            }
            matches!(action, Some(Step::Browser(_, true))) && callback(&url)
        }
    });
    if attempts
        .iter()
        .flatten()
        .any(|step| matches!(step, Step::Topology(..)))
    {
        let script = script.clone();
        config.select_topology = Some(Arc::new(move |worlds, hint, invalid, cancel| {
            assert!(!cancel.is_cancelled());
            assert_eq!(hint, WORLD);
            assert_eq!(worlds.len(), 1);
            assert_eq!(worlds[0].id, WORLD);
            assert_eq!(worlds[0].name, "Aurora");
            assert_eq!(
                worlds[0]
                    .channels
                    .iter()
                    .map(|c| (c.id.as_str(), c.label()))
                    .collect::<Vec<_>>(),
                [
                    (ANTICA, "Antica · Optional PvP · eu-central".into()),
                    (OBSCURA, "Obscura · Open PvP · eu-central".into()),
                    (PYTHERA, "Pythera · Optional PvP · eu-central".into()),
                ]
            );
            let event = if invalid {
                "topology picker with feedback"
            } else {
                "topology picker"
            };
            match script.lock().ok()?.take(event.into())? {
                Step::Topology(_, selection) => selection,
                _ => None,
            }
        }));
    }
    config.select_character = Arc::new({
        let script = script.clone();
        move |rows, _, _| {
            let step = script
                .lock()
                .ok()
                .and_then(|mut script| script.take(PICKER.into()));
            match step {
                Some(Step::HoldCharacter((ready, release), action)) => {
                    assert!(ready.send(()).is_ok());
                    assert!(release.recv_timeout(Duration::from_secs(5)).is_ok());
                    action
                }
                Some(Step::Select(expected, action)) => {
                    assert_eq!(
                        rows.iter()
                            .map(|r| r.character.name.as_str())
                            .collect::<Vec<_>>(),
                        expected
                    );
                    assert!(
                        rows.iter()
                            .all(|r| r.available && r.character.world_id == WORLD)
                    );
                    action
                }
                _ => SelectionAction::Cancel,
            }
        }
    });
    let mut reentry = Reentry::new(ClientBootstrap::new()?.with_native_login(config));
    let mut errors = Vec::new();
    for steps in attempts {
        let expected = steps
            .iter()
            .map(|step| step.event().to_owned())
            .collect::<Vec<_>>();
        let start = {
            let mut state = script.lock().map_err(|_| "script lock")?;
            state.steps = steps.into();
            state.trace.len()
        };
        assert!(reentry.request());
        if let Some((ready, release)) = cancel.take() {
            ready.recv_timeout(Duration::from_secs(3))?;
            assert!(reentry.cancel_entry());
            release.send(())?;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(result) = reentry.poll() {
                break result;
            }
            if Instant::now() >= deadline {
                return Err("entry did not return offline".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(
            &script.lock().map_err(|_| "script lock")?.trace[start..],
            expected,
            "native entry transition trace"
        );
        errors.push(result.err().ok_or("unexpected gameplay connection")?);
    }
    reentry.shutdown();
    stop.send(())?;
    server.join().map_err(|_| "server panicked")??;
    let script = Arc::try_unwrap(script)
        .map_err(|_| "script still owned")?
        .into_inner()
        .map_err(|_| "script lock")?;
    Ok((errors, script))
}

fn prefix() -> Result<Vec<Step>, Box<dyn std::error::Error>> {
    Ok(vec![
        Step::Http(PUBLIC, public()?),
        Step::Browser(BROWSER, true),
        Step::Http(EXCHANGE, token()),
    ])
}

fn through_revalidation() -> Result<Vec<Step>, Box<dyn std::error::Error>> {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, owner()?),
    ]);
    Ok(steps)
}

fn refused(status: u16) -> Response {
    Response::new(status, "{}")
}

fn fail_public(response: Response, message: &str) -> TestResult {
    let (errors, _) = run(ANTICA, vec![vec![Step::Http(PUBLIC, response)]])?;
    let mut form = LoginForm::new(Default::default());
    form.finish(Err(errors[0].clone()));
    assert_eq!(form.submit_caption(), "Retry sign-in");
    assert!(form.message().contains(message), "{}", form.message());
    Ok(())
}

fn play(channel: Option<&str>) -> SelectionAction {
    SelectionAction::Play {
        character_id: CHARACTER.into(),
        channel_id: channel.map(str::to_owned),
    }
}

#[test]
fn fresh_entry_starts_with_anonymous_directory() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]],
    )?;
    Ok(())
}

#[test]
fn reentry_retry_fetches_directory_again() -> TestResult {
    run(
        ANTICA,
        vec![
            vec![Step::Http(PUBLIC, refused(503))],
            vec![Step::Http(PUBLIC, public()?), Step::Browser(BROWSER, false)],
        ],
    )?;
    Ok(())
}

#[test]
fn public_200_presents_worlds_and_channels() -> TestResult {
    run(
        "",
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Topology(false, None),
        ]],
    )?;
    Ok(())
}

#[test]
fn public_empty_blocks_device_and_browser() -> TestResult {
    empty_directory_stays_offline_without_oauth()?;
    fail_public(
        Response::json(
            json!({"epoch":7,"worlds":[{"id":WORLD,"name":"Aurora","channels":[],"characters":[]}]}),
        ),
        "No Worlds",
    )?;
    with_tls(|| run_device(vec![Step::Http(PUBLIC, vector("directory-empty.json")?)]))
}

#[test]
fn public_503_is_classified_before_decode() -> TestResult {
    fail_public(
        Response::new(503, vec![b'x'; 1024 * 1024]),
        "temporarily unavailable",
    )
}

#[test]
fn public_404_blocks_entry_as_feature_off() -> TestResult {
    fail_public(Response::new(404, vec![b'x'; 1024 * 1024]), "disabled")
}

#[test]
fn public_decode_failure_blocks_all_auth() -> TestResult {
    for response in [
        vector("directory-rejected-route-key.json")?,
        Response::new(200, "not json"),
        Response::new(200, vec![b' '; 1024 * 1024]),
    ] {
        fail_public(response, "invalid")?;
    }
    Ok(())
}

#[test]
fn public_request_failure_blocks_all_auth() -> TestResult {
    for response in [refused(500), refused(201), refused(0)] {
        fail_public(response, "could not be read")?;
    }
    Ok(())
}

#[test]
fn invalid_pair_cannot_start_auth() -> TestResult {
    run("missing-channel", vec![vec![Step::Http(PUBLIC, public()?)]])?;
    run(
        "",
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Topology(
                false,
                Some(TopologySelection {
                    world_id: "another-world".into(),
                    channel_id: ANTICA.into(),
                }),
            ),
            Step::Topology(true, None),
        ]],
    )?;
    let mut directory: Value = serde_json::from_slice(&public()?.body)?;
    let worlds = directory["worlds"].as_array_mut().ok_or("worlds")?;
    let mut other = worlds[0].clone();
    other["id"] = "other-world".into();
    other["channels"] = json!([{
        "id":"other-channel", "name":"Other", "pvp_type":"OPEN_PVP", "region":"eu-central"
    }]);
    worlds.push(other);
    run(
        "other-channel",
        vec![vec![Step::Http(PUBLIC, Response::json(directory.clone()))]],
    )?;
    let worlds = directory["worlds"].as_array_mut().ok_or("worlds")?;
    worlds.push(worlds[0].clone());
    run(
        ANTICA,
        vec![vec![Step::Http(PUBLIC, Response::json(directory))]],
    )?;
    Ok(())
}

#[test]
fn validated_pair_precedes_browser_handoff() -> TestResult {
    three_channels_select_then_emits_oauth_start()
}

#[test]
fn valid_callback_exchanges_code_after_selection() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, true),
            Step::Http(EXCHANGE, refused(400)),
        ]],
    )?;
    Ok(())
}

#[test]
fn failed_callback_never_reaches_ticket() -> TestResult {
    run(
        ANTICA,
        vec![vec![
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]],
    )?;
    Ok(())
}

#[test]
fn oauth_success_reads_separate_owner_roster() -> TestResult {
    owner_roster_failure_never_issues_ticket()
}

#[test]
fn failed_exchange_never_reads_roster_or_tickets() -> TestResult {
    valid_callback_exchanges_code_after_selection()
}

#[test]
fn owner_roster_is_followed_by_bearer_directory() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.push(Step::Select(vec!["Roster Knight"], SelectionAction::Cancel));
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn owner_roster_failure_never_issues_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.push(Step::Http(ROSTER, refused(401)));
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn post_auth_pair_filters_playable_roster() -> TestResult {
    let mut steps = prefix()?;
    steps.push(Step::Http(ROSTER, Response::json(json!({"protocol_version":2,"characters":[
        {"character_id":CHARACTER,"world_id":WORLD,"name":"Roster Knight","availability":"AVAILABLE"},
        {"character_id":"019a5f4a-3000-7000-8000-000000000010","world_id":"019a5f4a-3000-7000-8000-000000000011","name":"Other World","availability":"AVAILABLE"}
    ]}))));
    steps.extend([
        Step::Http(OWNER, owner()?),
        Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn empty_owner_roster_can_create_without_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner()?),
        Step::Select(vec![], SelectionAction::Create),
        Step::Browser("browser create", true),
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner()?),
        Step::Select(vec![], SelectionAction::Cancel),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn post_auth_roster_mismatch_blocks_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, roster("019a5f4a-3000-7000-8000-000000000011")),
        Step::Http(OWNER, owner()?),
    ]);
    let (errors, _) = run(ANTICA, vec![steps])?;
    assert_eq!(errors, [GameplayEntryError::CharacterWorldMismatch]);
    Ok(())
}

#[test]
fn post_auth_channel_removed_blocks_ticket() -> TestResult {
    let mut steps = prefix()?;
    steps.extend([
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-empty.json")?),
    ]);
    let (errors, _) = run(ANTICA, vec![steps])?;
    assert_eq!(errors, [GameplayEntryError::TopologyUnavailable]);
    Ok(())
}

#[test]
fn post_auth_directory_failure_blocks_both_ticket_routes() -> TestResult {
    let cases = || {
        [
            (refused(404), GameplayEntryError::DirectoryDisabled),
            (refused(503), GameplayEntryError::DirectoryUnavailable),
            (refused(500), GameplayEntryError::DirectoryRequestFailed),
            (
                Response::new(200, "invalid"),
                GameplayEntryError::DirectoryInvalid,
            ),
        ]
    };
    for (response, expected) in cases() {
        let mut steps = prefix()?;
        steps.extend([
            Step::Http(ROSTER, roster(WORLD)),
            Step::Http(OWNER, response),
        ]);
        let (errors, _) = run(ANTICA, vec![steps])?;
        assert_eq!(errors, [expected]);
    }
    with_tls(|| {
        for (response, expected) in cases() {
            let mut steps = device_prefix()?;
            steps.push(Step::Http(PUBLIC, response));
            let (errors, _) = run_with(ANTICA, vec![steps], DeviceMode::Remembered, None)?;
            assert_eq!(errors, [expected]);
        }
        Ok(())
    })
}

#[test]
fn eligible_character_issues_ticket_for_confirmed_pair() -> TestResult {
    ticket_handoff_preserves_selected_channel()
}

#[test]
fn invalid_character_action_cannot_issue_ticket() -> TestResult {
    for action in [
        play(Some(OBSCURA)),
        SelectionAction::Play {
            character_id: "missing".into(),
            channel_id: None,
        },
        SelectionAction::TrainMany { characters: vec![] },
    ] {
        let mut steps = through_revalidation()?;
        steps.push(Step::Select(vec!["Roster Knight"], action));
        run(ANTICA, vec![steps])?;
    }
    Ok(())
}

#[test]
fn character_refresh_revalidates_pair_before_ticket() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], SelectionAction::Refresh),
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-empty.json")?),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn return_from_services_rechecks_before_game_oauth() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], SelectionAction::AccountServices),
        Step::Browser("browser game:account-services", false),
        Step::Http(PUBLIC, refused(503)),
    ]);
    run(ANTICA, vec![steps])?;
    Ok(())
}

#[test]
fn ticket_handoff_preserves_selected_channel() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], play(None)),
        Step::Http(TICKET, ticket()),
        Step::Http(GATEWAY, gateway_refused()),
    ]);
    let (_, script) = run(OBSCURA, vec![steps])?;
    assert_eq!(script.gateway[0]["character_id"], CHARACTER);
    assert_eq!(script.gateway[0]["channel_id"], OBSCURA);
    Ok(())
}

#[test]
fn terminal_ticket_refusal_does_not_fallback() -> TestResult {
    let mut steps = through_revalidation()?;
    steps.extend([
        Step::Select(vec!["Roster Knight"], play(None)),
        Step::Http(TICKET, refused(401)),
    ]);
    run(ANTICA, vec![steps])?;
    with_tls(|| {
        let mut steps = device_ready()?;
        steps.extend([
            Step::Http(DEVICE_TICKET, device_denied(429)),
            Step::Http(REVOKE, refused(401)),
        ]);
        run_device(steps)
    })
}

#[test]
fn three_channels_select_then_emits_oauth_start() -> TestResult {
    let mut states = std::collections::HashSet::new();
    for channel in [ANTICA, OBSCURA, PYTHERA] {
        let (_, script) = run(
            "",
            vec![vec![
                Step::Http(PUBLIC, public()?),
                Step::Topology(
                    false,
                    Some(TopologySelection {
                        world_id: WORLD.into(),
                        channel_id: channel.into(),
                    }),
                ),
                Step::Browser(BROWSER, true),
                Step::Http(EXCHANGE, refused(400)),
            ]],
        )?;
        let url = &script.browser[0];
        assert_eq!(url.path(), "/oauth/authorize");
        let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(fields["client_id"], CLIENT);
        assert_eq!(fields["response_type"], "code");
        assert_eq!(fields["scope"], "game:ticket");
        assert_eq!(fields["code_challenge_method"], "S256");
        assert_eq!(fields["code_challenge"].len(), 43);
        assert!(fields["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert!(states.insert(fields["state"].to_string()));
    }
    Ok(())
}

#[test]
fn empty_directory_stays_offline_without_oauth() -> TestResult {
    fail_public(vector("directory-empty.json")?, "No Worlds")
}

#[test]
fn unavailable_directory_stays_offline_without_oauth() -> TestResult {
    fail_public(
        vector("directory-unavailable.json")?,
        "temporarily unavailable",
    )
}

#[test]
fn directory_owner_labels_never_supply_the_playable_roster() -> TestResult {
    let owner_body = vector("directory-owner.json")?;
    let owner_json: Value = serde_json::from_slice(&owner_body.body)?;
    let world = owner_json["worlds"][0]["id"]
        .as_str()
        .ok_or("owner world")?;
    let channel = owner_json["worlds"][0]["channels"][0]["id"]
        .as_str()
        .ok_or("owner channel")?;
    assert_ne!(world, "");
    assert_ne!(channel, "");
    let anonymous = || vector("directory-anonymous.json");
    let mut empty = vec![
        Step::Http(PUBLIC, anonymous()?),
        Step::Browser(BROWSER, true),
        Step::Http(EXCHANGE, token()),
    ];
    empty.extend([
        Step::Http(ROSTER, empty_roster()),
        Step::Http(OWNER, owner_body),
        Step::Select(vec![], SelectionAction::Cancel),
    ]);
    let mut populated = vec![
        Step::Http(PUBLIC, anonymous()?),
        Step::Browser(BROWSER, true),
        Step::Http(EXCHANGE, token()),
    ];
    populated.extend([
        Step::Http(ROSTER, roster(WORLD)),
        Step::Http(OWNER, vector("directory-owner.json")?),
        Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
    ]);
    run(
        channel,
        vec![
            populated,
            empty,
            vec![
                Step::Http(PUBLIC, anonymous()?),
                Step::Browser(BROWSER, false),
            ],
        ],
    )?;
    Ok(())
}

fn tls_config() -> Result<Arc<rustls::ServerConfig>, Box<dyn std::error::Error>> {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject};
    let root = std::env::var_os("SSL_CERT_FILE").ok_or("test TLS certificate")?;
    let key = std::env::var_os("OTERYN_DIRECTORY_TEST_TLS").ok_or("test TLS key")?;
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from_pem_file(root)?],
        PrivateKeyDer::from(PrivatePkcs8KeyDer::from(std::fs::read(key)?)),
    )?;
    Ok(Arc::new(config))
}

fn with_tls(test: impl FnOnce() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_DIRECTORY_TEST_TLS").is_some() {
        return test();
    }
    let name = std::thread::current().name().ok_or("test name")?.to_owned();
    let scratch = tempfile::tempdir()?;
    let root = scratch.path().join("cert.pem");
    let key = scratch.path().join("key.pem");
    let generated = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    std::fs::write(
        &root,
        format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            base64(generated.cert.der())
        ),
    )?;
    std::fs::write(&key, generated.signing_key.serialize_der())?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", &name, "--nocapture"])
        .env("SSL_CERT_FILE", root)
        .env("OTERYN_DIRECTORY_TEST_TLS", key)
        .env("XDG_CONFIG_HOME", scratch.path())
        .status()?;
    assert!(status.success(), "{name} TLS test process failed");
    Ok(())
}

fn device_response(
    credential: char,
    operation: Option<bool>,
) -> Result<Response, Box<dyn std::error::Error>> {
    let now = oteryn_platform_client::device_sessions::now()?;
    // All rotations must agree on this expiry, even if the test crosses a clock tick.
    static ABSOLUTE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let absolute = *ABSOLUTE.get_or_init(|| now + 3600);
    let mut reply = json!({
        "protocol_version": 1,
        "family_id": CLIENT,
        "device_credential": format!("otd1.{}{credential}", "A".repeat(42)),
        "absolute_expires_at": absolute,
        "idle_expires_at": now + 1800,
    });
    match operation {
        Some(true) => {
            reply["ticket"] = "device-ticket".into();
            reply["expires_in"] = 60.into();
            reply["expires_at"] = (now + 59).into();
        }
        Some(false) => {
            let roster: Value = serde_json::from_slice(&roster(WORLD).body)?;
            reply["characters"] = roster["characters"].clone();
        }
        None => {}
    }
    Ok(Response::json(reply))
}

fn device_denied(status: u16) -> Response {
    Response::new(
        status,
        if status == 429 {
            r#"{"error":"too_many_requests"}"#
        } else {
            r#"{"error":"device_authorization_unavailable"}"#
        },
    )
}

fn device_prefix() -> Result<Vec<Step>, Box<dyn std::error::Error>> {
    Ok(vec![
        Step::Http(PUBLIC, public()?),
        Step::Http(DEVICE_ROSTER, device_response('E', Some(false))?),
    ])
}

fn device_ready() -> Result<Vec<Step>, Box<dyn std::error::Error>> {
    let mut steps = device_prefix()?;
    steps.extend([
        Step::Http(PUBLIC, public()?),
        Step::Select(vec!["Roster Knight"], play(None)),
    ]);
    Ok(steps)
}

fn run_device(steps: Vec<Step>) -> TestResult {
    run_with(ANTICA, vec![steps], DeviceMode::Remembered, None)?;
    Ok(())
}

#[test]
fn validated_pair_precedes_device_roster() -> TestResult {
    with_tls(|| {
        run_with(
            "invalid",
            vec![vec![Step::Http(PUBLIC, public()?)]],
            DeviceMode::Remembered,
            None,
        )?;
        Ok(())
    })
}

#[test]
fn remembered_success_revalidates_without_browser() -> TestResult {
    with_tls(|| {
        let mut steps = device_prefix()?;
        steps.extend([
            Step::Http(PUBLIC, public()?),
            Step::Select(vec!["Roster Knight"], SelectionAction::Cancel),
        ]);
        run_device(steps)?;
        let mut quick = device_prefix()?;
        quick.extend([
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_TICKET, device_response('I', Some(true))?),
            Step::Http(GATEWAY, grant(ANTICA)),
        ]);
        let (_, script) = run_with(ANTICA, vec![quick], DeviceMode::Quick, None)?;
        assert!(script.browser.is_empty());
        assert_eq!(script.gateway[0]["channel_id"], ANTICA);
        Ok(())
    })
}

#[test]
fn device_roster_failure_rechecks_before_oauth() -> TestResult {
    with_tls(|| {
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, device_denied(401)),
            Step::Http(REVOKE, refused(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ])
    })
}

#[test]
fn device_terminal_refusal_does_not_open_browser() -> TestResult {
    with_tls(|| {
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, device_denied(429)),
            Step::Http(REVOKE, refused(401)),
        ])
    })
}

#[test]
fn enrollment_recovery_rechecks_before_second_oauth() -> TestResult {
    with_tls(|| {
        let mut steps = prefix()?;
        steps.extend([
            Step::Http(ENROLL, device_denied(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, false),
        ]);
        run_with(ANTICA, vec![steps], DeviceMode::Enroll, None)?;
        Ok(())
    })
}

#[test]
fn device_ticket_failure_rechecks_before_oauth() -> TestResult {
    with_tls(|| {
        let mut steps = device_ready()?;
        steps.extend([
            Step::Http(DEVICE_TICKET, device_denied(401)),
            Step::Http(REVOKE, refused(401)),
            Step::Http(PUBLIC, public()?),
            Step::Browser(BROWSER, true),
            Step::Http(EXCHANGE, token()),
            Step::Http(ROSTER, roster(WORLD)),
            Step::Http(OWNER, owner()?),
            Step::Http(TICKET, ticket()),
            Step::Http(GATEWAY, gateway_refused()),
        ]);
        run_device(steps)
    })
}

#[test]
fn gateway_device_rejection_rechecks_before_replacement_ticket() -> TestResult {
    with_tls(|| {
        for recover in [false, true] {
            let mut steps = device_ready()?;
            steps.extend([
                Step::Http(DEVICE_TICKET, device_response('I', Some(true))?),
                Step::Http(GATEWAY, gateway_refused()),
            ]);
            if recover {
                steps.extend(through_revalidation()?);
                steps.extend([
                    Step::Http(TICKET, ticket()),
                    Step::Http(GATEWAY, gateway_refused()),
                ]);
            } else {
                steps.push(Step::Http(PUBLIC, refused(503)));
            }
            run_device(steps)?;
        }
        Ok(())
    })
}

fn grant(channel: &str) -> Response {
    Response::json(json!({
        "protocol_version": 2, "attempt_ref": null, "world_id": WORLD, "channel_id": channel,
        "endpoint": {"host":"127.0.0.1","port":1,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
        "grant":{"profile":"oteryn-pre-admission-v1","token":"eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl","valid_for_seconds":30}
    }))
}

#[test]
fn gateway_grant_must_match_confirmed_pair() -> TestResult {
    use oteryn_platform_client::native_login::PublicClass;
    for (response, expected) in [
        (grant(ANTICA), GameplayEntryError::InvalidConfiguration),
        (grant(OBSCURA), GameplayEntryError::TopologyUnavailable),
        (
            gateway_refused(),
            GameplayEntryError::Rejected(PublicClass::AuthenticationRequired),
        ),
    ] {
        let mut steps = through_revalidation()?;
        steps.extend([
            Step::Select(vec!["Roster Knight"], play(None)),
            Step::Http(TICKET, ticket()),
            Step::Http(GATEWAY, response),
        ]);
        let (errors, _) = run(ANTICA, vec![steps])?;
        assert_eq!(errors, [expected]);
    }
    Ok(())
}

#[test]
fn cancel_and_late_replies_cannot_advance_entry() -> TestResult {
    for gate in ["public directory", "character selection"] {
        let (ready, pending) = std::sync::mpsc::channel();
        let (resume, released) = std::sync::mpsc::channel();
        let steps = if gate == "public directory" {
            vec![Step::Hold(public()?, ready, released)]
        } else {
            let mut steps = through_revalidation()?;
            steps.push(Step::HoldCharacter((ready, released), play(None)));
            steps
        };
        let (errors, _) = run_with(
            ANTICA,
            vec![steps],
            DeviceMode::Off,
            Some((pending, resume)),
        )?;
        assert_eq!(
            errors[0],
            GameplayEntryError::Rejected(
                oteryn_platform_client::native_login::PublicClass::SessionUnavailable
            )
        );
    }
    Ok(())
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for group in bytes.chunks(3) {
        let a = group[0];
        let b = group.get(1).copied().unwrap_or(0);
        let c = group.get(2).copied().unwrap_or(0);
        output.push(char::from(ALPHABET[usize::from(a >> 2)]));
        output.push(char::from(ALPHABET[usize::from((a & 3) << 4 | b >> 4)]));
        output.push(if group.len() >= 2 {
            char::from(ALPHABET[usize::from((b & 15) << 2 | c >> 6)])
        } else {
            '='
        });
        output.push(if group.len() == 3 {
            char::from(ALPHABET[usize::from(c & 63)])
        } else {
            '='
        });
    }
    output
}

#[test]
fn neither_ticket_route_can_bypass_any_entry_gate() -> TestResult {
    fail_public(refused(503), "temporarily unavailable")?;
    invalid_pair_cannot_start_auth()?;
    post_auth_channel_removed_blocks_ticket()?;
    post_auth_roster_mismatch_blocks_ticket()?;
    with_tls(|| {
        run_device(vec![Step::Http(PUBLIC, refused(503))])?;
        run_with(
            "missing",
            vec![vec![Step::Http(PUBLIC, public()?)]],
            DeviceMode::Remembered,
            None,
        )?;
        let mut removed = device_prefix()?;
        removed.push(Step::Http(PUBLIC, vector("directory-empty.json")?));
        run_device(removed)?;
        let mut mismatch = device_response('E', Some(false))?;
        let mut body: Value = serde_json::from_slice(&mismatch.body)?;
        body["characters"][0]["availability"] = "UNAVAILABLE".into();
        mismatch.body = serde_json::to_vec(&body)?;
        run_device(vec![
            Step::Http(PUBLIC, public()?),
            Step::Http(DEVICE_ROSTER, mismatch),
            Step::Http(PUBLIC, public()?),
        ])
    })
}

#[derive(Default)]
struct MemoryVault(Mutex<Option<Vec<u8>>>);

impl oteryn_client::device_login::vault::Vault for MemoryVault {
    fn available(&self) -> bool {
        true
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().map_err(|_| "vault")?.clone())
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        *self.0.lock().map_err(|_| "vault")? = Some(bytes.to_vec());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        *self.0.lock().map_err(|_| "vault")? = None;
        Ok(())
    }
}
