//! Dev/qualification-only native Oteryn Game client (ADR-0011 §6, ADR-0020 lane N1): a thin
//! harness over the transport-neutral session crate (`oteryn-session`) and the TLS/TCP adapter
//! (`oteryn-session-tcp`). It connects to a real game server over rustls TLS 1.3 with ALPN
//! `oteryn-game/1` (the adapter), admits with a caller-supplied grant (the same `ClientBootstrap`
//! mechanism the shipped server accepts), decodes the join snapshot's state domains, and then
//! drives the admitted session with the two registered gameplay commands: `step`
//! (FIRST-CONTROL-WIRE-V1 command type 1) and `use_object` (USE-WIRE-V1 command type 2), decoding
//! each `CommandResult` disposition and the server-sequenced `WORLD_SPATIAL` /
//! `WORLD_OBJECT_OVERLAY` deltas that follow it (the session crate).
//!
//! This crate holds no codec and no session logic of its own: it keeps the public
//! `JoinRequest`/`connect_and_join`/`connect_session`/`DevClientSession`/`DevClientError` test
//! surface and delegates to the two crates above.
//!
//! Not a production client entry. The shipped native client stays fail-closed behind
//! `PreNativeProtocol` (ADR-0011 §3/§5); this dev harness is the explicit exception ADR-0011 §6
//! allows, and it is kept out of both production closures (`oteryn-client`, `oteryn-game-server`)
//! by `workspace-boundaries.toml`.

use oteryn_protocol_oteryn::actor_spell::{ActorVitals, SpellTarget};
use oteryn_protocol_oteryn::world_object::{self, WorldObjectOverlayEntry};
use oteryn_protocol_oteryn::world_spatial::{self, StepDirection, WorldSpatialObservation};
use oteryn_protocol_oteryn::{CharacterId, FoundationProtocolError};
/// Default support sent by this harness, shared with the native session.
pub use oteryn_session::CLIENT_SUPPORTED_CAPABILITIES;
pub use oteryn_session::SessionError;
use oteryn_session::{Admission, Session};
pub use oteryn_session::{
    AppliedDelta, CastOutcome, CharacterInventory, ChatDisposition, ChatIntent, ChatLine, ChatLog,
    ChatOutcome, ChatRoom, ChatRoomSet, ChatSpeaker, ChatSpeechMode, ChatWireError, CommandOutcome,
    DuplicateOutcome, EntityDetail, EntityKind, EntityRef, GuildChatLine, GuildRoomState,
    ItemEntry, ItemHandle, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
    ItemMoveOutcomeResult, JoinSnapshot, MAX_CHARACTER_INVENTORY_ITEMS, MAX_CHAT_LOG_LINES,
    MAX_CHAT_NAME_BYTES, MAX_CHAT_TEXT_BYTES, MAX_CHAT_WAIT_SECONDS,
    MAX_CORPSE_CONTAINER_48_ENTRIES, MAX_OPEN_CONTAINER_ENTRIES, MAX_QUEUED_EVENTS, OpenContainer,
    SessionEvent, StepOutcome, UseOutcome, WorldEntities, WorldSpatialEntitiesDelta,
    WorldSpatialEntity,
};
use oteryn_session_tcp::{TcpAdapterError, TcpConnect, TcpTlsStream};
use rustls::pki_types::CertificateDer;
use std::error::Error as StdError;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

pub use oteryn_client_runtime as client_runtime;
pub use oteryn_client_ui as client_ui;
pub use oteryn_session as native_session;

/// Everything `connect_and_join` needs to admit with one grant and read its join snapshot.
#[derive(Debug, Clone, Copy)]
pub struct JoinRequest<'a> {
    /// The server's real loopback (or routable) TCP address.
    pub address: SocketAddr,
    /// The TLS server name to verify the presented certificate against.
    pub server_name: &'a str,
    /// The single trust root the connection's certificate must chain to.
    pub root_certificate: &'a CertificateDer<'static>,
    /// FND-02 `ClientBootstrap.schema_revision`. Any nonzero value the server accepts.
    pub schema_revision: u32,
    pub character_id: CharacterId,
    /// The signed admission grant (e.g. a WP5 fixture grant JWT), as the wire's
    /// `admission_material` bytes.
    pub admission_material: &'a [u8],
    pub client_build_id: &'a str,
    /// Bounds the TCP connect, the TLS handshake, and each individual frame read of the join
    /// sequence (`ServerAccepted`, `SnapshotBegin`, `SnapshotChunk`, `SnapshotCommit`) —
    /// consistent with the neighbouring seam-qualification TLS-connect (30s) and
    /// read-to-completion (20s) timeouts in `qualification.rs`. A stalled server fails with
    /// `DevClientError::Timeout` (transport) or a wrapped `SessionError::Timeout`
    /// (session), naming the stalled stage.
    pub deadline: Duration,
}

/// The dev client's TLS/TCP adapter failures and transport-neutral session errors.
#[derive(Debug)]
pub enum DevClientError {
    Tls(rustls::Error),
    Io(io::Error),
    InvalidServerName,
    /// The negotiated TLS ALPN protocol was not exactly `oteryn-game/1`.
    AlpnMismatch,
    /// The TCP connect or TLS handshake exceeded `JoinRequest::deadline`.
    Timeout(&'static str),
    Session(SessionError),
    /// Operation context retained by the diagnostic harness without exposing admission material
    /// or player identity.
    Context {
        phase: &'static str,
        elapsed: Duration,
        last_frame: String,
        source: Box<DevClientError>,
    },
}

impl From<SessionError> for DevClientError {
    fn from(error: SessionError) -> Self {
        Self::Session(error)
    }
}

impl From<TcpAdapterError> for DevClientError {
    fn from(error: TcpAdapterError) -> Self {
        match error {
            TcpAdapterError::Tls(error) => Self::Tls(error),
            TcpAdapterError::Io(error) => Self::Io(error),
            TcpAdapterError::InvalidServerName => Self::InvalidServerName,
            TcpAdapterError::AlpnMismatch => Self::AlpnMismatch,
            TcpAdapterError::Timeout(stage) => Self::Timeout(stage),
        }
    }
}

impl From<io::Error> for DevClientError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<FoundationProtocolError> for DevClientError {
    fn from(error: FoundationProtocolError) -> Self {
        Self::Session(SessionError::from(error))
    }
}

impl From<world_spatial::WorldSpatialError> for DevClientError {
    fn from(error: world_spatial::WorldSpatialError) -> Self {
        Self::Session(SessionError::from(error))
    }
}

impl From<world_object::WorldObjectError> for DevClientError {
    fn from(error: world_object::WorldObjectError) -> Self {
        Self::Session(SessionError::from(error))
    }
}

impl fmt::Display for DevClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tls(error) => write!(formatter, "TLS setup failed: {error}"),
            Self::Io(error) => write!(formatter, "transport I/O failed: {error}"),
            Self::InvalidServerName => write!(formatter, "invalid TLS server name"),
            Self::AlpnMismatch => write!(
                formatter,
                "TLS ALPN mismatch: server did not negotiate oteryn-game/1"
            ),
            Self::Timeout(stage) => write!(formatter, "timed out waiting for {stage}"),
            Self::Session(error) => fmt::Display::fmt(error, formatter),
            Self::Context {
                phase,
                elapsed,
                last_frame,
                source,
            } => write!(
                formatter,
                "{source} in {phase} after {:.3}s, last frame {last_frame}",
                elapsed.as_secs_f64()
            ),
        }
    }
}

impl StdError for DevClientError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Tls(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Session(error) => Some(error),
            Self::Context { source, .. } => Some(source),
            Self::InvalidServerName | Self::AlpnMismatch | Self::Timeout(_) => None,
        }
    }
}

fn contextualize(
    error: impl Into<DevClientError>,
    phase: &'static str,
    started: Instant,
    last_frame: impl Into<String>,
) -> DevClientError {
    DevClientError::Context {
        phase,
        elapsed: started.elapsed(),
        last_frame: last_frame.into(),
        source: Box::new(error.into()),
    }
}

fn contextualize_session(
    error: SessionError,
    phase: &'static str,
    started: Instant,
    last_frame: impl Into<String>,
) -> DevClientError {
    if matches!(error, SessionError::Io(_) | SessionError::Timeout(_)) {
        contextualize(error, phase, started, last_frame)
    } else {
        DevClientError::Session(error)
    }
}

fn contextualize_transport(error: TcpAdapterError, started: Instant) -> DevClientError {
    if matches!(error, TcpAdapterError::Io(_) | TcpAdapterError::Timeout(_)) {
        contextualize(error, "connect", started, "none")
    } else {
        error.into()
    }
}

fn join_last_frame(error: &SessionError) -> &'static str {
    match error {
        SessionError::Timeout("ServerAccepted") | SessionError::NotAdmitted(_) => "none",
        SessionError::Timeout("SnapshotBegin") => "ServerAccepted",
        SessionError::Timeout("SnapshotChunk") => "SnapshotBegin",
        SessionError::Timeout("SnapshotCommit") => "SnapshotChunk",
        _ => "unknown",
    }
}
/// Connects to `request.address` over rustls TLS 1.3 with ALPN `oteryn-game/1` (the TCP adapter
/// rejects any other or absent negotiated ALPN before sending anything), admits with the
/// request's grant and decodes the join snapshot (see `Session::admit` for every check it makes).
/// The TCP connect, the TLS handshake, and every frame read are bounded by `request.deadline`.
///
/// Returns the decoded snapshot only and drops the connection; use `connect_session` to keep the
/// admitted session and drive it with `step`/`use_object`.
pub async fn connect_and_join(request: JoinRequest<'_>) -> Result<JoinSnapshot, DevClientError> {
    connect_session(request)
        .await
        .map(DevClientSession::into_join_snapshot)
}

/// `connect_and_join`'s full join, but keeps the admitted connection: see
/// `oteryn_session::Session` for the sequence, revision and liveness discipline it carries.
pub async fn connect_session(request: JoinRequest<'_>) -> Result<DevClientSession, DevClientError> {
    connect_session_recording(request, None).await
}

/// Retain server bytes on a qualification session without storing its grant.
pub async fn connect_session_recording(
    request: JoinRequest<'_>,
    capture: Option<ServerCapture>,
) -> Result<DevClientSession, DevClientError> {
    let started = Instant::now();
    let stream = oteryn_session_tcp::connect(TcpConnect {
        address: request.address,
        server_name: request.server_name,
        root_certificate: request.root_certificate,
        deadline: request.deadline,
    })
    .await
    .map_err(|error| contextualize_transport(error, started))?;
    let session = Session::admit(
        ObservedStream { stream, capture: capture.clone() },
        Admission {
            appearance_items: None,
            schema_revision: request.schema_revision,
            character_id: request.character_id,
            admission_material: request.admission_material,
            client_build_id: request.client_build_id,
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: request.deadline,
        },
    )
    .await
    .map_err(|error| {
        let last_frame = join_last_frame(&error);
        contextualize_session(error, "join_snapshot", started, last_frame)
    })?;
    if let Some(capture) = capture {
        *capture.1.lock().map_err(|_| std::io::Error::other("command capture lock poisoned"))? =
            Some(Vec::new());
    }
    Ok(DevClientSession { session, started })
}

/// Connect a fresh TLS transport and recover the same server session with its retained selection.
pub async fn resume_session(
    transport: oteryn_session_tcp::TcpConnect<'_>,
    previous: oteryn_session::RecoveryState,
    recovery: oteryn_session::Recovery<'_>,
) -> Result<DevClientSession, DevClientError> {
    let started = Instant::now();
    let stream = oteryn_session_tcp::connect(transport)
        .await
        .map_err(|error| contextualize_transport(error, started))?;
    let session = Session::resume(
        ObservedStream {
            stream,
            capture: None,
        },
        previous,
        recovery,
    )
    .await
    .map_err(|error| contextualize_session(error, "resume", started, "unknown"))?;
    Ok(DevClientSession { session, started })
}

pub use oteryn_session::{Recovery, RecoveryState};
pub use oteryn_session_tcp::TcpConnect as RecoveryTransport;

/// Capture state shared with the qualification driver. Bootstrap writes are excluded.
#[derive(Clone)]
pub struct ServerCapture(
    std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
);

impl Default for ServerCapture {
    fn default() -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(Some(Vec::new()))), Default::default())
    }
}

impl fmt::Debug for ServerCapture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ServerCapture")
    }
}

impl ServerCapture {
    /// The exact inbound byte boundary before the driver submits its gesture.
    pub fn received_len(&self) -> std::io::Result<usize> {
        self.0.lock()
            .map_err(|_| std::io::Error::other("server capture lock poisoned"))?
            .as_ref()
            .map(Vec::len)
            .ok_or_else(|| std::io::Error::other("server capture inactive"))
    }

    pub fn finish_commands(&self) -> std::io::Result<Vec<u8>> {
        self.1.lock()
            .map_err(|_| std::io::Error::other("command capture lock poisoned"))?
            .take()
            .ok_or_else(|| std::io::Error::other("command capture inactive"))
    }

    pub fn finish(&self) -> std::io::Result<Vec<u8>> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("server capture lock poisoned"))?
            .take()
            .ok_or_else(|| std::io::Error::other("server capture already finished"))
    }
}

#[derive(Debug)]
pub struct ObservedStream {
    stream: TcpTlsStream,
    capture: Option<ServerCapture>,
}

impl tokio::io::AsyncRead for ObservedStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let start = buf.filled().len();
        let result = std::pin::Pin::new(&mut this.stream).poll_read(cx, buf);
        if matches!(result, std::task::Poll::Ready(Ok(())))
            && let Some(capture) = &this.capture
        {
            let Ok(mut capture) = capture.0.lock() else {
                return std::task::Poll::Ready(Err(std::io::Error::other(
                    "server capture lock poisoned",
                )));
            };
            let Some(bytes) = capture.as_mut() else {
                return result;
            };
            let read = &buf.filled()[start..];
            if bytes.len().saturating_add(read.len()) > 16 * 1024 * 1024 {
                return std::task::Poll::Ready(Err(std::io::Error::other(
                    "server capture exceeds 16 MiB",
                )));
            }
            bytes.extend_from_slice(read);
        }
        result
    }
}

impl tokio::io::AsyncWrite for ObservedStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let stream = self.get_mut();
        let result = std::pin::Pin::new(&mut stream.stream).poll_write(cx, bytes);
        if let std::task::Poll::Ready(Ok(written)) = result
            && let Some(capture) = &stream.capture
        {
            let mut capture = capture.1.lock()
                .map_err(|_| std::io::Error::other("command capture lock poisoned"))?;
            if let Some(recorded) = capture.as_mut() {
                if recorded.len().saturating_add(written) > 16 * 1024 * 1024 {
                    return std::task::Poll::Ready(Err(std::io::Error::other(
                        "command capture exceeds 16 MiB",
                    )));
                }
                recorded.extend_from_slice(&bytes[..written]);
            }
        }
        result
    }
    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }
    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

/// An admitted, joined game session over the TLS/TCP adapter: `oteryn_session::Session` with the
/// dev client's error type. Dropping it closes the connection.
#[derive(Debug)]
pub struct DevClientSession {
    session: Session<ObservedStream>,
    started: Instant,
}

impl DevClientSession {
    /// Drops the TLS stream and retains only client continuity for a later recovery attempt.
    pub fn disconnect(self) -> RecoveryState {
        self.session.disconnect()
    }

    /// Close after flushing a step, leaving its outcome unread for recovery qualification.
    pub async fn disconnect_after_step(
        self,
        direction: StepDirection,
    ) -> Result<RecoveryState, DevClientError> {
        let sequence = self.last_server_sequence();
        let started = self.started;
        self.session
            .disconnect_after_step(direction)
            .await
            .map_err(|error| {
                contextualize_session(
                    error,
                    "command",
                    started,
                    format!("server_sequence={sequence}"),
                )
            })
    }

    /// The session used by the native feature adapters. Qualification code deliberately uses
    /// this instead of manufacturing command frames or decoding replies itself.
    pub fn session_mut(&mut self) -> &mut Session<ObservedStream> {
        &mut self.session
    }

    /// The join snapshot exactly as decoded, before any command.
    pub fn join_snapshot(&self) -> &JoinSnapshot {
        self.session.join_snapshot()
    }

    pub fn into_join_snapshot(self) -> JoinSnapshot {
        self.session.into_join_snapshot()
    }

    /// The own-actor position after every delta applied so far.
    pub fn world_spatial(&self) -> &WorldSpatialObservation {
        self.session.world_spatial()
    }

    /// The visible entities after every delta applied so far; `Some` exactly when the server
    /// selected capability 6 `WORLD_SPATIAL_ENTITIES`.
    pub fn world_entities(&self) -> Option<&WorldEntities> {
        self.session.world_entities()
    }

    /// The overlay entries after every delta applied so far.
    pub fn world_object_overlay(&self) -> &[WorldObjectOverlayEntry] {
        self.session.world_object_overlay()
    }

    /// The open rooms and the last `MAX_CHAT_LOG_LINES` lines; `Some` exactly when the server
    /// selected capability 7 `CHAT_V1`.
    pub fn chat_log(&self) -> Option<&ChatLog> {
        self.session.chat_log()
    }

    /// The inventory after every delta applied so far; `Some` exactly when the server selected
    /// capability 4 `ITEM_VIEW_MOVE_V1`.
    pub fn inventory(&self) -> Option<&CharacterInventory> {
        self.session.inventory()
    }

    /// The open corpse after every delta applied so far; `Some` exactly when capability 4 is
    /// selected.
    pub fn open_container(&self) -> Option<&OpenContainer> {
        self.session.open_container()
    }

    /// The own-actor vitals after every delta applied so far, if the server has sent any.
    pub fn actor_vitals(&self) -> Option<&ActorVitals> {
        self.session.actor_vitals()
    }

    /// The `CommandId` the next `step`/`use_object`/`cast_spell` will send.
    pub fn next_command_id(&self) -> u64 {
        self.session.next_command_id()
    }

    /// The `server_sequence` of the last frame applied (initially the snapshot's target).
    pub fn last_server_sequence(&self) -> u64 {
        self.session.last_server_sequence()
    }

    /// Returns (and clears) the duplicate-status results received while reading command results.
    pub fn take_duplicate_outcomes(&mut self) -> Vec<DuplicateOutcome> {
        self.session.take_duplicate_outcomes()
    }

    /// Returns (and clears) the pushed deltas applied since the last call. See
    /// `Session::take_events`.
    pub fn take_events(&mut self) -> Vec<SessionEvent> {
        self.session.take_events()
    }

    /// See `Session::service_liveness`.
    pub async fn service_liveness(&mut self, duration: Duration) -> Result<(), DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .service_liveness(duration)
            .await
            .map_err(|error| self.command_error(error, "liveness", sequence))
    }

    /// Wait for pushed domain events while retaining qualification diagnostics on failure.
    pub async fn wait_for_events(
        &mut self,
        duration: Duration,
    ) -> Result<Vec<SessionEvent>, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .wait_for_events(duration)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::step`.
    pub async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .step(direction)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::step_retrying`.
    pub async fn step_retrying(
        &mut self,
        direction: StepDirection,
    ) -> Result<StepOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .step_retrying(direction)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::selected_capabilities`.
    pub fn selected_capabilities(&self) -> &[u32] {
        self.session.selected_capabilities()
    }

    /// See `Session::cast_spell`.
    pub async fn cast_spell(
        &mut self,
        spell: NonZeroU32,
        target: SpellTarget,
        aim_at_target: bool,
    ) -> Result<CastOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .cast_spell(spell, target, aim_at_target)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::use_item`.
    pub async fn use_item(&mut self, handle: ItemHandle) -> Result<UseOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .use_item(handle)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::move_item`.
    pub async fn move_item(
        &mut self,
        intent: &ItemMoveIntent,
    ) -> Result<ItemMoveOutcomeResult, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .move_item(intent)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::chat`.
    pub async fn chat(&mut self, intent: &ChatIntent) -> Result<ChatOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .chat(intent)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    /// See `Session::use_object`.
    pub async fn use_object(
        &mut self,
        placement: &[u8],
        expected_revision: u64,
    ) -> Result<UseOutcome, DevClientError> {
        let sequence = self.last_server_sequence();
        self.session
            .use_object(placement, expected_revision)
            .await
            .map_err(|error| self.command_error(error, "command", sequence))
    }

    fn command_error(
        &self,
        error: SessionError,
        phase: &'static str,
        last_sequence: u64,
    ) -> DevClientError {
        contextualize_session(
            error,
            phase,
            self.started,
            format!("server_sequence={last_sequence}"),
        )
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/e2e_c18a.rs"]
mod e2e_c18a;

#[cfg(test)]
#[path = "tests/e2e_s05.rs"]
mod e2e_s05;
