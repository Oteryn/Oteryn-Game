use super::*;
use oteryn_platform_client::{PlatformClientConfig, native_login::NativeLoginClient};
use std::future::Future;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Notify,
};
use tokio_rustls::TlsAcceptor;
pub(super) type TestResult = Result<(), Box<dyn std::error::Error>>;
pub(super) const CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";
pub(super) const REQUEST_ARRIVAL_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) struct Server {
    pub client: NativeLoginClient,
    pub requests: Arc<std::sync::Mutex<Vec<String>>>,
    pub request_received: Arc<Notify>,
    listening: tokio::sync::watch::Receiver<bool>,
    task: tokio::task::JoinHandle<Result<(), String>>,
}
impl Server {
    pub async fn start(replies: Vec<(u16, Vec<u8>)>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_inner(replies, false, None).await
    }
    pub async fn start_with_delayed_ticket(
        replies: Vec<(u16, Vec<u8>)>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_inner(replies, true, None).await
    }
    pub async fn start_with_blocked_ack(
        body: Vec<u8>,
        blocked: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_inner(vec![(200, body)], false, Some(blocked)).await
    }
    async fn start_inner(
        replies: Vec<(u16, Vec<u8>)>,
        delayed_ticket: bool,
        mut blocked_ack: Option<tokio::sync::oneshot::Receiver<()>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // Keep the request-arrival watchdog independent of DNS and its worker pool.
        let certificate = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
        let root = certificate.cert.der().clone();
        let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![root.clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(certificate.signing_key.serialize_der())
                .into(),
        )?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let config = PlatformClientConfig::new(&format!("https://{}", listener.local_addr()?))?;
        let client = NativeLoginClient::new(&config, &config, CLIENT)?
            .with_additional_tls_root(root.as_ref())?;
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = requests.clone();
        let request_received = Arc::new(Notify::new());
        let signal = request_received.clone();
        let (ready, mut listening) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(async move {
            let mut ready = Some(ready);
            let acceptor = TlsAcceptor::from(Arc::new(tls));
            for (status, mut body) in replies {
                let accept = listener.accept();
                tokio::pin!(accept);
                let (socket, _) = std::future::poll_fn(|cx| {
                    let result = accept.as_mut().poll(cx);
                    if let Some(ready) = ready.take() {
                        ready.send_replace(true);
                    }
                    result
                })
                .await
                .map_err(|_| "accept")?;
                let mut stream = acceptor.accept(socket).await.map_err(|_| "TLS")?;
                let mut request = Vec::new();
                let mut chunk = [0_u8; 4096];
                loop {
                    let n = stream.read(&mut chunk).await.map_err(|_| "read")?;
                    if n == 0 || request.len() + n > 32_768 {
                        return Err("request incomplete".into());
                    }
                    request.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&request);
                    if let Some((header, body)) = text.split_once("\r\n\r\n") {
                        let len = header
                            .lines()
                            .find_map(|line| {
                                line.split_once(':')
                                    .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                                    .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= len {
                            break;
                        }
                    }
                }
                let request_text = String::from_utf8_lossy(&request);
                let (headers, payload) =
                    request_text.split_once("\r\n\r\n").ok_or("request body")?;
                let headers = headers
                    .lines()
                    .filter(|line| {
                        !line
                            .to_ascii_lowercase()
                            .starts_with("authorization: bearer ")
                    })
                    .collect::<Vec<_>>()
                    .join("\r\n");
                log.lock()
                    .map_err(|_| "log")?
                    .push(format!("{headers}\r\n\r\n{payload}"));
                signal.notify_one();
                if delayed_ticket
                    && request.starts_with(b"POST /api/v1/game-auth/device-sessions/tickets ")
                {
                    let issued_at = next_utc_second().await?;
                    let mut reply: serde_json::Value =
                        serde_json::from_slice(&body).map_err(|_| "ticket fixture")?;
                    reply["expires_at"] = (issued_at + 60).into();
                    body = serde_json::to_vec(&reply).map_err(|_| "ticket fixture")?;
                }
                if let Some(blocked) = blocked_ack.take() {
                    blocked.await.map_err(|_| "reply gate closed")?;
                }
                if request.starts_with(b"POST /v1/login ")
                    && body.windows(13).any(|w| w == b"__ATTEMPTID__")
                {
                    let request = String::from_utf8_lossy(&request);
                    let (_, payload) = request.split_once("\r\n\r\n").ok_or("gateway body")?;
                    let payload: serde_json::Value =
                        serde_json::from_str(payload).map_err(|_| "gateway request")?;
                    let attempt = payload["attempt_ref"].as_str().ok_or("gateway attempt")?;
                    body = String::from_utf8_lossy(&body)
                        .replace("__ATTEMPTID__", attempt)
                        .into_bytes();
                }
                let header = format!(
                    "HTTP/1.1 {status} fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store, private\r\nPragma: no-cache\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream
                    .write_all(header.as_bytes())
                    .await
                    .map_err(|_| "header")?;
                stream.write_all(&body).await.map_err(|_| "body")?;
                let _ = stream.shutdown().await;
            }
            // Empty fixtures still report readiness and complete without accepting.
            if let Some(ready) = ready {
                ready.send_replace(true);
            }
            Ok(())
        });
        listening.wait_for(|ready| *ready).await?;
        Ok(Self {
            client,
            requests,
            request_received,
            listening,
            task,
        })
    }
    pub async fn finish(self) -> TestResult {
        self.task.await?.map_err(|e| e.into())
    }
}

#[test]
fn https_fixture_registers_accept_before_returning() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::start(vec![(200, fixture("revoke-response.json")?)]).await?;
            assert!(
                *server.listening.borrow(),
                "accept was not polled before startup returned"
            );
            server.task.abort();
            Ok(())
        })
}

async fn next_utc_second() -> Result<u64, String> {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let boundary = Duration::from_secs(now().map_err(|_| "clock")? + 1);
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let utc = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "clock")?;
            if utc >= boundary {
                return Ok(utc.as_secs());
            }
            tokio::time::sleep(boundary - utc).await;
        }
    })
    .await
    .map_err(|_| "clock boundary timeout")?
}

pub(super) fn fixture(name: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/contracts/fixtures/remembered-device-v1")
            .join(name),
    )?)
}
pub(super) fn changed_response(
    credential: &str,
    ticket: bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut body: serde_json::Value = serde_json::from_slice(&if ticket {
        fixture("ticket-response.json")?
    } else {
        enrollment_response()?
    })?;
    let epoch = fixture_epoch();
    body["absolute_expires_at"] = (epoch + 30 * 86400).into();
    body["idle_expires_at"] = (epoch + 7 * 86400).into();
    body["device_credential"] = credential.into();
    if ticket {
        body["expires_at"] = (now()? + 60).into();
    } else {
        body["characters"] = serde_json::json!([{"character_id":"01890a5d-ac96-774b-bcce-b302099a8058","world_id":"01890a5d-ac96-774b-bcce-b302099a8059","name":"Fixture Knight","availability":"AVAILABLE"}]);
    }
    Ok(serde_json::to_vec(&body)?)
}

// Preserve the signed fixture bytes on disk; move only HTTP test expiry values to
// a per-test-process epoch so qualification does not expire with the sample data.
fn fixture_epoch() -> u64 {
    static EPOCH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(|| now().unwrap_or(0))
}
pub(super) fn enrollment_response() -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut body: serde_json::Value = serde_json::from_slice(&fixture("enroll-response.json")?)?;
    let epoch = fixture_epoch();
    body["absolute_expires_at"] = (epoch + 30 * 86400).into();
    body["idle_expires_at"] = (epoch + 7 * 86400).into();
    Ok(serde_json::to_vec(&body)?)
}

pub(super) fn journal(folder: Option<PathBuf>) -> Arc<revocation_journal::Journal> {
    Arc::new(journal_entries(folder))
}

pub(super) fn journal_entries(folder: Option<PathBuf>) -> revocation_journal::Journal {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex, PoisonError},
    };
    static ENTRIES: LazyLock<Mutex<HashMap<PathBuf, Arc<JournalEntry>>>> =
        LazyLock::new(Mutex::default);
    let namespace = folder.clone().unwrap_or_default();
    revocation_journal::Journal::with_vault(
        folder,
        Arc::new(move |reference| {
            ENTRIES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(namespace.join(reference))
                .or_default()
                .clone()
        }),
    )
}

#[derive(Default)]
struct JournalEntry(std::sync::Mutex<Option<Vec<u8>>>);

impl vault::Vault for JournalEntry {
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

#[cfg(bevy_shell)]
impl DeviceLogin {
    pub(crate) fn observe_process_forget(
        &mut self,
        observed: std::sync::mpsc::Sender<std::thread::ThreadId>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let entry = Arc::new(JournalEntry::default());
        let key = Arc::new(JournalEntry::default());
        self.journal = Arc::new(revocation_journal::Journal::with_vault(
            self.folder.clone(),
            Arc::new(move |reference| {
                if reference == revocation_journal::reference::KEY_REFERENCE {
                    return key.clone();
                }
                let _ = observed.send(std::thread::current().id());
                entry.clone()
            }),
        ));
        let response: serde_json::Value = serde_json::from_slice(&enrollment_response()?)?;
        self.journal
            .observe_process_credential(Some(&DeviceCredential::parse(
                response["device_credential"]
                    .as_str()
                    .ok_or("enrollment credential")?,
            )?))?;
        Ok(())
    }
}
