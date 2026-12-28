//! PKCE, state and cancellable callback validation without gameplay coupling.

use oteryn_foundation::{BoundedText, Cancellable, CancellationToken, cancellable};
use sha2::{Digest, Sha256};
use std::fmt::{self, Debug, Display, Formatter};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

const MIN_ENTROPY_BYTES: usize = 32;
const MAX_ENTROPY_BYTES: usize = 96;
const MAX_CALLBACK_QUERY_BYTES: usize = 4096;
const MAX_CALLBACK_REQUEST_LINE_BYTES: usize = 8192;
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(50);
/// Loopback connections served at once; an accepted connection above the cap is closed unread.
const MAX_LOOPBACK_CONNECTIONS: usize = 4;
const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(5);
const CALLBACK_PATH: &str = "/callback";

#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Debug for SecretString {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretString([REDACTED])")
    }
}

impl Display for SecretString {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    EntropyLengthOutOfRange,
    InvalidState,
    InvalidCallback,
    StateMismatch,
    Cancelled,
    Timeout,
    CallbackClosed,
    /// The loopback redirect listener could not be bound.
    Listener,
}

impl Display for IdentityError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::EntropyLengthOutOfRange => {
                "Identity entropy length is outside the accepted range"
            }
            Self::InvalidState => "Identity state is invalid",
            Self::InvalidCallback => "Identity callback is invalid",
            Self::StateMismatch => "Identity callback state does not match",
            Self::Cancelled => "Identity flow was cancelled",
            Self::Timeout => "Identity callback timed out",
            Self::CallbackClosed => "Identity callback channel closed",
            Self::Listener => "Identity loopback listener could not be bound",
        })
    }
}

impl std::error::Error for IdentityError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkceMaterial {
    verifier: SecretString,
    challenge: String,
}

impl PkceMaterial {
    pub fn from_entropy(entropy: &[u8]) -> Result<Self, IdentityError> {
        if !(MIN_ENTROPY_BYTES..=MAX_ENTROPY_BYTES).contains(&entropy.len()) {
            return Err(IdentityError::EntropyLengthOutOfRange);
        }
        let verifier = base64_url_no_pad(entropy);
        let challenge = base64_url_no_pad(&Sha256::digest(verifier.as_bytes()));
        Ok(Self {
            verifier: SecretString::new(verifier),
            challenge,
        })
    }

    #[must_use]
    pub const fn verifier(&self) -> &SecretString {
        &self.verifier
    }

    #[must_use]
    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateNonce(BoundedText);

impl StateNonce {
    pub fn new(value: impl Into<String>) -> Result<Self, IdentityError> {
        BoundedText::new(value, 128)
            .map(Self)
            .map_err(|_error| IdentityError::InvalidState)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationCode(SecretString);

impl AuthorizationCode {
    #[must_use]
    pub const fn expose(&self) -> &SecretString {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackResult {
    pub code: AuthorizationCode,
    pub state: StateNonce,
}

impl CallbackResult {
    pub fn parse_query(query: &str) -> Result<Self, IdentityError> {
        if query.len() > MAX_CALLBACK_QUERY_BYTES {
            return Err(IdentityError::InvalidCallback);
        }
        let mut code = None;
        let mut state = None;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(IdentityError::InvalidCallback)?;
            let decoded = percent_decode(value)?;
            match key {
                "code" if code.is_none() => code = Some(decoded),
                "state" if state.is_none() => state = Some(decoded),
                "code" | "state" => return Err(IdentityError::InvalidCallback),
                _ => {}
            }
        }
        let code = code.ok_or(IdentityError::InvalidCallback)?;
        let state = StateNonce::new(state.ok_or(IdentityError::InvalidCallback)?)?;
        if code.is_empty() || code.len() > 2048 || code.chars().any(char::is_control) {
            return Err(IdentityError::InvalidCallback);
        }
        Ok(Self {
            code: AuthorizationCode(SecretString::new(code)),
            state,
        })
    }
}

#[derive(Debug, Clone)]
pub struct IdentityFlow {
    expected_state: StateNonce,
    timeout: Duration,
}

impl IdentityFlow {
    #[must_use]
    pub const fn new(expected_state: StateNonce, timeout: Duration) -> Self {
        Self {
            expected_state,
            timeout,
        }
    }

    pub async fn await_callback(
        &self,
        receiver: &mut mpsc::Receiver<String>,
        cancellation: CancellationToken,
    ) -> Result<AuthorizationCode, IdentityError> {
        let receive = async { receiver.recv().await.ok_or(IdentityError::CallbackClosed) };
        let bounded = tokio::time::timeout(self.timeout, cancellable(cancellation, receive))
            .await
            .map_err(|_elapsed| IdentityError::Timeout)?;
        let query = match bounded {
            Cancellable::Completed(result) => result?,
            Cancellable::Cancelled => return Err(IdentityError::Cancelled),
        };
        let callback = CallbackResult::parse_query(&query)?;
        if callback.state != self.expected_state {
            return Err(IdentityError::StateMismatch);
        }
        Ok(callback.code)
    }
}

/// The native client's OAuth redirect target: a listener on `127.0.0.1` with an OS-chosen port
/// (RFC 8252 §7.3). It forwards only the first `/callback` request's query to an [`IdentityFlow`],
/// which checks the exact `state`, and stops listening once the flow ends.
#[derive(Debug)]
pub struct LoopbackRedirect {
    listener: TcpListener,
    address: SocketAddr,
}

impl LoopbackRedirect {
    pub async fn bind() -> Result<Self, IdentityError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_error| IdentityError::Listener)?;
        let address = listener
            .local_addr()
            .map_err(|_error| IdentityError::Listener)?;
        Ok(Self { listener, address })
    }

    #[must_use]
    pub fn redirect_uri(&self) -> String {
        format!("http://{}{CALLBACK_PATH}", self.address)
    }

    /// Serves the redirect until `flow` accepts or rejects the first callback, times out or is
    /// cancelled. The listener is closed on return.
    ///
    /// `landing` is the page the browser tab goes to afterwards, so that no tab keeps the
    /// loopback address with the code. It must be an absolute `http` or `https` URL; any other
    /// value leaves the tab on the answer page.
    pub async fn await_code(
        self,
        flow: &IdentityFlow,
        landing: &str,
        cancellation: CancellationToken,
    ) -> Result<AuthorizationCode, IdentityError> {
        let (sender, mut receiver) = mpsc::channel(1);
        let listener = self.listener;
        let page: Arc<str> = callback_page(landing).into();
        // Raw spawn kept in logging-raw-spawn-baseline.json: client-only crate, and the server is
        // always aborted on return, which the supervisor would report as a cancelled task.
        let server = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                while connections.try_join_next().is_some() {}
                let Ok((stream, _peer)) = listener.accept().await else {
                    tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
                    continue;
                };
                // `JoinSet::len` also counts finished tasks that were not joined yet: reap the
                // connections that ended while this loop waited in `accept`.
                while connections.try_join_next().is_some() {}
                if connections.len() >= MAX_LOOPBACK_CONNECTIONS {
                    drop(stream);
                    continue;
                }
                let sender = sender.clone();
                let page = Arc::clone(&page);
                connections.spawn(async move {
                    if let Some(query) = serve_redirect(stream, &page).await {
                        let _ = sender.try_send(query);
                    }
                });
            }
        });
        let result = flow.await_callback(&mut receiver, cancellation).await;
        server.abort();
        let _ = server.await;
        result
    }
}

/// The answer to the callback. It drops the code from the address and the history, closes the tab
/// where the browser allows it and otherwise moves it to `landing`. An HTTP redirect would do less:
/// it cannot close the tab, and a `form-action` policy of the sign-in page also binds redirects.
fn callback_page(landing: &str) -> String {
    let absolute = landing.starts_with("https://") || landing.starts_with("http://");
    let refresh = if absolute {
        let escaped = landing
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!("<meta http-equiv=\"refresh\" content=\"1;url={escaped}\">")
    } else {
        String::new()
    };
    format!(
        "<!doctype html><html lang=\"pl\"><head><meta charset=\"utf-8\">\
         <meta name=\"referrer\" content=\"no-referrer\">{refresh}<title>Oteryn</title>\
         <script>history.replaceState(null,\"\",\"/\");window.close();</script></head>\
         <body><p>Możesz wrócić do gry Oteryn.</p><p>You can return to Oteryn.</p></body></html>"
    )
}

/// Answers one loopback request. Returns the query of a `GET /callback?...` request.
async fn serve_redirect(mut stream: TcpStream, page: &str) -> Option<String> {
    let request = tokio::time::timeout(CALLBACK_READ_TIMEOUT, read_request_line(&mut stream))
        .await
        .ok()
        .flatten();
    let query = request.as_ref().and_then(|(line, _rest)| {
        let target = line.strip_prefix("GET ")?.strip_suffix(" HTTP/1.1")?;
        target
            .strip_prefix(CALLBACK_PATH)?
            .strip_prefix('?')
            .map(str::to_owned)
    });
    if let Some((_line, rest)) = request {
        // Answering and closing while the browser is still sending headers resets the
        // connection: it then sees a broken pipe or a reset instead of the response. The query
        // is already known, so a head that ends late or never only delays the answer.
        let _ = tokio::time::timeout(CALLBACK_READ_TIMEOUT, drain_request_head(&mut stream, rest))
            .await;
    }
    let (status, kind, body) = if query.is_some() {
        ("200 OK", "text/html", page)
    } else {
        ("404 Not Found", "text/plain", "Not found.")
    };
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {kind}; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tokio::time::timeout(CALLBACK_READ_TIMEOUT, async {
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
    })
    .await;
    query
}

/// Returns the request line and the bytes read after it.
async fn read_request_line(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut line = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        line.extend_from_slice(&chunk[..read]);
        if let Some(end) = line.windows(2).position(|pair| pair == b"\r\n") {
            let rest = line.split_off(end);
            return Some((String::from_utf8(line).ok()?, rest));
        }
        if line.len() > MAX_CALLBACK_REQUEST_LINE_BYTES {
            return None;
        }
    }
}

/// Reads and discards the rest of the request head, starting with `rest` (the bytes from the
/// request line's CRLF on), until its blank line, the end of the stream or a read error. Only the
/// last three bytes are kept, so a head of any size is drained.
async fn drain_request_head(stream: &mut TcpStream, mut rest: Vec<u8>) {
    let mut chunk = [0_u8; 1024];
    loop {
        if rest.windows(4).any(|window| window == b"\r\n\r\n") {
            return;
        }
        rest.drain(..rest.len().saturating_sub(3));
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(read) => rest.extend_from_slice(&chunk[..read]),
        }
    }
}

fn base64_url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(char::from(TABLE[usize::from(first >> 2)]));
        output.push(char::from(
            TABLE[usize::from(((first & 0x03) << 4) | (second >> 4))],
        ));
        if chunk.len() > 1 {
            output.push(char::from(
                TABLE[usize::from(((second & 0x0f) << 2) | (third >> 6))],
            ));
        }
        if chunk.len() > 2 {
            output.push(char::from(TABLE[usize::from(third & 0x3f)]));
        }
    }
    output
}

fn percent_decode(value: &str) -> Result<String, IdentityError> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let high = bytes
                    .get(index + 1)
                    .copied()
                    .ok_or(IdentityError::InvalidCallback)?;
                let low = bytes
                    .get(index + 2)
                    .copied()
                    .ok_or(IdentityError::InvalidCallback)?;
                decoded.push((hex(high)? << 4) | hex(low)?);
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).map_err(|_error| IdentityError::InvalidCallback)
}

fn hex(value: u8) -> Result<u8, IdentityError> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),
        b'a'..=b'f' => Ok(value - b'a' + 10),
        b'A'..=b'F' => Ok(value - b'A' + 10),
        _ => Err(IdentityError::InvalidCallback),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_is_deterministic_and_redacted() -> Result<(), IdentityError> {
        let material = PkceMaterial::from_entropy(&[7_u8; 32])?;
        assert!(material.challenge().len() >= 43);
        assert_eq!(
            format!("{:?}", material.verifier()),
            "SecretString([REDACTED])"
        );
        Ok(())
    }

    #[test]
    fn pkce_rejects_entropy_below_minimum() {
        assert_eq!(
            PkceMaterial::from_entropy(&[7_u8; 31]),
            Err(IdentityError::EntropyLengthOutOfRange)
        );
    }

    #[test]
    fn pkce_accepts_minimum_entropy_with_exact_verifier_length() -> Result<(), IdentityError> {
        let material = PkceMaterial::from_entropy(&[7_u8; 32])?;
        assert_eq!(material.verifier().expose().len(), 43);
        Ok(())
    }

    #[test]
    fn pkce_accepts_maximum_entropy_with_exact_verifier_length() -> Result<(), IdentityError> {
        let material = PkceMaterial::from_entropy(&[7_u8; 96])?;
        assert_eq!(material.verifier().expose().len(), 128);
        Ok(())
    }

    #[test]
    fn pkce_rejects_entropy_above_maximum() {
        assert_eq!(
            PkceMaterial::from_entropy(&[7_u8; 97]),
            Err(IdentityError::EntropyLengthOutOfRange)
        );
    }

    const LANDING: &str = "https://login.example/";

    #[test]
    fn callback_page_escapes_the_landing_and_ignores_other_schemes() {
        let page = callback_page("https://a.example/?x=1&y=\"><script>");
        assert!(page.contains("url=https://a.example/?x=1&amp;y=&quot;&gt;&lt;script&gt;\""));
        assert!(!callback_page("javascript:alert(1)").contains("refresh"));
    }

    async fn get(redirect_uri: &str, path: &str) -> Result<String, std::io::Error> {
        let address = redirect_uri
            .trim_start_matches("http://")
            .trim_end_matches(CALLBACK_PATH);
        let mut stream = TcpStream::connect(address).await?;
        stream
            .write_all(format!("GET {path} HTTP/1.1\r\nhost: {address}\r\n\r\n").as_bytes())
            .await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        Ok(response)
    }

    #[test]
    fn loopback_redirect_returns_the_code_for_the_exact_state()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let uri = redirect.redirect_uri();
            assert!(uri.starts_with("http://127.0.0.1:"));
            assert!(uri.ends_with("/callback"));
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, Duration::from_secs(5));
            let waiting = tokio::spawn({
                let flow = flow.clone();
                async move {
                    redirect
                        .await_code(&flow, LANDING, CancellationToken::new())
                        .await
                }
            });
            let not_found = get(&uri, "/favicon.ico").await?;
            assert!(not_found.starts_with("HTTP/1.1 404"));
            let accepted = get(&uri, "/callback?code=abc&state=state-1").await?;
            assert!(accepted.starts_with("HTTP/1.1 200"));
            let (_, page) = accepted.split_once("\r\n\r\n").ok_or("page")?;
            assert!(!page.contains("abc") && !page.contains("state-1"));
            assert!(page.contains("history.replaceState(null,\"\",\"/\")"));
            assert!(page.contains("content=\"1;url=https://login.example/\""));
            let code = waiting.await??;
            assert_eq!(code.expose().expose(), "abc");
            assert!(get(&uri, "/callback?code=abc&state=state-1").await.is_err());

            let redirect = LoopbackRedirect::bind().await?;
            let uri = redirect.redirect_uri();
            let waiting = tokio::spawn(async move {
                redirect
                    .await_code(&flow, LANDING, CancellationToken::new())
                    .await
            });
            get(&uri, "/callback?code=abc&state=other").await?;
            assert_eq!(waiting.await?, Err(IdentityError::StateMismatch));
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_answers_only_after_the_whole_request_head()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let uri = redirect.redirect_uri();
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, Duration::from_secs(5));
            let waiting = tokio::spawn({
                let flow = flow.clone();
                async move {
                    redirect
                        .await_code(&flow, LANDING, CancellationToken::new())
                        .await
                }
            });
            let address = uri
                .trim_start_matches("http://")
                .trim_end_matches(CALLBACK_PATH);
            let mut stream = TcpStream::connect(address).await?;
            // A browser may send the request line and the headers in separate segments.
            stream
                .write_all(b"GET /callback?code=abc&state=state-1 HTTP/1.1\r\n")
                .await?;
            let mut early = [0_u8; 1];
            let early_read =
                tokio::time::timeout(Duration::from_millis(200), stream.read(&mut early)).await;
            assert!(
                early_read.is_err(),
                "answered before the request head ended"
            );
            stream
                .write_all(format!("host: {address}\r\n\r\n").as_bytes())
                .await?;
            let mut response = String::new();
            stream.read_to_string(&mut response).await?;
            assert!(response.starts_with("HTTP/1.1 200"));
            assert_eq!(waiting.await??.expose().expose(), "abc");
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_keeps_the_code_for_a_large_or_unfinished_head()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let cookie = "a".repeat(40 * 1024);
            for (head_end, code) in [
                (format!("cookie: {cookie}\r\n\r\n"), "large"),
                (String::new(), "unfinished"),
            ] {
                let redirect = LoopbackRedirect::bind().await?;
                let uri = redirect.redirect_uri();
                let flow = IdentityFlow::new(StateNonce::new("state-1")?, Duration::from_secs(5));
                let waiting = tokio::spawn(async move {
                    redirect
                        .await_code(&flow, LANDING, CancellationToken::new())
                        .await
                });
                let address = uri
                    .trim_start_matches("http://")
                    .trim_end_matches(CALLBACK_PATH);
                let mut stream = TcpStream::connect(address).await?;
                stream
                    .write_all(
                        format!("GET /callback?code={code}&state=state-1 HTTP/1.1\r\n{head_end}")
                            .as_bytes(),
                    )
                    .await?;
                // The unfinished head ends with the stream instead of a blank line.
                stream.shutdown().await?;
                let mut response = String::new();
                stream.read_to_string(&mut response).await?;
                assert!(response.starts_with("HTTP/1.1 200"), "{code}: {response}");
                assert_eq!(waiting.await??.expose().expose(), code);
            }
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_serves_the_callback_while_a_preconnect_is_idle()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let idle = TcpStream::connect(redirect.address).await?;
            let uri = redirect.redirect_uri();
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, CALLBACK_READ_TIMEOUT);
            let waiting = tokio::spawn(async move {
                redirect
                    .await_code(&flow, LANDING, CancellationToken::new())
                    .await
            });
            let response = tokio::time::timeout(
                Duration::from_secs(2),
                get(&uri, "/callback?code=abc&state=state-1"),
            )
            .await
            .map_err(|_| "idle preconnect delayed the callback")??;
            assert!(response.starts_with("HTTP/1.1 200"));
            assert_eq!(waiting.await??.expose().expose(), "abc");
            drop(idle);
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_closes_connections_above_the_cap_unread()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let address = redirect.address;
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, Duration::from_secs(3600));
            let waiting = tokio::spawn(async move {
                redirect
                    .await_code(&flow, LANDING, CancellationToken::new())
                    .await
            });
            let mut idle = Vec::new();
            for _ in 0..MAX_LOOPBACK_CONNECTIONS {
                idle.push(TcpStream::connect(address).await?);
                tokio::task::yield_now().await;
            }
            let mut over = TcpStream::connect(address).await?;
            let mut response = Vec::new();
            over.read_to_end(&mut response).await?;
            assert!(
                response.is_empty(),
                "the connection above the cap was served"
            );
            drop(idle);
            let uri = format!("http://{address}{CALLBACK_PATH}");
            let response = get(&uri, "/callback?code=abc&state=state-1").await?;
            assert!(response.starts_with("HTTP/1.1 200"));
            assert_eq!(waiting.await??.expose().expose(), "abc");
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_serves_the_callback_after_capped_preconnects_close()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let address = redirect.address;
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, Duration::from_secs(3600));
            let waiting = tokio::spawn(async move {
                redirect
                    .await_code(&flow, LANDING, CancellationToken::new())
                    .await
            });
            let mut idle = Vec::new();
            for _ in 0..MAX_LOOPBACK_CONNECTIONS {
                idle.push(TcpStream::connect(address).await?);
                tokio::task::yield_now().await;
            }
            // Every preconnect closes and its task finishes while the loop waits in `accept`.
            drop(idle);
            tokio::time::sleep(Duration::from_millis(200)).await;
            let uri = format!("http://{address}{CALLBACK_PATH}");
            let response = get(&uri, "/callback?code=abc&state=state-1").await?;
            assert!(response.starts_with("HTTP/1.1 200"), "{response:?}");
            assert_eq!(waiting.await??.expose().expose(), "abc");
            Ok(())
        })
    }

    #[test]
    fn loopback_redirect_times_out_draining_a_head_when_the_client_stays_open()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let redirect = LoopbackRedirect::bind().await?;
            let mut stream = TcpStream::connect(redirect.address).await?;
            let flow = IdentityFlow::new(StateNonce::new("state-1")?, CALLBACK_READ_TIMEOUT * 2);
            let waiting = tokio::spawn(async move {
                redirect
                    .await_code(&flow, LANDING, CancellationToken::new())
                    .await
            });
            let started = tokio::time::Instant::now();
            stream
                .write_all(b"GET /callback?code=abc&state=state-1 HTTP/1.1\r\nhost: localhost\r\n")
                .await?;
            let mut response = String::new();
            tokio::time::timeout(
                CALLBACK_READ_TIMEOUT * 2,
                stream.read_to_string(&mut response),
            )
            .await??;
            assert!(started.elapsed() >= CALLBACK_READ_TIMEOUT);
            assert!(response.starts_with("HTTP/1.1 200"));
            assert_eq!(waiting.await??.expose().expose(), "abc");
            Ok(())
        })
    }

    #[test]
    fn callback_requires_exact_state() -> Result<(), IdentityError> {
        let callback = CallbackResult::parse_query("code=a%2Db&state=state-1")?;
        assert_eq!(callback.state.as_str(), "state-1");
        assert_eq!(callback.code.expose().expose(), "a-b");
        Ok(())
    }
}
