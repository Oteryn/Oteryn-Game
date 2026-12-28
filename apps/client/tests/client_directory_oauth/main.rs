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
/// The open picker may ask for optional latency probes, and may drop that request at any time.
const PROBES: &str = "GET /v1/client/channel-probes";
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
        manifest["base_commit"],
        "5a715ecf297ca145e43e7459ce25806abf366c6a"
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
    let read = reader.read_line(&mut line);
    if matches!(read, Ok(0)) || (read.is_err() && line.is_empty()) {
        return Ok(());
    }
    read?;
    if line.starts_with(PROBES) {
        let _ = write!(
            stream,
            "HTTP/1.1 404 Test\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
        return Ok(());
    }
    let request = line
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    let mut auth = "anonymous";
    let mut length = 0;
    let mut content_type = None;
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
            } else if key.eq_ignore_ascii_case("content-type") {
                content_type = Some(value.trim().to_owned());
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
            assert_eq!(
                content_type.as_deref(),
                Some("application/x-www-form-urlencoded")
            );
            let pairs = url::form_urlencoded::parse(&body).collect::<Vec<_>>();
            assert_eq!(pairs.len(), 5);
            let form: std::collections::HashMap<_, _> = pairs.into_iter().collect();
            assert_eq!(form["grant_type"], "authorization_code");
            assert_eq!(form["client_id"], auth["client_id"]);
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
    // Shutdown does not wait for a cancelled worker, which still holds its callbacks for a moment.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Arc::strong_count(&script) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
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
fn grant(channel: &str) -> Response {
    Response::json(json!({
        "protocol_version": 2, "attempt_ref": null, "world_id": WORLD, "channel_id": channel,
        "endpoint": {"host":"127.0.0.1","port":1,"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1},
        "grant":{"profile":"oteryn-pre-admission-v1","token":"eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl","valid_for_seconds":30}
    }))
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

mod browser;
mod device;
