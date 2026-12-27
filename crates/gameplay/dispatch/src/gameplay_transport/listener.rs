use super::*;
use tokio::io::AsyncWriteExt;

/// Sends what is queued and then the end of the TLS session. False when the peer did not take
/// it in time.
async fn shutdown_tls(stream: &mut IoStream) -> bool {
    tokio::time::timeout(Duration::from_millis(250), stream.shutdown())
        .await
        .is_ok()
}

/// Ends the socket of a connection before its place in the listener is free, and with it the
/// task that owns the socket.
async fn end_socket(stream: IoStream, socket: Option<IoTask>, in_time: bool) {
    drop(stream);
    match socket {
        Some(socket) if in_time => socket.closed().await,
        Some(socket) => socket.abandon().await,
        None => {}
    }
}
use oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use tokio::sync::watch;

mod io_task;
mod wakes;
use io_task::{IoStream, IoTask};
use wakes::{Tracked, Wakes};

type LossKey = (GameSessionId, u64);

/// The loss and grace work of one ended admitted connection.
type Lifecycle<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

tokio::task_local! {
    static LOSS_SIGNALS: RefCell<HashMap<LossKey, std::sync::Weak<LossSignal>>>;
    static CONNECTION_FAILURE: RefCell<ConnectionFailure>;
}

/// A Prepare keeps its exact generation's signal alive across its proof and
/// security reads, including when a loss begins and finishes during those reads.
pub(super) struct LossSignal {
    key: LossKey,
    state: watch::Sender<LossState>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LossState {
    Idle,
    Publishing,
    Settled,
}

pub(super) fn transport_loss_signal(
    session: GameSessionId,
    generation: u64,
) -> Option<Arc<LossSignal>> {
    let key = (session, generation);
    LOSS_SIGNALS
        .try_with(|signals| {
            let mut signals = signals.borrow_mut();
            if let Some(signal) = signals.get(&key).and_then(std::sync::Weak::upgrade) {
                return signal;
            }
            let signal = Arc::new(LossSignal {
                key,
                state: watch::channel(LossState::Idle).0,
            });
            signals.insert(key, Arc::downgrade(&signal));
            signal
        })
        .ok()
}

impl LossSignal {
    /// A completed publication also invalidates a proof read from before it.
    pub(super) fn publication(&self) -> Option<impl Future<Output = ()> + use<>> {
        let mut state = self.state.subscribe();
        if *state.borrow_and_update() == LossState::Idle {
            return None;
        }
        Some(async move {
            let _ = state
                .wait_for(|state| *state != LossState::Publishing)
                .await;
        })
    }
}

impl Drop for LossSignal {
    fn drop(&mut self) {
        let _ = LOSS_SIGNALS.try_with(|signals| signals.borrow_mut().remove(&self.key));
    }
}

/// Notification only. The existing loss lifecycle owns all durable changes.
struct LossPublication(Arc<LossSignal>);

impl LossPublication {
    fn begin(key: LossKey) -> Option<Self> {
        let signal = transport_loss_signal(key.0, key.1)?;
        if signal.state.send_replace(LossState::Publishing) == LossState::Publishing {
            return None;
        }
        Some(Self(signal))
    }
}

impl Drop for LossPublication {
    fn drop(&mut self) {
        self.0.state.send_replace(LossState::Settled);
    }
}

#[derive(Default)]
struct ConnectionFailure {
    owner: Option<LossKey>,
    cause: Option<tcp_tls::FrameFailure>,
    publication: Option<LossPublication>,
}

fn loss_key(session: AdmittedSession) -> LossKey {
    (
        session.game_session_id,
        session.continuity.connection_generation,
    )
}

pub(super) fn transport_owner(session: AdmittedSession) {
    let _ = CONNECTION_FAILURE.try_with(|failure| {
        let mut failure = failure.borrow_mut();
        let owner = loss_key(session);
        if failure.owner != Some(owner) {
            failure.owner = Some(owner);
            if failure.publication.is_some() {
                failure.publication = LossPublication::begin(owner);
            }
        }
    });
}

pub(super) fn record_transport_failure(cause: tcp_tls::FrameFailure) {
    let _ = CONNECTION_FAILURE.try_with(|failure| {
        let mut failure = failure.borrow_mut();
        if failure.cause.is_none() {
            failure.cause = Some(cause);
        }
        if failure.publication.is_none()
            && connection::join_recovery::JOIN_RECOVERY.with(|join| join.published())
            && let Some(owner) = failure.owner
        {
            failure.publication = LossPublication::begin(owner);
        }
    });
}

#[cfg(test)]
pub(super) async fn capture_transport_failure<T>(
    work: impl Future<Output = T>,
) -> (T, Option<tcp_tls::FrameFailure>) {
    CONNECTION_FAILURE
        .scope(RefCell::default(), async {
            let result = connection::join_recovery::JOIN_RECOVERY
                .scope(connection::join_recovery::JoinRecovery::default(), work)
                .await;
            let cause = CONNECTION_FAILURE.with(|failure| failure.borrow().cause);
            (result, cause)
        })
        .await
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReconnectCheckpoint {
    ServeEnded,
    HotkeyEof,
    SecurityRead,
    ProofRead,
    LossLifecycle,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct ReconnectPause {
    entered: std::cell::Cell<bool>,
    pub(super) reached: tokio::sync::Notify,
    pub(super) proceed: tokio::sync::Notify,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static RECONNECT_PAUSES: Vec<(ReconnectCheckpoint, std::rc::Rc<ReconnectPause>)>;
}

#[cfg(test)]
pub(super) async fn reconnect_checkpoint(point: ReconnectCheckpoint) {
    if let Ok(Some(pause)) = RECONNECT_PAUSES.try_with(|pauses| {
        pauses
            .iter()
            .find(|(at, _)| *at == point)
            .map(|(_, pause)| std::rc::Rc::clone(pause))
    }) && !pause.entered.replace(true)
    {
        pause.reached.notify_one();
        pause.proceed.notified().await;
    }
}

/// One accepted connection. It holds a pre-admission place until `past_admission`.
struct OpenConnection<'a> {
    past_admission: Rc<Cell<bool>>,
    work: Tracked<Pin<Box<dyn Future<Output = Option<EndedConnection>> + 'a>>>,
}

fn entering_connections(connections: &[OpenConnection<'_>]) -> usize {
    connections
        .iter()
        .filter(|connection| !connection.past_admission.get())
        .count()
}

struct EndedConnection {
    lost: LostControl,
    publication: Option<LossPublication>,
}

pub async fn serve_listener<
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
    O: ConnectionObserver,
>(
    listener: &TcpListener,
    tls: &Arc<rustls::ServerConfig>,
    limits: ListenerLimits,
    authority: &A,
    identifiers: &I,
    observer: &O,
    shutdown: &CancellationToken,
) {
    serve_listener_with_drain(
        listener,
        tls,
        limits,
        authority,
        identifiers,
        observer,
        shutdown,
        None,
    )
    .await;
}

/// Serve gameplay connections until `shutdown`. Accepting stops at the budget of
/// connections before admission and at the budget of all open connections
/// (backpressure through the listen backlog). On shutdown the
/// listener stops accepting and entry work is cancelled, while an admission
/// already handed to the owning authority completes before this returns.
#[allow(clippy::too_many_arguments)]
pub(super) async fn serve_listener_with_drain<A, I, O>(
    listener: &TcpListener,
    tls: &Arc<rustls::ServerConfig>,
    limits: ListenerLimits,
    authority: &A,
    identifiers: &I,
    observer: &O,
    shutdown: &CancellationToken,
    drain: Option<&gameplay_drain::GameplayDrain>,
) where
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
    O: ConnectionObserver,
{
    let units = Semaphore::new(limits.handshake_units);
    // A wake of one connection or lifecycle polls only that one; everything else here polls
    // with the waker of the listener itself.
    let wakes = Wakes::default();
    let mut connections: Vec<OpenConnection<'_>> = Vec::new();
    // Loss/grace lifecycles of ended admitted connections. They hold no socket
    // and at most one exists per admitted session, so they stay outside the
    // connection budget; shutdown cancels them.
    let mut lifecycles: Vec<Tracked<Lifecycle<'_>>> = Vec::new();
    let mut stopping = pin!(async {
        match drain {
            Some(drain) => {
                let _ = first(shutdown.cancelled(), drain.requested()).await;
            }
            None => shutdown.cancelled().await,
        }
    });
    let mut stopped = false;
    let mut loss_drain_timeout = None;
    // After an accept error (e.g. EMFILE) accepting pauses instead of spinning.
    let mut accept_pause: Option<Pin<Box<tokio::time::Sleep>>> = None;
    let listener = poll_fn(|context| {
        let poll_started = std::time::Instant::now();
        let measured = node_metrics::listener_poll_started();
        wakes.listen(context);
        if !stopped && stopping.as_mut().poll(context).is_ready() {
            stopped = true;
            if drain.and_then(|drain| drain.reset()).is_some() {
                loss_drain_timeout = Some(Box::pin(tokio::time::sleep(RESET_LOSS_DRAIN_WINDOW)));
            }
        }
        let loss_drain_elapsed = loss_drain_timeout
            .as_mut()
            .is_some_and(|timeout| timeout.as_mut().poll(context).is_ready());
        if let Some(pause) = accept_pause.as_mut()
            && pause.as_mut().poll(context).is_ready()
        {
            accept_pause = None;
        }
        let mut entering = entering_connections(&connections);
        while !stopped && accept_pause.is_none() && limits.has_room(connections.len(), entering) {
            match listener.poll_accept(context) {
                Poll::Ready(Ok((stream, peer))) => {
                    let past_admission = Rc::new(Cell::new(false));
                    let admitted = Rc::clone(&past_admission);
                    let work: Pin<Box<dyn Future<Output = Option<EndedConnection>> + '_>> =
                        Box::pin(DurabilityRoot::with_holder_owner(
                            connection_source::accepted_from(
                                peer,
                                serve_accepted(
                                    stream,
                                    tls,
                                    &units,
                                    (limits.entry_deadline, limits.handshake_deadline),
                                    authority,
                                    identifiers,
                                    observer,
                                    shutdown,
                                    drain,
                                    past_admission,
                                ),
                            ),
                        ));
                    entering += 1;
                    connections.push(OpenConnection {
                        past_admission: admitted,
                        work: wakes.track(work),
                    });
                }
                Poll::Ready(Err(_)) => {
                    let mut pause = Box::pin(tokio::time::sleep(ACCEPT_ERROR_PAUSE));
                    // Registers the wake-up that resumes accepting.
                    let _ = pause.as_mut().poll(context);
                    accept_pause = Some(pause);
                }
                Poll::Pending => break,
            }
        }
        let was_full = !limits.has_room(connections.len(), entering);
        connections.retain_mut(|connection| {
            let polled = connection
                .work
                .poll_woken(|work, context| timed_poll(work.as_mut(), context));
            match polled {
                Poll::Pending => true,
                Poll::Ready(lost) => {
                    if let Some(EndedConnection { lost, publication }) = lost
                        && !loss_drain_elapsed
                    {
                        let lifecycle: Lifecycle<'_> = Box::pin(DurabilityRoot::with_holder_owner(
                            run_control_loss_lifecycle(authority, lost, shutdown, publication),
                        ));
                        let mut lifecycle = wakes.track(lifecycle);
                        // Registers the lifecycle's first wake-up.
                        if poll_lifecycle(&mut lifecycle).is_pending() {
                            lifecycles.push(lifecycle);
                        }
                    }
                    false
                }
            }
        });
        if was_full
            && limits.has_room(connections.len(), entering_connections(&connections))
            && !stopped
        {
            // Accept was skipped while full. Poll it again after a connection ended or
            // passed its admission, even when no connection can wake this listener.
            context.waker().wake_by_ref();
        }
        if loss_drain_elapsed {
            lifecycles.clear();
        } else {
            lifecycles.retain_mut(|lifecycle| poll_lifecycle(lifecycle).is_pending());
        }
        let polled = poll_started.elapsed();
        if polled >= LISTENER_POLL_REPORT {
            operator_event(&format!(
                "event=listener_poll_slow ms={} connections={} lifecycles={}",
                polled.as_millis(),
                connections.len(),
                lifecycles.len(),
            ));
        }
        node_metrics::listener_polled(measured, connections.len());
        if stopped && connections.is_empty() && lifecycles.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    });
    LOSS_SIGNALS.scope(RefCell::default(), listener).await;
}

/// One poll of the shared listener task, or of one connection in it, that runs at least this
/// long is reported (NBDIAG-6): every other connection, including TLS entry, waits meanwhile.
const LISTENER_POLL_REPORT: Duration = Duration::from_millis(500);

/// Allow one recovery window to record the loss, its original grace, and one
/// recovery window to release it. This also bounds lifecycles started before
/// the reset. Boot recovery owns any remaining work after the holder ends.
const RESET_LOSS_DRAIN_WINDOW: Duration = Duration::from_secs(SAME_SESSION_GRACE_SECONDS as u64)
    .saturating_add(crate::durability::ROOT_RECOVERY_WINDOW.saturating_mul(2));

fn poll_lifecycle(lifecycle: &mut Tracked<Lifecycle<'_>>) -> Poll<()> {
    lifecycle.poll_woken(|lifecycle, context| lifecycle.as_mut().poll(context))
}

/// Polls one connection and reports a poll that kept the shared listener task (NBDIAG-6).
fn timed_poll(
    connection: Pin<&mut (dyn Future<Output = Option<EndedConnection>> + '_)>,
    context: &mut std::task::Context<'_>,
) -> Poll<Option<EndedConnection>> {
    let started = std::time::Instant::now();
    let poll = connection.poll(context);
    let polled = started.elapsed();
    if polled >= LISTENER_POLL_REPORT {
        operator_event(&format!(
            "event=listener_connection_poll_slow ms={} ready={}",
            polled.as_millis(),
            poll.is_ready(),
        ));
    }
    poll
}

/// The closed-schema name of how a connection ended before or at admission (NBDIAG-6).
fn connection_end_kind(end: &connection::ConnectionEnd) -> &'static str {
    use connection::{AdmissionRefusal, ConnectionEnd};
    match end {
        ConnectionEnd::ProtocolViolation(_) => "protocol_violation",
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::ChannelSwitch(_)) => {
            "refused_channel_switch"
        }
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::PremiumRequired(_)) => "refused_premium",
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::Rejected) => "refused_rejected",
        ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::Unavailable | AdmissionRefusal::PostgresHolderUnavailable { .. },
        ) => "refused_unavailable",
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(_)) => "refused_classified",
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::Queued(_)) => "refused_queued",
        ConnectionEnd::AdmissionRefused(AdmissionRefusal::RecoveryCapabilityRequired) => {
            "refused_recovery_capability"
        }
        ConnectionEnd::ResumeUnavailable => "resume_unavailable",
        ConnectionEnd::AdmittedThenClosed(..) => "admitted_then_closed",
        ConnectionEnd::AdmittedThenDisconnected(_) => "admitted_then_disconnected",
        ConnectionEnd::AdmittedThenFrameReadFailed(..) => "admitted_then_frame_read_failed",
        ConnectionEnd::AdmittedThenControlLost(_) => "admitted_then_control_lost",
        ConnectionEnd::AdmittedThenLoggedOut(_) => "admitted_then_logged_out",
        ConnectionEnd::TransportFailed => "transport_failed",
    }
}

fn report_transport_close(
    end: &connection::ConnectionEnd,
    served: bool,
    elapsed: Duration,
    trace: Option<[u8; 16]>,
) {
    let mut line = oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Info,
        "gameplay_transport",
        "transport_close",
    )
    .field(
        "outcome",
        oteryn_error_codes::FieldValue::Token(connection_end_kind(end)),
    )
    .field(
        "served",
        oteryn_error_codes::FieldValue::Token(if served { "true" } else { "false" }),
    )
    .field(
        "ms",
        oteryn_error_codes::FieldValue::U64(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    let reason = match end {
        connection::ConnectionEnd::ProtocolViolation(error)
        | connection::ConnectionEnd::AdmittedThenClosed(_, error) => Some(*error),
        connection::ConnectionEnd::AdmissionRefused(refusal) => refusal.protocol_error(),
        _ => None,
    };
    if let Some(error) = reason {
        line = line.field(
            "reason_code",
            oteryn_error_codes::FieldValue::U64(u64::from(error.code())),
        );
    }
    let trace = trace.map(format_connection_trace);
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    if let connection::ConnectionEnd::AdmittedThenClosed(session, _)
    | connection::ConnectionEnd::AdmittedThenDisconnected(session)
    | connection::ConnectionEnd::AdmittedThenFrameReadFailed(session, _)
    | connection::ConnectionEnd::AdmittedThenControlLost(session)
    | connection::ConnectionEnd::AdmittedThenLoggedOut(session) = end
    {
        line = line.session_gen(session.continuity.connection_generation);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

#[allow(clippy::too_many_arguments)]
async fn serve_accepted<A, I, O>(
    stream: TcpStream,
    tls: &Arc<rustls::ServerConfig>,
    units: &Semaphore,
    (entry_deadline, handshake_deadline): (Duration, Duration),
    authority: &A,
    identifiers: &I,
    observer: &O,
    shutdown: &CancellationToken,
    drain: Option<&gameplay_drain::GameplayDrain>,
    past_admission: Rc<Cell<bool>>,
) -> Option<EndedConnection>
where
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
    O: ConnectionObserver,
{
    use connection::ConnectionEnd;
    let trace = crate::operator_files::uuid_v7().ok();
    // Entry work (unit wait, TLS, entry frame) is bounded by the deadline and
    // cancelled by shutdown; nothing authoritative has started yet.
    // NBDIAG-6: which entry step a failed or slow entry was waiting for.
    let entry_started = tokio::time::Instant::now();
    let entry_step = std::sync::atomic::AtomicU8::new(0);
    let handshake_expired = std::sync::atomic::AtomicBool::new(false);
    let mut socket = None;
    let entry = async {
        let unit = units.acquire().await.ok()?;
        entry_step.store(1, std::sync::atomic::Ordering::Relaxed);
        // From here the socket and its TLS session belong to a task on the workers. This future
        // reads and writes only the bounded memory between them.
        let (mut stream, task) = io_task::spawn(
            tcp_tls::accept_tls(stream, tls.clone()),
            trace.map(format_connection_trace),
        );
        socket = Some(task);
        // A silent peer must not keep the unit from others for the whole entry deadline.
        let Ok(accepted) = tokio::time::timeout(handshake_deadline, stream.opened()).await else {
            handshake_expired.store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        };
        accepted.ok()?;
        entry_step.store(2, std::sync::atomic::Ordering::Relaxed);
        // A peer may connect ahead and speak later. It waits without a unit until the entry
        // deadline; only a large frame takes one again, before its buffer is allocated.
        drop(unit);
        let length = tcp_tls::read_frame_length(&mut stream).await.ok()?;
        let (unit, frame) = if length.get() as usize > super::MAX_ENTRY_FRAME_WITHOUT_UNIT {
            let unit = units.acquire().await.ok()?;
            let body = tcp_tls::read_frame_body(&mut stream, length);
            let Ok(frame) = tokio::time::timeout(handshake_deadline, body).await else {
                handshake_expired.store(true, std::sync::atomic::Ordering::Relaxed);
                return None;
            };
            (Some(unit), frame.ok()?)
        } else {
            let frame = tcp_tls::read_frame_body(&mut stream, length).await.ok()?;
            // The answer to a cast observer or a World login probe is handshake work too.
            let answered_here =
                cast_observer::ingress(&frame) || super::world_login_info::ingress(&frame);
            let unit = match answered_here {
                true => Some(units.acquire().await.ok()?),
                false => None,
            };
            (unit, frame)
        };
        entry_step.store(3, std::sync::atomic::Ordering::Relaxed);
        Some((unit, stream, frame))
    };
    let entry = first(tokio::time::timeout(entry_deadline, entry), async {
        match drain {
            Some(drain) => {
                let _ = first(shutdown.cancelled(), drain.requested()).await;
            }
            None => shutdown.cancelled().await,
        }
    })
    .await;
    let entry_step = match entry_step.load(std::sync::atomic::Ordering::Relaxed) {
        0 => "unit",
        1 => "tls",
        2 => "frame",
        _ => "done",
    };
    let entry_ms = entry_started.elapsed().as_millis();
    let outcome = match &entry {
        None => "shutdown",
        Some(Err(_)) => "deadline",
        Some(Ok(None)) if handshake_expired.load(std::sync::atomic::Ordering::Relaxed) => {
            "deadline"
        }
        Some(Ok(None)) => "failed",
        Some(Ok(Some(_))) => "entered",
    };
    let Some(Ok(Some((unit, mut stream, frame)))) = entry else {
        operator_event_with_trace(
            &format!(
                "event=connection_entry_failed step={entry_step} outcome={outcome} ms={entry_ms}"
            ),
            trace,
        );
        if let Some(socket) = socket {
            socket.closed().await;
        }
        observer.ended(ConnectionEnd::TransportFailed);
        return None;
    };
    if entry_ms >= LISTENER_POLL_REPORT.as_millis() {
        operator_event_with_trace(&format!("event=connection_entry_slow ms={entry_ms}"), trace);
    }
    if super::world_login_info::route(&mut stream, &frame, authority).await {
        let in_time = shutdown_tls(&mut stream).await;
        end_socket(stream, socket, in_time).await;
        return None;
    }
    // The owning authority's decision is never cancelled midway.
    if cast_observer::ingress(&frame) {
        if let Some(node) = authority.cast_node() {
            stream.flush_when_queued();
            let _ = cast_observer::serve(stream, &frame, node, shutdown, unit).await;
        } else {
            drop(stream);
        }
        if let Some(socket) = socket {
            socket.closed().await;
        }
        observer.ended(ConnectionEnd::AdmissionRefused(
            connection::AdmissionRefusal::Unavailable,
        ));
        return None;
    }
    // A login that waits in the admission must not keep others from their handshake: only a
    // large frame still holds a unit. The pre-admission connections and the evidence queue
    // bound the others from here.
    let admit_started = tokio::time::Instant::now();
    use connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
    let join_deadline = admit_started + crate::durability::ROOT_RECOVERY_WINDOW;
    // Keep the admission and serving state out of the listener's recovery scope.
    let join = Box::pin(async {
        let admitted = match trace {
            Some(trace) => {
                connection::with_connection_trace(
                    trace,
                    connection::admit_frame_by(
                        &mut stream,
                        &frame,
                        authority,
                        identifiers,
                        join_deadline,
                    ),
                )
                .await
            }
            None => {
                connection::admit_frame_by(
                    &mut stream,
                    &frame,
                    authority,
                    identifiers,
                    join_deadline,
                )
                .await
            }
        };
        drop(unit);
        past_admission.set(admitted.is_ok());
        match &admitted {
            Err(
                end @ ConnectionEnd::AdmissionRefused(
                    connection::AdmissionRefusal::PostgresHolderUnavailable { waited },
                ),
            ) => operator_event_with_trace(
                &format!(
                    "event=connection_admit_failed end={} resource=postgres_holder wait_ms={} ms={}",
                    connection_end_kind(end),
                    waited.as_millis(),
                    admit_started.elapsed().as_millis(),
                ),
                trace,
            ),
            Err(end) => operator_event_with_trace(
                &format!(
                    "event=connection_admit_failed end={} ms={}",
                    connection_end_kind(end),
                    admit_started.elapsed().as_millis(),
                ),
                trace,
            ),
            Ok(_) => operator_event_with_trace(
                &format!(
                    "event=connection_admitted ms={}",
                    admit_started.elapsed().as_millis()
                ),
                trace,
            ),
        }
        let (end, served) = match admitted {
            // A durably admitted or resumed session whose acceptance could not be delivered
            // still has a controller that is gone: it enters the loss lifecycle, never limbo.
            Err(end @ ConnectionEnd::AdmittedThenDisconnected(_)) => (end, true),
            Err(end) => (end, false),
            Ok(admitted) => match first(
                async {
                    // Admission bounded its own waits. Preparing the held session is the next
                    // step and gets its own window, as a House exit does: a slow but successful
                    // admission must not leave it none for its first busy holder.
                    let bootstrap_deadline =
                        tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
                    let serving = Box::pin(connection::serve_admitted_by(
                        &mut stream,
                        admitted,
                        authority,
                        IDLE_LIVENESS,
                        Some(bootstrap_deadline),
                    ));
                    match trace {
                        Some(trace)
                            if admitted
                                .continuity
                                .selected_capabilities
                                .contains(CAPABILITY_CONNECTION_TRACE_V1) =>
                        {
                            connection::with_selected_connection_trace(trace, serving).await
                        }
                        Some(trace) => connection::with_connection_trace(trace, serving).await,
                        None => serving.await,
                    }
                },
                async {
                    match drain {
                        Some(drain) => {
                            let _ = first(shutdown.cancelled(), drain.requested()).await;
                        }
                        None => shutdown.cancelled().await,
                    }
                },
            )
            .await
            {
                Some(
                    end @ ConnectionEnd::AdmittedThenClosed(
                        session,
                        FoundationProtocolError::SessionJoinUnavailable,
                    ),
                ) if connection::take_fresh_acceptance().is_some() => {
                    if Box::pin(authority.release_unaccepted_join(session)).await
                        == GraceExpiryResult::Released
                    {
                        connection::join_recovery::clear_join();
                        (end, false)
                    } else {
                        (end, true)
                    }
                }
                Some(end) => (end, true),
                // A shutdown drain is not evidence of lost playable control.
                None => (
                    ConnectionEnd::AdmittedThenDisconnected(
                        authority.current_activity_connection(admitted),
                    ),
                    drain.and_then(|d| d.reset()).is_some(),
                ),
            },
        };
        let failure = CONNECTION_FAILURE.with(|failure| std::mem::take(&mut *failure.borrow_mut()));
        JOIN_RECOVERY.with(|join| (end, served, join.take_pending(), join.published(), failure))
    });
    let (end, served, pending_join, published, failure) = CONNECTION_FAILURE
        .scope(
            RefCell::default(),
            JOIN_RECOVERY.scope(
                JoinRecovery::by(join_deadline),
                connection::FRESH_CHANNEL_ACCEPTANCE.scope(RefCell::default(), join),
            ),
        )
        .await;
    let ConnectionFailure {
        cause: failure,
        publication,
        ..
    } = failure;
    let definite_failure = failure.is_some();
    // An unserved disconnect here is a listener shutdown without a retiring reset.
    let in_time = if matches!(
        (&end, served),
        (
            ConnectionEnd::AdmittedThenLoggedOut(_)
                | ConnectionEnd::AdmissionRefused(_)
                | ConnectionEnd::ResumeUnavailable,
            _
        ) | (ConnectionEnd::AdmittedThenDisconnected(_), false)
    ) {
        shutdown_tls(&mut stream).await
    } else {
        true
    };
    end_socket(stream, socket, in_time).await;
    report_transport_close(&end, served, admit_started.elapsed(), trace);
    if published && let Some(failure) = failure {
        operator_event_with_trace(
            &format!(
                "event=transport_frame_failure stage={} kind={:?}",
                failure.stage, failure.kind
            ),
            trace,
        );
    }
    if let ConnectionEnd::AdmittedThenClosed(session, _)
    | ConnectionEnd::AdmittedThenDisconnected(session)
    | ConnectionEnd::AdmittedThenFrameReadFailed(session, _)
    | ConnectionEnd::AdmittedThenControlLost(session)
    | ConnectionEnd::AdmittedThenLoggedOut(session) = &end
    {
        authority.cast_end(*session).await;
    }
    // A definite failure establishes loss as soon as the transport ends. An
    // open, silent transport still has to reach the existing missed-probe limit.
    let lost = match (&end, served) {
        (ConnectionEnd::AdmittedThenControlLost(session), true) => Some((*session, Duration::ZERO)),
        (
            ConnectionEnd::AdmittedThenDisconnected(session)
            | ConnectionEnd::AdmittedThenFrameReadFailed(session, _)
            | ConnectionEnd::AdmittedThenClosed(session, _),
            true,
        ) => Some((
            *session,
            if published && !definite_failure {
                IDLE_LIVENESS
                    .interval
                    .saturating_mul(IDLE_LIVENESS.missed_limit)
            } else {
                Duration::ZERO
            },
        )),
        _ => pending_join
            .as_ref()
            .map(|pending| (pending.source, Duration::ZERO)),
    };
    // This physical socket has no subsequent loss/grace owner. Keep its
    // root through the whole serve future (including shutdown), then drop
    // only local aliases after the listener has selected the final result.
    if lost.is_none()
        && let ConnectionEnd::AdmittedThenClosed(session, _)
        | ConnectionEnd::AdmittedThenDisconnected(session)
        | ConnectionEnd::AdmittedThenFrameReadFailed(session, _)
        | ConnectionEnd::AdmittedThenControlLost(session)
        | ConnectionEnd::AdmittedThenLoggedOut(session) = end
    {
        authority.finish_activity_connection_lineage(session);
    }
    observer.ended(end);
    lost.map(|(session, wait)| {
        let reset = drain.and_then(|drain| drain.reset());
        EndedConnection {
            lost: LostControl {
                pending_join,
                session,
                wait: if reset.is_some() {
                    Duration::ZERO
                } else {
                    wait
                },
                reset,
            },
            publication,
        }
    })
}

/// An ended admitted connection whose control is lost after `wait` without restored control.
pub(super) struct LostControl {
    pub(super) pending_join: Option<Box<connection::join_recovery::UnpublishedJoin>>,
    pub(super) session: AdmittedSession,
    pub(super) wait: Duration,
    pub(super) reset: Option<crate::durability::world_reset::RetiringWorldReset>,
}

#[cfg(test)]
pub(super) async fn control_loss_lifecycle<A: FreshAdmissionAuthority>(
    authority: &A,
    lost: LostControl,
    shutdown: &CancellationToken,
) {
    run_control_loss_lifecycle(authority, lost, shutdown, None).await;
}

/// Durable loss, then grace-expiry release, of one ended admitted connection.
/// Shutdown cancels it; a durable decision already in flight stays atomic.
async fn run_control_loss_lifecycle<A: FreshAdmissionAuthority>(
    authority: &A,
    lost: LostControl,
    shutdown: &CancellationToken,
    mut publication: Option<LossPublication>,
) {
    #[cfg(test)]
    reconnect_checkpoint(ReconnectCheckpoint::LossLifecycle).await;
    let mut deadline =
        tokio::time::Instant::now() + lost.wait + crate::durability::ROOT_RECOVERY_WINDOW;
    // Cancellation may fall between durable handoff and barrier publication.
    // Resolve retained owner work before losing control of an exact successor.
    let mut lost = lost;
    let settle = async {
        let mut backoff = RECONCILE_BACKOFF;
        loop {
            let settled = connection::join_stage(
                Some(deadline),
                Box::pin(async {
                    let session = match lost.pending_join.as_deref_mut() {
                        Some(pending) => {
                            authority
                                .settle_unpublished_join(pending, lost.session)
                                .await?
                        }
                        None => lost.session,
                    };
                    if lost.pending_join.is_some() && session.runtime_actor.is_none() {
                        return Ok(None);
                    }
                    authority
                        .settle_activity_connection(session)
                        .await
                        .map(Some)
                }),
            )
            .await
            .unwrap_or(Err(()));
            match settled {
                Ok(session) => break session,
                Err(()) => {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        if lost.reset.is_some() || lost.pending_join.is_none() {
                            break None;
                        }
                        // An unpublished join still owns the possibly committed session.
                        // Keep its recovery record through a missed holder window, as the
                        // ordinary loss loop does for an unknown durable decision.
                        deadline = now + crate::durability::ROOT_RECOVERY_WINDOW;
                    }
                    tokio::time::sleep_until((now + backoff).min(deadline)).await;
                    backoff = backoff.saturating_mul(2).min(EXPIRY_MAX_BACKOFF);
                }
            }
        }
    };
    let Some(Some(session)) = first(settle, shutdown.cancelled()).await else {
        return;
    };
    if publication
        .as_ref()
        .is_some_and(|publication| publication.0.key != loss_key(session))
    {
        publication = LossPublication::begin(loss_key(session));
    }
    let lost = LostControl { session, ..lost };
    let scoped =
        match super::within_operation(deadline, authority.resolve_native_scope(lost.session)).await
        {
            Ok(Ok(value)) => value,
            Ok(Err(())) | Err(_) => return,
        };
    let authority = scoped.as_ref().unwrap_or(authority);
    // The full loss and grace futures include spell and item reconciliation.
    // Keep their state off the listener stack through timeout and shutdown polling.
    let lifecycle = Box::pin(async {
        let mut wait = lost.wait;
        // A planned loss has one recovery window. Ordinary disconnects retain
        // the exact transport for later attempts while the listener is serving.
        let mut deadline = deadline;
        let mut backoff = RECONCILE_BACKOFF;
        let mut previous_result = None;
        loop {
            let result = super::within_operation(
                deadline,
                Box::pin(authority.lose_control(lost.session, wait, lost.reset.as_ref())),
            )
            .await
            .unwrap_or(ControlLossResult::Unknown);
            if previous_result != Some(result) {
                operator_event(match result {
                    ControlLossResult::Recorded => "event=control_loss_result kind=recorded",
                    ControlLossResult::ResumedHistory => {
                        "event=control_loss_result kind=resumed_history"
                    }
                    ControlLossResult::Terminal => "event=control_loss_result kind=terminal",
                    ControlLossResult::Unknown => "event=control_loss_result kind=unknown",
                    ControlLossResult::NotApplicable => {
                        "event=control_loss_result kind=not_applicable"
                    }
                    ControlLossResult::Refused => "event=control_loss_result kind=refused",
                });
                previous_result = Some(result);
            }
            if result != ControlLossResult::Unknown {
                drop(publication.take());
            }
            match result {
                ControlLossResult::Recorded => {
                    // KILL-REWARD-COMP-1 §1.3: an unknown expiry keeps its fence, kill mark and
                    // parked kills, and runs again behind the backoff, unbounded in count.
                    while Box::pin(authority.expire_control_loss(lost.session)).await
                        == GraceExpiryResult::Unknown
                    {
                        tokio::time::sleep(backoff).await;
                        backoff = backoff.saturating_mul(2).min(EXPIRY_MAX_BACKOFF);
                    }
                    authority.finish_activity_connection_lineage(lost.session);
                    break;
                }
                ControlLossResult::ResumedHistory => {
                    if Box::pin(authority.release_abandoned(lost.session)).await
                        != GraceExpiryResult::Unknown
                    {
                        authority.finish_activity_connection_lineage(lost.session);
                    }
                    break;
                }
                // LOGOUT-WIRE-1 (§1.6): a release committed without its acknowledgement retires
                // the actor; an unreadable row keeps the fence and runs again behind the backoff.
                ControlLossResult::Terminal => {
                    loop {
                        match super::within_operation(
                            deadline,
                            Box::pin(authority.reconcile_terminal(lost.session)),
                        )
                        .await
                        {
                            Ok(GraceExpiryResult::Unknown)
                                if tokio::time::Instant::now() < deadline =>
                            {
                                tokio::time::sleep_until(
                                    (tokio::time::Instant::now() + backoff).min(deadline),
                                )
                                .await;
                                backoff = backoff.saturating_mul(2).min(EXPIRY_MAX_BACKOFF);
                            }
                            Ok(GraceExpiryResult::Unknown) | Err(_) => break,
                            Ok(_) => {
                                authority.finish_activity_connection_lineage(lost.session);
                                break;
                            }
                        }
                    }
                    break;
                }
                ControlLossResult::Unknown => {
                    let retry_at = tokio::time::Instant::now() + backoff;
                    if lost.reset.is_some() && retry_at >= deadline {
                        // The retiring holder's durable session is left for boot recovery.
                        break;
                    }
                    tokio::time::sleep_until(retry_at).await;
                    backoff = backoff.saturating_mul(2).min(EXPIRY_MAX_BACKOFF);
                    wait = Duration::ZERO;
                    if lost.reset.is_none() {
                        deadline =
                            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
                    }
                }
                ControlLossResult::NotApplicable => {
                    authority.finish_activity_connection_lineage(lost.session);
                    break;
                }
                ControlLossResult::Refused => {
                    // This definite refusal also ends the listener's callback;
                    // only Unknown retains a retry. Current control and native
                    // attempts stay owned independently of these local aliases.
                    authority.finish_activity_connection_lineage(lost.session);
                    break;
                }
            }
        }
    });
    let _ = first(lifecycle, shutdown.cancelled()).await;
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod logging_tests {
    use super::*;

    #[test]
    fn admission_refusal_and_transport_close_emit_registered_events() {
        let lines = oteryn_error_codes::capture(|| {
            connection::report_admission_refusal(connection::AdmissionRefusal::Unavailable);
            report_transport_close(
                &connection::ConnectionEnd::TransportFailed,
                false,
                Duration::from_millis(7),
                None,
            );
        });
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("level=warn module=admission event=admission_refused"));
        assert!(lines[0].contains("kind=unavailable"));
        assert!(lines[1].contains(
            "level=info module=gameplay_transport event=transport_close \
                 outcome=transport_failed served=false ms=7"
        ));
    }

    #[test]
    fn classified_close_diagnostics_retain_reason_codes() {
        let error = FoundationProtocolError::MalformedEnvelope;
        let lines = oteryn_error_codes::capture(|| {
            connection::report_admission_refusal(connection::AdmissionRefusal::Classified(error));
            report_transport_close(
                &connection::ConnectionEnd::ProtocolViolation(error),
                false,
                Duration::ZERO,
                None,
            );
        });
        let reason = format!("reason_code={}", error.code());
        assert!(lines.iter().all(|line| line.contains(&reason)));
    }

    #[test]
    fn monitored_operator_diagnostic_is_a_structured_event() {
        let trace = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
        let lines = oteryn_error_codes::capture(|| {
            operator_event_with_trace(
                "event=serve_end reason=control_lost server_sequence=23",
                Some(trace),
            );
        });
        assert!(lines[0].contains("event=serve_end"));
        assert!(lines[0].contains("reason=control_lost server_sequence=23"));
        assert!(lines[0].contains("trace=01020304-0506-7008-800a-0b0c0d0e0f10"));
        assert!(!lines[0].contains("event=transport_diagnostic"));
    }
}
