use super::*;
use crate::ClientBootstrap;
use oteryn_client_runtime::ClientRuntime;
use rustls::pki_types::PrivatePkcs8KeyDer;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
pub(super) const WORLD: &str = "01890a5d-ac96-774b-bcce-b302099a8059";
pub(super) const CHANNEL: &str = "01890a5d-ac96-774b-bcce-b302099a805a";
type GameScript = Box<
    dyn Fn(
            tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
            usize,
            Vec<u8>,
        ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>>
        + Send,
>;

type LoginRefusal = Option<(u16, &'static str)>;
const JWS: &str = "eyJhbGciOiJFZERTQSJ9.eyJzdWIiOiJ4In0.c2lnbmF0dXJl";

#[path = "test_support/admitted.rs"]
mod admitted;
pub(super) use admitted::admitted_frames;
#[path = "test_support/channel_node.rs"]
pub(crate) mod channel_node;
#[cfg(all(bevy_shell, target_os = "linux"))]
#[path = "test_support/device_sessions.rs"]
pub(crate) mod device_sessions;

#[derive(Default)]
pub(super) struct StalledWorldProbe {
    expires: std::sync::OnceLock<Instant>,
    pub(super) started: tokio::sync::Notify,
    pub(super) release: tokio::sync::Notify,
}

/// A local Platform + Gateway (one response per connection) and a TLS game endpoint
/// that answers with scripted refusals or joins and drops each admitted stream.
pub(crate) struct Stack {
    pub(super) servers: ClientRuntime,
    http_url: String,
    requests: Arc<Mutex<Vec<String>>>,
    login_refusal: Arc<Mutex<LoginRefusal>>,
    training_roster: Arc<AtomicBool>,
    pub(crate) admissions: Arc<AtomicUsize>,
    #[cfg(bevy_shell)]
    pub(crate) world_probes: Arc<AtomicUsize>,
    pub(crate) root_path: PathBuf,
    _fixture: tempfile::TempDir,
    pub(crate) game_port: u16,
    pub(crate) node: Arc<channel_node::Node>,
}

impl Stack {
    pub(super) fn start(refusals: Vec<u32>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_with_frames(refusals, Vec::new())
    }

    pub(crate) fn start_with_frames(
        refusals: Vec<u32>,
        admitted_frames: Vec<Vec<u8>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_with_account(refusals, admitted_frames, false)
    }

    pub(crate) fn start_with_game_script(
        script: GameScript,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            Vec::new(),
            Vec::new(),
            false,
            false,
            false,
            (false, Some(script)),
            None,
        )
    }

    pub(super) fn start_with_account(
        refusals: Vec<u32>,
        admitted_frames: Vec<Vec<u8>>,
        empty: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            refusals,
            admitted_frames,
            empty,
            false,
            false,
            (false, None),
            None,
        )
    }

    pub(super) fn start_with_challenge() -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            Vec::new(),
            admitted_frames(),
            false,
            true,
            false,
            (false, None),
            None,
        )
    }

    pub(crate) fn start_training() -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            Vec::new(),
            admitted_frames(),
            false,
            false,
            true,
            (false, None),
            None,
        )
    }

    /// chsw: one World with two Channels behind one Gateway and one scripted node.
    pub(crate) fn start_two_channels() -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            Vec::new(),
            Vec::new(),
            false,
            false,
            false,
            (true, None),
            None,
        )
    }

    pub(super) fn start_with_stalled_world_probe(
        probe: Arc<StalledWorldProbe>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_variant(
            Vec::new(),
            admitted_frames(),
            false,
            false,
            false,
            (false, None),
            Some(probe),
        )
    }

    fn start_variant(
        refusals: Vec<u32>,
        admitted_frames: Vec<Vec<u8>>,
        empty: bool,
        challenge: bool,
        hold_joined: bool,
        (two_channels, script): (bool, Option<GameScript>),
        stalled_probe: Option<Arc<StalledWorldProbe>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let servers = ClientRuntime::new()?;
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let root = generated.cert.der().clone();
        let fixture = tempfile::tempdir()?;
        let root_path = fixture.path().join("root.der");
        std::fs::write(&root_path, root.as_ref())?;
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![root], key.into())?;
        tls.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(tls));
        let game = servers.block_on(TcpListener::bind("127.0.0.1:0"))??;
        let game_port = game.local_addr()?.port();
        let admissions = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&admissions);
        let world_probes = Arc::new(AtomicUsize::new(0));
        let probes = Arc::clone(&world_probes);
        let node = Arc::new(channel_node::Node::default());
        let game_node = Arc::clone(&node);
        let game_probe = stalled_probe.clone();
        servers.spawn(async move {
            while let Ok((tcp, _peer)) = game.accept().await {
                let Ok(mut stream) = acceptor.accept(tcp).await else {
                    continue;
                };
                let Ok(frame) = oteryn_session::read_frame(&mut stream).await else {
                    continue;
                };
                use oteryn_protocol_oteryn::daily_boost::login as probe;
                if let Some(world_id) = probe::decode_request(&frame) {
                    let info = (parse_uuid_v7(WORLD) == Some(world_id)).then(|| {
                        probes.fetch_add(1, Ordering::SeqCst);
                        probe::WorldInfo {
                            players_online: 17,
                            boost: None,
                        }
                    });
                    let probe_response = async move {
                        if let Some(reply) = probe::encode_reply(&probe::Reply { world_id, info }) {
                            let _ = oteryn_session::write_frame(&mut stream, &reply).await;
                        }
                        let _ = stream.shutdown().await;
                    };
                    if let Some(gate) = game_probe.clone() {
                        gate.started.notify_one();
                        tokio::spawn(async move {
                            gate.release.notified().await;
                            probe_response.await;
                        });
                    } else {
                        probe_response.await;
                    }
                    continue;
                }
                let index = counter.fetch_add(1, Ordering::SeqCst);
                if let Some(script) = &script {
                    script(stream, index, frame).await;
                    continue;
                }
                let code = refusals
                    .get(index)
                    .or(refusals.last())
                    .copied()
                    .unwrap_or(1100);
                if two_channels {
                    let _ = channel_node::serve(&mut stream, &game_node, index, &frame).await;
                    game_node.disconnects.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.shutdown().await;
                    continue;
                }
                let grant_valid = game_probe.as_ref().is_none_or(|probe| {
                    probe
                        .expires
                        .get()
                        .is_some_and(|expires| Instant::now() < *expires)
                });
                if grant_valid && !admitted_frames.is_empty() {
                    for frame in &admitted_frames {
                        let _ = oteryn_session::write_frame(&mut stream, frame).await;
                    }
                    if hold_joined {
                        while oteryn_session::read_frame(&mut stream).await.is_ok() {}
                        continue;
                    }
                    // A restarted server drops the admitted stream immediately after joining.
                    let _ = stream.shutdown().await;
                    continue;
                }
                let mut frame = vec![0x08, 0x0e, 0x22, 0x05, 0x08];
                frame.extend([(code & 0x7f) as u8 | 0x80, (code >> 7) as u8]);
                frame.extend([0x10, 0x04]);
                let _ = oteryn_session::write_frame(&mut stream, &frame).await;
                let _ = stream.shutdown().await;
            }
        })?;
        let http = servers.block_on(TcpListener::bind("127.0.0.1:0"))??;
        let http_url = format!("http://127.0.0.1:{}/", http.local_addr()?.port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        let login_refusal = Arc::new(Mutex::new(None));
        let refusal = Arc::clone(&login_refusal);
        let http_node = two_channels.then(|| Arc::clone(&node));
        let training_roster = Arc::new(AtomicBool::new(hold_joined));
        let roster = Arc::clone(&training_roster);
        servers.spawn(async move {
            let mut verifier = challenge.then(MockChallengeVerifier::default);
            while let Ok((stream, _peer)) = http.accept().await {
                serve_http(
                    stream,
                    game_port,
                    &log,
                    empty,
                    roster.load(Ordering::SeqCst),
                    verifier.as_mut(),
                    (http_node.as_deref(), &refusal, stalled_probe.as_deref()),
                )
                .await;
            }
        })?;
        Ok(Self {
            servers,
            http_url,
            requests,
            login_refusal,
            training_roster,
            admissions,
            #[cfg(bevy_shell)]
            world_probes,
            root_path,
            _fixture: fixture,
            game_port,
            node,
        })
    }

    pub(crate) fn config(&self) -> NativeLoginConfig {
        NativeLoginConfig {
            session_options: None,
            device_sessions: Default::default(),
            platform_url: self.http_url.clone(),
            gateway_url: self.http_url.clone(),
            oauth_client_id: "oteryn-native".to_owned(),
            world_ref: WORLD.to_owned(),
            channel_ref: CHANNEL.to_owned(),
            select_topology: None,
            switch_world: None,
            // Batch training uses an unpinned roster across entries.
            character_id: if self.training_roster.load(Ordering::SeqCst) {
                String::new()
            } else {
                CHARACTER.to_owned()
            },
            dev_root: self.root_path.clone(),
            client_build: "oteryn-client/test".to_owned(),
            preference_path: None,
            callback_timeout: Duration::from_secs(10),
            retry_unit: Duration::from_millis(10),
            system_browser: Default::default(),
            open_browser: Arc::new(complete_browser_sign_in),
            account_services: Arc::new(crate::account_services::present),
            coin_shop: Arc::new(crate::coin_shop::present),
            premium: Arc::new(crate::premium::present),
            channel_switch: None,
            reconnect_only: false,
            require_character_picker: false,
            #[cfg(bevy_shell)]
            automation_trace: None,
            training_queue: Default::default(),
            select_character: Arc::new(|rows, _, _| {
                crate::character_selection::SelectionAction::Play {
                    character_id: rows[0].character.character_id.clone(),
                    channel_id: Some(rows[0].channels[0].id.clone()),
                }
            }),
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn set_training_roster(&self, enabled: bool) {
        self.training_roster.store(enabled, Ordering::SeqCst);
    }

    pub(super) fn refuse_login(
        &self,
        status: u16,
        body: &'static str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        *self
            .login_refusal
            .lock()
            .map_err(|_| "login refusal lock poisoned")? = Some((status, body));
        Ok(())
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .map(|requests| requests.clone())
            .unwrap_or_default()
    }

    pub(super) fn entry(
        &self,
        config: NativeLoginConfig,
    ) -> Result<GameplayEntryError, Box<dyn std::error::Error>> {
        let client = ClientBootstrap::new()?.with_native_login(config);
        let result = client.request_gameplay_entry();
        client.shutdown();
        match result {
            Ok(_admitted) => Err("refusal-only server admitted".into()),
            Err(error) => Ok(error),
        }
    }

    pub(crate) fn finish(self) {
        self.servers.shutdown(Duration::from_millis(100));
    }
}

/// The browser: signs in at once and follows the redirect with the exact `state`.
fn complete_browser_sign_in(url: &str) -> bool {
    let returned = if url.contains("/oauth/challenge?") {
        "challenge-proof-1"
    } else {
        "code-1"
    };
    let query_value = |name: &str| {
        url.split(['?', '&'])
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.replace("%3A", ":").replace("%2F", "/"))
    };
    let (Some(redirect), Some(state)) = (query_value("redirect_uri"), query_value("state")) else {
        return false;
    };
    let Some(authority) = redirect
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix("/callback"))
        .map(str::to_owned)
    else {
        return false;
    };
    std::thread::spawn(move || {
        if let Ok(mut stream) = std::net::TcpStream::connect(&authority) {
            let _ = write!(
                stream,
                "GET /callback?code={returned}&state={state} HTTP/1.1\r\nhost: {authority}\r\n\r\n"
            );
            let _ = stream.read_to_end(&mut Vec::new());
        }
    });
    true
}

/// One whole request: its bytes, its head and its body.
async fn read_request(
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
) -> Option<(Vec<u8>, String, String)> {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if body.len() >= length {
                return Some((request, head.to_owned(), body.to_owned()));
            }
        }
    }
}

async fn serve_http(
    mut stream: tokio::net::TcpStream,
    game_port: u16,
    log: &Mutex<Vec<String>>,
    empty: bool,
    training: bool,
    verifier: Option<&mut MockChallengeVerifier>,
    gateway: (
        Option<&channel_node::Node>,
        &Mutex<LoginRefusal>,
        Option<&StalledWorldProbe>,
    ),
) {
    let (node, refusal, stalled_probe) = gateway;
    let Some((_, head, body)) = read_request(&mut stream).await else {
        return;
    };
    let line = head.lines().next().unwrap_or_default();
    let target = line.split(' ').take(2).collect::<Vec<_>>().join(" ");
    if target == "POST /oauth/token"
        && let Some(verifier) = verifier
    {
        let (status, response) = verifier.exchange(&body);
        if let Ok(mut requests) = log.lock() {
            requests.push(format!("{target} {body}"));
        }
        let _ = stream.write_all(format!(
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response}", response.len()
        ).as_bytes()).await;
        return;
    }
    let channel = match (node, target.as_str()) {
        (Some(node), "POST /v1/login") => {
            let requested = body
                .split_once(r#""channel_id":""#)
                .and_then(|(_, rest)| rest.get(..36))
                .unwrap_or(CHANNEL)
                .to_owned();
            if let Ok(mut admitted) = node.login_channel.lock() {
                admitted.clone_from(&requested);
            }
            requested
        }
        _ => CHANNEL.to_owned(),
    };
    let response = match target.as_str() {
        "GET /v1/client/directory" if node.is_some() => format!(
            r#"{{"epoch":1,"worlds":[{{"id":"{WORLD}","name":"Alpha","channels":[{{"id":"{CHANNEL}","name":"First","pvp_type":"OPTIONAL_PVP","region":"EU"}},{{"id":"{}","name":"Second","pvp_type":"OPEN_PVP","region":"EU"}}],"characters":[]}}]}}"#,
            channel_node::CHANNEL_B
        ),
        // A probe edge is plain https on port 443; nothing answers it here, so the ping is "—".
        "GET /v1/client/channel-probes" if node.is_some() => format!(
            r#"{{"epoch":1,"probes":[{{"channel_id":"{CHANNEL}","probe_url":"https://localhost/probe"}},{{"channel_id":"{}","probe_url":"https://localhost/probe"}}]}}"#,
            channel_node::CHANNEL_B
        ),
        "GET /v1/client/directory" => format!(
            r#"{{"epoch":1,"worlds":[{{"id":"{WORLD}","name":"Alpha","channels":[{{"id":"{CHANNEL}","name":"First","pvp_type":"OPTIONAL_PVP","region":"EU"}}],"characters":[]}}]}}"#
        ),
        "GET /api/v1/game-auth/native-characters" if empty => r#"{"protocol_version":2,"characters":[]}"#.to_owned(),
        "GET /api/v1/game-auth/native-characters" if training => super::training_batch_tests::roster(),
        "GET /api/v1/game-auth/native-characters" => format!(
            r#"{{"protocol_version":2,"characters":[{{"character_id":"{CHARACTER}","world_id":"{WORLD}","name":"Ari","availability":"AVAILABLE"}}]}}"#
        ),
        "POST /oauth/token" => r#"{"token_type":"Bearer","access_token":"access-1","expires_in":300,"scope":"game:ticket"}"#.to_owned(),
        "POST /api/v1/game-auth/tickets" => {
            r#"{"protocol_version":1,"ticket":"ticket-1","expires_in":60}"#.to_owned()
        }
        "POST /v1/login" => {
            let valid_for = if let Some(probe) = stalled_probe {
                let _ = probe.expires.set(Instant::now() + Duration::from_secs(1));
                1
            } else {
                30
            };
            let attempt_ref = body
                .split_once(r#""attempt_ref":""#)
                .and_then(|(_, rest)| rest.get(..36))
                .unwrap_or_default();
            format!(
                r#"{{"protocol_version":2,"attempt_ref":"{attempt_ref}","world_id":"{WORLD}","channel_id":"{channel}","endpoint":{{"host":"127.0.0.1","port":{game_port},"tls_server_name":"localhost","alpn":"oteryn-game/1","protocol_major":1,"transport_profile":1}},"grant":{{"profile":"oteryn-pre-admission-v1","token":"{JWS}","valid_for_seconds":{valid_for}}}}}"#
            )
        }
        _ => String::new(),
    };
    if let Ok(mut requests) = log.lock() {
        requests.push(format!("{target} {body}"));
    }
    let refusal = if target == "POST /v1/login" {
        refusal.lock().ok().and_then(|guard| *guard)
    } else {
        None
    };
    let (status, response) =
        refusal.unwrap_or_else(|| (if response.is_empty() { 404 } else { 200 }, &response));
    let _ = stream
        .write_all(
            format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response}",
                response.len()
            )
            .as_bytes(),
        )
        .await;
    let _ = stream.shutdown().await;
}

pub(super) fn count(requests: &[String], target: &str) -> usize {
    requests
        .iter()
        .filter(|request| request.starts_with(target))
        .count()
}

/// Test-only one-use verifier: no production bypass and no real payment/identity keys.
#[derive(Default)]
pub(super) struct MockChallengeVerifier {
    binding: Option<String>,
    consumed: bool,
}
impl MockChallengeVerifier {
    pub(super) fn exchange(&mut self, form: &str) -> (u16, &'static str) {
        let fields: Vec<_> = form.split('&').collect();
        let bound = fields.contains(&"code=code-1")
            && fields
                .iter()
                .any(|field| field.starts_with("code_verifier="));
        let binding = fields
            .iter()
            .filter(|field| !field.starts_with("challenge_"))
            .copied()
            .collect::<Vec<_>>()
            .join("&");
        if self.binding.is_none()
            && !fields
                .iter()
                .any(|field| field.starts_with("challenge_token="))
            && bound
        {
            self.binding = Some(binding.clone());
            return (
                403,
                r#"{"error":"oteryn_challenge_required","challenge_id":"01890a5d-ac96-774b-bcce-b302099a8057","expires_in":120}"#,
            );
        }
        if self.binding.as_ref() == Some(&binding)
            && !self.consumed
            && bound
            && fields.contains(&"challenge_token=challenge-proof-1")
            && fields.contains(&"challenge_id=01890a5d-ac96-774b-bcce-b302099a8057")
        {
            self.consumed = true;
            return (200, r#"{"token_type":"Bearer","access_token":"access-1"}"#);
        }
        (403, r#"{"error":"invalid_challenge"}"#)
    }
}

pub(crate) async fn authorize_selection(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
) -> Result<(String, Option<String>), GameplayEntryError> {
    let authorized =
        super::authorize::authorize(client, config, CancellationToken::new(), None).await?;
    Ok((authorized.character_id, Some(authorized.pair.channel_id)))
}

pub(crate) async fn authorize_through_gateway(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    expire: bool,
) -> Result<(String, Option<String>), GameplayEntryError> {
    let cancel = CancellationToken::new();
    let mut authorized = super::authorize::authorize(client, config, cancel.clone(), None).await?;
    if expire {
        tokio::time::sleep_until(authorized.ticket.usable_until().into()).await;
    }
    let (_, grant) =
        match super::initial_gateway_login(client, &authorized, config, cancel.clone()).await? {
            Some(login) => login,
            None => {
                authorized =
                    super::authorize::authorize(client, config, cancel.clone(), Some(&authorized))
                        .await?;
                super::initial_gateway_login(client, &authorized, config, cancel)
                    .await?
                    .ok_or(GameplayEntryError::NativeProtocolUnavailable)?
            }
        };
    Ok((authorized.character_id, Some(grant.channel_id)))
}

/// Runs the fresh or signed-resume wire handshake for a receipt client test.
pub(crate) async fn receipt_join(
    stream: &mut tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
    index: usize,
    first: &[u8],
    capabilities: &[u32],
    signed: bool,
    ordinal: u64,
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    use oteryn_protocol_oteryn::{self as wire, world_spatial as spatial};
    use oteryn_session::{read_frame, write_frame};

    const PROOF: &[u8] = b"fixture original reconnect proof";
    const SUCCESSOR: &[u8] = b"fixture successor reconnect proof";
    let world =
        oteryn_platform_client::native_login::parse_uuid_v7("01890a5d-ac96-774b-bcce-b302099a8059")
            .ok_or("fixture world")?;
    let channel =
        oteryn_platform_client::native_login::parse_uuid_v7("01890a5d-ac96-774b-bcce-b302099a805a")
            .ok_or("fixture channel")?;
    let mut id = [9; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let id = wire::GameSessionId::decode(&id)?;
    let sequence = ordinal - 1;
    let generation = if index == 0 { 1 } else { 2 };
    if index == 0 {
        let envelope = wire::decode_wire_envelope(first)?;
        let hello = envelope.client_bootstrap()?;
        assert!(
            capabilities
                .iter()
                .all(|cap| hello.supported_capabilities.contains(cap))
        );
        write_frame(
            stream,
            &wire::encode_server_accepted_with_reconnect_material(
                &wire::ServerAcceptedValue {
                    game_session_id: id,
                    world_id: wire::WorldId::decode(&world)?,
                    channel_id: wire::ChannelId::decode(&channel)?,
                    connection_generation: generation,
                    current_server_sequence: 0,
                    next_command_id: 1,
                    schema_revision: 1,
                    selected_capabilities: capabilities,
                },
                None,
                signed.then_some(PROOF),
            )?,
        )
        .await?;
    } else {
        assert!(signed);
        assert_eq!(index, 1);
        let envelope = wire::decode_wire_envelope(first)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, id);
        assert_eq!(resume.reconnect_material, PROOF);
        assert_eq!(resume.last_applied_server_sequence, sequence);
        assert_eq!(resume.supported_capabilities, capabilities);
        write_frame(
            stream,
            &wire::recovery::encode_resume_prepared(&wire::recovery::ServerResumePrepared {
                game_session_id: id,
                reconnect_attempt_ref: 7,
                candidate_generation: generation,
                reconnect_material: SUCCESSOR,
            })?,
        )
        .await?;
        let frame = read_frame(stream).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let confirmation = envelope.client_resume()?;
        assert_eq!(confirmation.game_session_id, id);
        assert_eq!(confirmation.last_applied_server_sequence, sequence);
        assert_eq!(confirmation.reconnect_material, SUCCESSOR);
        write_frame(
            stream,
            &wire::encode_server_resume_accepted_with_reconnect_material(
                &wire::ServerResumeAcceptedValue {
                    game_session_id: id,
                    connection_generation: generation,
                    current_server_sequence: ordinal,
                    next_command_id: ordinal + 1,
                    schema_revision: 1,
                    selected_capabilities: capabilities,
                },
                Some(SUCCESSOR),
            )?,
        )
        .await?;
    }
    let spatial = spatial::encode_world_spatial(&spatial::WorldSpatialObservation {
        content_generation: [1; 32],
        actor_position: spatial::ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
    });
    let mut domains = vec![
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        },
    ];
    if capabilities.contains(&wire::analyser::CAPABILITY_ANALYSER_V1) {
        domains.push(wire::DomainSnapshot {
            domain_id: wire::analyser::STATE_DOMAIN_ACTOR_ANALYSER,
            revision: 1,
            snapshot_type: wire::analyser::SNAPSHOT_TYPE_ANALYSER_V1,
            payload: &[],
        });
    }
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        if index == 0 { 0 } else { ordinal },
        &domains,
    )? {
        write_frame(stream, &frame).await?;
    }
    Ok(generation)
}
