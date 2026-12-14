//! House podium wake arbitration through the real serve loop and its queue.
use super::{
    TestResult,
    fixture::{debug, id},
};
use crate::durability::{
    HolderBusy, ROOT_RECOVERY_WINDOW, holder_deadline, item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::{
    ChannelId, ConnectionGeneration, ExactActorRef, GameSessionId, MessageType, RuntimeScopeRefV1,
    ScopeOwnershipGeneration, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, HOLDER_RETRY_FLOOR, SessionContinuity,
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, LogoutReply, StepOutcome,
    },
    house_podium::{Approach, Request as PodiumRequest},
    park_command,
    session_ingress::SessionCommands,
    tcp_tls::{FrameReader, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue,
    CommandStatus::{self, Accepted, DuplicateReplay, Rejected},
    decode_command_result, encode_client_command, house_podium as wire,
    logout::{CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult},
    weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
    world_spatial::{ActorPosition, StepDirection, StepDisposition, WorldSpatialObservation},
    zones_nologout::{CAPABILITY_ZONES_NOLOGOUT_V1, ServerNotification},
};
use std::{
    cell::{Cell, RefCell},
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Waker},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::Notify,
    time::Instant,
};

const PACE: Duration = Duration::from_millis(450);
const FINAL_DELAY: Duration = Duration::from_millis(400);
const PAST_WAKE: Duration = Duration::from_millis(1);
const QUERY: u32 = wire::COMMAND_QUERY;
const PROJECTION: u32 = wire::COMMAND_PROJECTION;
const UNSELECTED: u32 = COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tie {
    First,
    Holder,
    Final,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    Eof,
    Reset,
    Partial,
    Frame,
    Pending,
    DrainEof,
    DrainDeadline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Movement {
    Move,
    WaitOnce,
    BusyOnce,
    Expire,
    Refuse,
}

#[derive(Clone, Copy, Debug)]
enum Target {
    Ready,
    Walk,
    NoPath,
    Unavailable,
}

impl Target {
    fn approach(self, directions: &[StepDirection]) -> Approach {
        match self {
            Self::Ready => Approach::Ready,
            Self::Walk => Approach::Walk(directions.into()),
            Self::NoPath => Approach::NoPath,
            Self::Unavailable => Approach::Unavailable,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Trace {
    Approach(Instant),
    Projection,
    Attempt(StepDirection, Instant, Instant),
    Wait(Instant),
    Service,
    TailBytes(usize),
    Terminal,
    Reply(u64, CommandStatus),
}

struct Owner {
    commands: SessionCommands,
    log: RefCell<Vec<Trace>>,
    first: Target,
    final_target: Target,
    directions: Vec<StepDirection>,
    pace: Duration,
    movement: Movement,
    tie: Option<Tie>,
    arm_counts: Cell<Option<(usize, usize)>>,
    scan_admissions: Cell<usize>,
    initial_wake: Cell<bool>,
    next_wake: Cell<Option<Duration>>,
    clock_needs_poll: Cell<bool>,
    held_admissions: Cell<usize>,
    approaches: Cell<usize>,
    attempts: Cell<usize>,
    partial_at_attempt: Cell<usize>,
    scripted_bytes: Cell<usize>,
    projection: Cell<bool>,
    prefetch_done: Notify,
    drain_retry_ready: Cell<bool>,
    drain_retry_seen: Cell<bool>,
    drain_deadline_after_retry: Cell<bool>,
}

impl Owner {
    fn new() -> Self {
        Self {
            commands: SessionCommands::default(),
            log: RefCell::new(Vec::new()),
            first: Target::Walk,
            final_target: Target::Ready,
            directions: vec![StepDirection::East, StepDirection::South],
            pace: PACE,
            movement: Movement::Move,
            tie: None,
            arm_counts: Cell::new(None),
            scan_admissions: Cell::new(FrameReader::podium_held_counts().0),
            initial_wake: Cell::new(false),
            next_wake: Cell::new(None),
            clock_needs_poll: Cell::new(false),
            held_admissions: Cell::new(FrameReader::podium_held_counts().0),
            approaches: Cell::new(0),
            attempts: Cell::new(0),
            partial_at_attempt: Cell::new(0),
            scripted_bytes: Cell::new(0),
            projection: Cell::new(false),
            prefetch_done: Notify::new(),
            drain_retry_ready: Cell::new(false),
            drain_retry_seen: Cell::new(false),
            drain_deadline_after_retry: Cell::new(false),
        }
    }

    fn for_tie(tie: Tie) -> Self {
        let mut owner = Self {
            tie: Some(tie),
            ..Self::new()
        };
        match tie {
            Tie::First => {}
            Tie::Holder => owner.movement = Movement::BusyOnce,
            Tie::Final => owner.directions.truncate(1),
        }
        owner
    }

    fn record(&self, event: Trace) {
        self.log.borrow_mut().push(event);
    }

    fn replies(&self) -> Vec<(u64, CommandStatus)> {
        self.log
            .borrow()
            .iter()
            .filter_map(|event| match *event {
                Trace::Reply(id, status) => Some((id, status)),
                _ => None,
            })
            .collect()
    }

    fn assert_decline(&self) {
        let before = self.arm_counts.get();
        assert!(
            before.is_some_and(|(_, before)| FrameReader::podium_held_counts().1 > before),
            "DueInput must decline a held retry with capacity at the targeted wake. Before {before:?}, after {:?}, trace {:?}",
            FrameReader::podium_held_counts(),
            self.log.borrow()
        );
    }
}

fn advance_clock(duration: Duration) {
    // Drive the paused clock at the fixture's boundary without yielding ingress.
    let now = Instant::now();
    let mut advance = std::pin::pin!(tokio::time::advance(duration));
    let _ = advance
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    assert_eq!(now.elapsed(), duration);
}

impl FreshAdmissionAuthority for Owner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn logout(&self, _: AdmittedSession) -> LogoutReply {
        self.prefetch_done.notified().await;
        LogoutReply::Result(LogoutResult::Busy)
    }

    fn take_server_notice(&self, _: AdmittedSession) -> Option<ServerNotification> {
        if self.initial_wake.replace(false) {
            advance_clock(PAST_WAKE);
            self.clock_needs_poll.set(true);
            if self.tie == Some(Tie::First) {
                self.arm_counts.set(Some(FrameReader::podium_held_counts()));
            }
        }
        if let Some(jump) = self.next_wake.take() {
            advance_clock(jump);
            if matches!(self.tie, Some(Tie::Holder | Tie::Final)) {
                self.clock_needs_poll.set(true);
                let counts = FrameReader::podium_held_counts();
                self.scan_admissions.set(counts.0);
                self.arm_counts.set(Some(counts));
            }
        }
        None
    }

    async fn command_controller_current(&self, _: AdmittedSession) -> bool {
        if self.clock_needs_poll.replace(false) {
            // A synchronous clock jump takes effect in the timer wheel when
            // the runtime next polls it. Yield on the first retry's ingress.
            tokio::task::yield_now().await;
        }
        if self.tie.is_some() {
            let (admitted, _) = FrameReader::podium_held_counts();
            if admitted != self.held_admissions.replace(admitted)
                && admitted == self.scan_admissions.get() + 1
            {
                // The retry already entered ingress. Overshoot the 50 ms grace
                // so a second held retry spends the sole boundary allowance.
                advance_clock(Duration::from_millis(75));
            }
        }
        if self.drain_retry_ready.replace(false) {
            self.drain_retry_seen.set(true);
            if self.drain_deadline_after_retry.get() {
                advance_clock(COMMAND_HOLDER_WINDOW + PAST_WAKE);
            }
        }
        true
    }

    async fn retry_house_login_awards(&self, _: AdmittedSession) {
        self.record(Trace::Service);
    }

    async fn begin_actor_step(&self, _: ExactActorRef, _: &Arc<()>) -> Option<Instant> {
        if self.movement == Movement::WaitOnce
            && !self
                .log
                .borrow()
                .iter()
                .any(|e| matches!(e, Trace::Wait(_)))
        {
            let due = Instant::now() + self.pace;
            self.record(Trace::Wait(due));
            Some(due)
        } else {
            None
        }
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        let attempt = self.attempts.get() + 1;
        self.attempts.set(attempt);
        if attempt == 1 {
            self.partial_at_attempt.set(self.scripted_bytes.get());
        }
        self.record(Trace::Attempt(
            direction,
            Instant::now(),
            holder_deadline().unwrap_or_else(Instant::now),
        ));
        if attempt == 1 && matches!(self.movement, Movement::BusyOnce | Movement::Expire) {
            if self.tie == Some(Tie::Holder) {
                self.next_wake.set(Some(HOLDER_RETRY_FLOOR + PAST_WAKE));
            } else if self.movement == Movement::Expire {
                self.next_wake.set(Some(ROOT_RECOVERY_WINDOW + PAST_WAKE));
            }
            park_command(HolderBusy::for_test());
            return (StepOutcome::rejected(), None);
        }
        if self.movement == Movement::Refuse {
            return (StepOutcome::rejected(), None);
        }
        (
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: Some(WorldSpatialObservation {
                    content_generation: [1; 32],
                    actor_position: ActorPosition {
                        x: 100 + i32::try_from(attempt).unwrap_or(0),
                        y: 100,
                        floor: 7,
                    },
                }),
            },
            Some(self.pace),
        )
    }

    async fn record_actor_step_deadline(
        &self,
        _: ExactActorRef,
        _: &Arc<()>,
        due: Option<Instant>,
    ) {
        if self.tie == Some(Tie::Final)
            && self.attempts.get() == 1
            && let Some(due) = due
        {
            self.next_wake
                .set(Some(due - Instant::now() + FINAL_DELAY + PAST_WAKE));
        }
    }

    async fn house_podium_approach(&self, _: AdmittedSession, _: [u8; 16]) -> Approach {
        self.record(Trace::Approach(Instant::now()));
        let approaches = self.approaches.get();
        self.approaches.set(approaches + 1);
        if approaches == 0 {
            self.initial_wake.set(self.tie.is_some());
            self.first.approach(&self.directions)
        } else {
            self.final_target.approach(&self.directions)
        }
    }

    async fn house_podium(
        &self,
        _: AdmittedSession,
        request: PodiumRequest,
        _: crate::durability::command_replay::ReceiptKey<'_>,
    ) -> Option<Vec<u8>> {
        if matches!(
            request,
            PodiumRequest::Query(_) | PodiumRequest::Projection(_)
        ) {
            self.projection.set(true);
            self.record(Trace::Projection);
        }
        wire::Projection::encode(None)
    }
}

struct Stream<'a> {
    owner: &'a Owner,
    prefix: io::Cursor<Vec<u8>>,
    suffix: io::Cursor<Vec<u8>>,
    tail: Tail,
    after_projection: bool,
    after_service: bool,
    stop_after: Option<u64>,
    fail_reply: Option<u64>,
    fail_step_effects: bool,
    snapshot_ready: bool,
    start_log: usize,
    terminal: bool,
    prefetch_notified: bool,
    script_started: bool,
}

impl AsyncRead for Stream<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.snapshot_ready {
            return Poll::Pending;
        }
        if self.prefix.position() < self.prefix.get_ref().len() as u64 {
            return Pin::new(&mut self.prefix).poll_read(cx, buf);
        }
        if !self.prefetch_notified {
            self.prefetch_notified = true;
            self.owner.prefetch_done.notify_one();
        }
        if self.stop_after.is_some_and(|id| {
            self.owner.log.borrow()[self.start_log..]
                .iter()
                .any(|event| matches!(event, Trace::Reply(ordinal, _) if *ordinal == id))
        }) {
            return self.terminal(false);
        }
        if self.after_projection && !self.owner.projection.get() {
            return Poll::Pending;
        }
        if self.after_service && !self.owner.log.borrow().contains(&Trace::Service) {
            return Poll::Pending;
        }
        if self.owner.tie.is_some() && self.tail != Tail::Pending && !self.script_started {
            let counts = FrameReader::podium_held_counts();
            let Some((admitted, declined)) = self.owner.arm_counts.get() else {
                return Poll::Pending;
            };
            if counts.1 == declined {
                return Poll::Pending;
            }
            self.owner.assert_decline();
            assert_eq!(
                counts.0,
                admitted + 2,
                "the grace and boundary retries must both enter ingress"
            );
            self.script_started = true;
        }

        let left = self.suffix.get_ref().len() - self.suffix.position() as usize;
        if left > 0 {
            let count = if self.tail == Tail::Partial && self.owner.attempts.get() == 0 {
                2_usize
                    .saturating_sub(self.suffix.position() as usize)
                    .min(buf.remaining())
            } else {
                left.min(buf.remaining())
            };
            if count == 0 {
                return Poll::Pending;
            }
            let range = self.suffix.position() as usize..self.suffix.position() as usize + count;
            buf.put_slice(&self.suffix.get_ref()[range.clone()]);
            self.suffix.set_position(range.end as u64);
            self.owner.scripted_bytes.set(range.end);
            self.owner.record(Trace::TailBytes(count));
            if count == left && self.after_projection {
                self.owner.drain_retry_ready.set(true);
                self.owner
                    .drain_deadline_after_retry
                    .set(self.tail == Tail::DrainDeadline);
            }
            return Poll::Ready(Ok(()));
        }
        match self.tail {
            Tail::Eof | Tail::Frame | Tail::DrainEof => self.terminal(false),
            Tail::Reset => self.terminal(true),
            Tail::Partial | Tail::Pending | Tail::DrainDeadline => Poll::Pending,
        }
    }
}

impl Stream<'_> {
    fn terminal(&mut self, reset: bool) -> Poll<io::Result<()>> {
        if !self.terminal {
            self.terminal = true;
            self.owner.record(Trace::Terminal);
        }
        Poll::Ready(if reset {
            Err(io::ErrorKind::ConnectionReset.into())
        } else {
            Ok(())
        })
    }
}

impl AsyncWrite for Stream<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Ok(frame) = decode_wire_envelope(bytes) {
            match frame.message_type() {
                MessageType::SnapshotCommit => self.snapshot_ready = true,
                MessageType::StateDelta if self.fail_step_effects && self.owner.attempts.get() > 0 => {
                    self.fail_step_effects = false;
                    return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
                }
                MessageType::CommandResult => {
                    let Ok(result) = decode_command_result(frame.payload()) else {
                        return Poll::Ready(Err(io::ErrorKind::InvalidData.into()));
                    };
                    self.owner
                        .record(Trace::Reply(result.command_id, result.status));
                    if self.fail_reply == Some(result.command_id) {
                        return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
                    }
                }
                MessageType::ProtocolError => {
                    return Poll::Ready(Err(io::ErrorKind::InvalidData.into()));
                }
                _ => {}
            }
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn admitted() -> TestResult<AdmittedSession> {
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel_id = ChannelId::decode(&id(43)).map_err(debug)?;
    let game_session_id = GameSessionId::decode(&id(44)).map_err(debug)?;
    let capabilities = [
        wire::CAPABILITY_HOUSE_PODIUM_V1,
        CAPABILITY_LOGOUT_V1,
        CAPABILITY_ZONES_NOLOGOUT_V1,
    ];
    let offers = capabilities.map(|id| OfferedCapability { id, requires: &[] });
    Ok(AdmittedSession {
        game_session_id,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        item_fence: Some(CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
            game_session_id,
            connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
            character_lease_generation: 1,
            runtime_scope: RuntimeScopeRefV1::instance(world_id, id(45)).map_err(debug)?,
            scope_ownership_generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        }),
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(&offers, &capabilities)
                .ok_or("test capabilities")?,
            ..SessionContinuity::FRESH
        },
    })
}

fn next_generation(mut admitted: AdmittedSession) -> TestResult<AdmittedSession> {
    admitted.continuity.connection_generation = 2;
    admitted
        .item_fence
        .as_mut()
        .ok_or("House fence")?
        .connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
    Ok(admitted)
}

async fn frames(generation: u64, commands: &[(u64, u32)]) -> TestResult<Vec<u8>> {
    let mut bytes = Vec::new();
    for &(ordinal, command_type) in commands {
        let item = id(71);
        let payload = if matches!(command_type, QUERY | PROJECTION) {
            item.as_slice()
        } else {
            &[]
        };
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: ordinal,
                command_type,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut bytes, &frame).await?;
    }
    Ok(bytes)
}

impl<'a> Stream<'a> {
    async fn new(
        owner: &'a Owner,
        admitted: AdmittedSession,
        commands: &[(u64, u32)],
    ) -> TestResult<Self> {
        Ok(Self {
            owner,
            prefix: io::Cursor::new(
                frames(admitted.continuity.connection_generation, commands).await?,
            ),
            suffix: io::Cursor::new(Vec::new()),
            tail: Tail::Pending,
            after_projection: false,
            after_service: false,
            stop_after: None,
            fail_reply: None,
            fail_step_effects: false,
            snapshot_ready: false,
            start_log: owner.log.borrow().len(),
            terminal: false,
            prefetch_notified: false,
            script_started: false,
        })
    }

    async fn serve(&mut self, admitted: AdmittedSession) -> TestResult<AdmittedSession> {
        let owner = self.owner;
        let end = tokio::time::timeout(
            Duration::from_secs(20),
            crate::gameplay_transport::connection::serve_admitted(
                self,
                admitted,
                owner,
                IDLE_LIVENESS,
            ),
        )
        .await
        .map_err(|error| {
            format!(
                "House serve timed out: {error}; trace {:?}",
                owner.log.borrow()
            )
        })?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!(
                "unexpected House end: {end:?}; trace {:?}",
                owner.log.borrow()
            )
            .into());
        };
        Ok(ended)
    }
}

async fn retry_tie(owner: &Owner, tail: Tail) -> TestResult<AdmittedSession> {
    // While busy logout owns the connection, the query and all copies are
    // still future ordinals. The reader notifies logout only after prefetch.
    let mut commands = vec![(1, COMMAND_TYPE_LOGOUT_INTENT)];
    commands.extend(std::iter::repeat_n((2, QUERY), 9));
    let admitted = admitted()?;
    let mut stream = Stream::new(owner, admitted, &commands).await?;
    stream.tail = tail;
    if matches!(tail, Tail::Partial | Tail::Frame) {
        stream.suffix = io::Cursor::new(frames(1, &[(3, PROJECTION)]).await?);
        if tail == Tail::Partial {
            stream.stop_after = Some(3);
        }
    } else if tail == Tail::Pending {
        stream.stop_after = Some(2);
    }
    let ended = stream.serve(admitted).await?;
    owner.assert_decline();
    if tail != Tail::Pending {
        assert!(
            stream.script_started,
            "the scripted socket outcome must be exposed"
        );
    }
    Ok(ended)
}

async fn single_query(owner: &Owner) -> TestResult<AdmittedSession> {
    let admitted = admitted()?;
    let mut stream = Stream::new(owner, admitted, &[(1, QUERY)]).await?;
    stream.stop_after = Some(1);
    stream.serve(admitted).await
}

fn run<F: Future<Output = TestResult> + 'static>(case: fn() -> F) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            super::fixture::run(async |configured| {
                use sqlx::Connection;
                let mut pg = sqlx::PgConnection::connect(&configured).await?;
                let connected: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&mut pg).await?;
                assert_eq!(connected, 1);
                pg.close().await?;
                tokio::time::pause();
                tokio::time::advance(PAST_WAKE * 4).await;
                eprintln!("POSTGRES_PODIUM_EOF_ROUTE_READY");
                case().await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "House podium EOF test thread panicked")??;
    Ok(())
}

#[test]
fn failed_podium_step_publication_terminalizes_query_before_teardown() -> TestResult {
    run(|| async {
        let owner = Owner::new();
        let admitted = admitted()?;
        let mut stream = Stream::new(&owner, admitted, &[(1, QUERY)]).await?;
        stream.fail_step_effects = true;
        let ended = stream.serve(admitted).await?;
        assert!(!stream.fail_step_effects, "the first STEP must reach effect publication");
        assert_eq!(owner.attempts.get(), 1);
        assert!(owner.replies().is_empty(), "the broken transport cannot receive the retained result");
        assert!(owner.commands.resumable(&ended), "the QUERY refusal is already sequenced");
        let resumed = next_generation(ended)?;
        let mut replacement = Stream::new(&owner, resumed, &[(1, QUERY)]).await?;
        replacement.stop_after = Some(1);
        replacement.serve(resumed).await?;
        assert_eq!(owner.replies(), [(1, DuplicateReplay)]);
        assert_eq!(owner.attempts.get(), 1, "replay must never walk again");
        Ok(())
    })
}

#[test]
fn query_schedules_only_distant_walk() -> TestResult {
    run(|| async {
        for first in [Target::Ready, Target::Walk] {
            let owner = Owner {
                first,
                ..Owner::new()
            };
            single_query(&owner).await?;
            let steps = if matches!(first, Target::Walk) { 2 } else { 0 };
            assert_eq!(owner.approaches.get(), if steps > 0 { 2 } else { 1 });
            assert_eq!(owner.attempts.get(), steps);
            assert_eq!(
                owner
                    .log
                    .borrow()
                    .iter()
                    .filter(|e| **e == Trace::Projection)
                    .count(),
                1
            );
            assert_eq!(owner.replies(), [(1, Accepted)]);
        }
        Ok(())
    })
}

#[test]
fn pending_wake_does_not_advance() -> TestResult {
    run(|| async {
        let owner = Owner {
            pace: Duration::from_millis(1100),
            ..Owner::new()
        };
        single_query(&owner).await?;
        let log = owner.log.borrow();
        let service = log
            .iter()
            .position(|event| *event == Trace::Service)
            .ok_or("service while wake is pending")?;
        assert_eq!(
            log[..service]
                .iter()
                .filter(|e| matches!(e, Trace::Attempt(..)))
                .count(),
            1
        );
        assert_eq!(owner.attempts.get(), 2);
        Ok(())
    })
}

#[test]
fn eligible_held_precedes_due() -> TestResult {
    run(FrameReader::podium_eligible_held_precedes_due)
}

#[test]
fn full_queue_keeps_due_progress() -> TestResult {
    run(FrameReader::podium_full_queue_keeps_due_progress)
}

#[test]
fn head_terminal_read_wins_without_candidate() -> TestResult {
    run(FrameReader::podium_head_terminal_without_candidate)
}

#[test]
fn pending_read_keeps_due_progress() -> TestResult {
    run(FrameReader::podium_pending_read_keeps_progress)
}

#[test]
fn wire_frame_uses_existing_due_policy() -> TestResult {
    run(FrameReader::podium_wire_frame_policy)
}

#[test]
fn declined_retry_head_eof() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::First);
        retry_tie(&owner, Tail::Eof).await?;
        assert_eq!(
            owner.attempts.get(),
            0,
            "EOF at a declined retry must beat automatic STEP"
        );
        Ok(())
    })
}

#[test]
fn declined_retry_read_error() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::First);
        retry_tie(&owner, Tail::Reset).await?;
        assert_eq!(
            owner.attempts.get(),
            0,
            "ConnectionReset at a declined retry must beat automatic STEP"
        );
        Ok(())
    })
}

#[test]
fn declined_retry_partial_pending() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::First);
        retry_tie(&owner, Tail::Partial).await?;
        assert_eq!(
            owner.partial_at_attempt.get(),
            2,
            "consume the partial prefix before granting STEP"
        );
        assert_eq!(owner.attempts.get(), 1);
        assert_eq!(
            owner.replies(),
            [(1, Rejected), (2, Rejected), (3, Accepted)]
        );
        assert_eq!(
            owner.scripted_bytes.get(),
            frames(1, &[(3, PROJECTION)]).await?.len()
        );
        Ok(())
    })
}

#[test]
fn declined_retry_puts_back_frame() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::First);
        retry_tie(&owner, Tail::Frame).await?;
        let bytes = frames(1, &[(3, PROJECTION)]).await?.len();
        assert_eq!(
            owner.partial_at_attempt.get(),
            bytes,
            "fetch one logical frame before granting STEP"
        );
        assert_eq!(owner.attempts.get(), 1);
        assert_eq!(
            owner.replies(),
            [(1, Rejected), (2, Rejected), (3, Accepted)]
        );
        let log = owner.log.borrow();
        let attempt = log
            .iter()
            .position(|e| matches!(e, Trace::Attempt(..)))
            .ok_or("automatic STEP")?;
        let reply = log
            .iter()
            .position(|e| *e == Trace::Reply(3, Accepted))
            .ok_or("put-back frame dispatch")?;
        let eof = log
            .iter()
            .position(|e| *e == Trace::Terminal)
            .ok_or("EOF after put-back frame")?;
        assert!(attempt < reply && reply < eof);
        Ok(())
    })
}

#[test]
fn step_result_reschedules_or_finishes() -> TestResult {
    run(|| async {
        for movement in [
            Movement::Move,
            Movement::WaitOnce,
            Movement::BusyOnce,
            Movement::Refuse,
        ] {
            let owner = Owner {
                movement,
                ..Owner::new()
            };
            single_query(&owner).await?;
            let log = owner.log.borrow();
            let attempts: Vec<_> = log
                .iter()
                .filter_map(|event| match *event {
                    Trace::Attempt(direction, at, _) => Some((direction, at)),
                    _ => None,
                })
                .collect();
            if movement == Movement::Refuse {
                assert_eq!(attempts.len(), 1);
                assert_eq!(owner.approaches.get(), 1);
                assert_eq!(owner.replies(), [(1, Rejected)]);
                continue;
            }
            assert_eq!(
                attempts.len(),
                if movement == Movement::BusyOnce { 3 } else { 2 }
            );
            let [(east, east_at), (south, south_at)] = attempts[attempts.len() - 2..] else {
                return Err("expected the two moved directions".into());
            };
            assert_eq!([east, south], [StepDirection::East, StepDirection::South]);
            assert!((PACE..=PACE + PAST_WAKE).contains(&(south_at - east_at)));
            let final_read = log
                .iter()
                .rev()
                .find_map(|event| match *event {
                    Trace::Approach(at) => Some(at),
                    _ => None,
                })
                .ok_or("final approach")?;
            assert!(
                (PACE + FINAL_DELAY..=PACE + FINAL_DELAY + PAST_WAKE)
                    .contains(&(final_read - south_at))
            );
            if movement == Movement::BusyOnce {
                assert_eq!(attempts[0].0, east);
                assert!(
                    (HOLDER_RETRY_FLOOR..=HOLDER_RETRY_FLOOR + PAST_WAKE)
                        .contains(&(east_at - attempts[0].1))
                );
            }
            if movement == Movement::WaitOnce {
                assert!(log.iter().any(
                    |e| matches!(e, Trace::Wait(at) if (*at..=*at + PAST_WAKE).contains(&east_at))
                ));
            }
            assert_eq!(owner.replies(), [(1, Accepted)]);
        }
        Ok(())
    })
}

#[test]
fn holder_wake_arbitrates_declined_retry() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::Holder);
        retry_tie(&owner, Tail::Eof).await?;
        assert_eq!(
            owner.attempts.get(),
            1,
            "EOF must stop the holder retry before movement entry"
        );

        let live = Owner::for_tie(Tie::Holder);
        retry_tie(&live, Tail::Pending).await?;
        let log = live.log.borrow();
        let attempts: Vec<_> = log
            .iter()
            .filter_map(|event| match *event {
                Trace::Attempt(_, at, cutoff) => Some((at, cutoff)),
                _ => None,
            })
            .collect();
        assert_eq!(attempts.len(), 3);
        assert_eq!(
            attempts[1].1, attempts[0].1,
            "keep the original cutoff and execution reserve"
        );
        assert!(
            attempts[1].0 >= attempts[0].0 + HOLDER_RETRY_FLOOR && attempts[1].0 < attempts[1].1
        );
        assert!(attempts[0].1 < attempts[0].0 + ROOT_RECOVERY_WINDOW);
        assert_eq!(live.replies(), [(1, Rejected), (2, Accepted)]);
        Ok(())
    })
}

#[test]
fn expiry_settles_without_step() -> TestResult {
    run(|| async {
        let owner = Owner {
            movement: Movement::Expire,
            ..Owner::new()
        };
        single_query(&owner).await?;
        assert_eq!(owner.attempts.get(), 1);
        assert!(FrameReader::podium_grants().1);
        assert_eq!(owner.approaches.get(), 1);
        assert_eq!(owner.replies(), [(1, Rejected)]);
        assert!(!owner.projection.get());
        Ok(())
    })
}

#[test]
fn successor_cancellation_and_hold() -> TestResult {
    run(|| async {
        for (kind, query_status, successor_status, attempts) in [
            (PROJECTION, Rejected, Accepted, 0),
            (UNSELECTED, Accepted, Rejected, 2),
        ] {
            let owner = Owner::new();
            let admitted = admitted()?;
            let mut stream =
                Stream::new(&owner, admitted, &[(1, QUERY), (1, QUERY), (2, kind)]).await?;
            stream.stop_after = Some(2);
            stream.serve(admitted).await?;
            assert_eq!(owner.replies(), [(1, query_status), (2, successor_status)]);
            assert_eq!(owner.attempts.get(), attempts);
        }
        Ok(())
    })
}

#[test]
fn final_read_arbitrates_declined_retry() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::Final);
        retry_tie(&owner, Tail::Eof).await?;
        assert_eq!(
            owner.approaches.get(),
            1,
            "EOF must prevent the final approach read"
        );
        assert_eq!(owner.attempts.get(), 1);
        assert!(!owner.projection.get());

        for (target, expected) in [
            (Target::Ready, Some(Accepted)),
            (Target::Walk, Some(Rejected)),
            (Target::NoPath, Some(Rejected)),
            (Target::Unavailable, Some(Rejected)),
        ] {
            let live = Owner {
                final_target: target,
                ..Owner::for_tie(Tie::Final)
            };
            retry_tie(&live, Tail::Pending).await?;
            assert_eq!(live.approaches.get(), 2);
            assert_eq!(live.attempts.get(), 1);
            assert_eq!(live.projection.get(), expected == Some(Accepted));
            let expected: Vec<_> = std::iter::once((1, Rejected))
                .chain(expected.map(|status| (2, status)))
                .collect();
            assert_eq!(live.replies(), expected);
        }
        Ok(())
    })
}

#[test]
fn initial_unavailable_approach_settles_without_step() -> TestResult {
    run(|| async {
        let owner = Owner {
            first: Target::Unavailable,
            ..Owner::new()
        };
        let ended = single_query(&owner).await?;
        assert_eq!(owner.replies(), [(1, Rejected)]);
        assert_eq!(owner.attempts.get(), 0);
        assert_eq!(ended.continuity.next_command_id, 2);
        assert!(owner.commands.resumable(&ended));
        Ok(())
    })
}

#[test]
fn final_drain_settles_once() -> TestResult {
    run(|| async {
        for (tail, fail_write) in [
            (Tail::Pending, false),
            (Tail::DrainDeadline, false),
            (Tail::DrainEof, false),
            (Tail::DrainEof, true),
        ] {
            let owner = Owner::new();
            let admitted = admitted()?;
            let mut stream = Stream::new(&owner, admitted, &[(1, QUERY)]).await?;
            // The first ready frame is an unselected successor to hold. The query
            // retry is then still classified against its pending reservation.
            stream.suffix = io::Cursor::new(frames(1, &[(2, UNSELECTED), (1, QUERY)]).await?);
            stream.after_projection = true;
            stream.tail = tail;
            if tail != Tail::DrainEof {
                stream.stop_after = Some(2);
            }
            stream.fail_reply = fail_write.then_some(1);
            let mut ended = stream.serve(admitted).await?;
            assert_eq!(owner.attempts.get(), 2);
            assert!(
                owner.drain_retry_seen.get(),
                "the ready retry reached ingress during drain"
            );
            assert_eq!(
                stream.suffix.position(),
                stream.suffix.get_ref().len() as u64
            );
            let expected = if tail == Tail::DrainEof {
                vec![(1, Accepted)]
            } else {
                vec![(1, Accepted), (2, Rejected)]
            };
            assert_eq!(owner.replies(), expected);
            {
                let log = owner.log.borrow();
                let terminal = log
                    .iter()
                    .position(|e| *e == Trace::Terminal)
                    .ok_or("terminal reader poll")?;
                let result = log
                    .iter()
                    .position(|e| *e == Trace::Reply(1, Accepted))
                    .ok_or("saved result")?;
                let last_attempt = log
                    .iter()
                    .rposition(|e| matches!(e, Trace::Attempt(..)))
                    .ok_or("last STEP")?;
                let projection = log
                    .iter()
                    .position(|e| *e == Trace::Projection)
                    .ok_or("final read")?;
                assert!(last_attempt < projection && projection < result);
                assert_eq!(terminal < result, tail == Tail::DrainEof);
            }
            owner
                .commands
                .recover_trade_continuity(&mut ended)
                .ok_or("recover drain completion")?;
            assert_eq!(
                ended.continuity.next_command_id,
                if tail == Tail::DrainEof { 2 } else { 3 }
            );
            if fail_write {
                assert!(owner.commands.resumable(&ended));
                let resumed = next_generation(ended)?;
                let mut replay = Stream::new(&owner, resumed, &[(1, QUERY)]).await?;
                replay.stop_after = Some(1);
                replay.serve(resumed).await?;
                assert_eq!(owner.replies(), [(1, Accepted), (1, DuplicateReplay)]);
                assert_eq!(owner.attempts.get(), 2);
            }
        }
        Ok(())
    })
}

#[test]
fn resume_after_declined_retry_eof() -> TestResult {
    run(|| async {
        let owner = Owner::for_tie(Tie::First);
        let mut ended = retry_tie(&owner, Tail::Eof).await?;
        assert_eq!(
            owner.attempts.get(),
            0,
            "the old generation must stop at the EOF tie"
        );
        owner
            .commands
            .recover_trade_continuity(&mut ended)
            .ok_or("recover podium continuity")?;
        assert_eq!(ended.continuity.next_command_id, 3);
        assert!(owner.commands.resumable(&ended));
        let ended = next_generation(ended)?;
        let mut stream = Stream::new(&owner, ended, &[]).await?;
        stream.suffix = io::Cursor::new(frames(2, &[(2, QUERY)]).await?);
        stream.after_service = true;
        stream.stop_after = Some(2);
        stream.serve(ended).await?;
        assert_eq!(owner.replies(), [(1, Rejected), (2, DuplicateReplay)]);
        assert_eq!(owner.attempts.get(), 0);
        assert_eq!(owner.approaches.get(), 1);
        Ok(())
    })
}

#[test]
fn restart_requires_new_walk() -> TestResult {
    run(|| async {
        let old = Owner::for_tie(Tie::First);
        retry_tie(&old, Tail::Eof).await?;
        assert_eq!(
            old.attempts.get(),
            0,
            "the old serve must stop at the EOF tie"
        );
        drop(old);
        let fresh = Owner::new();
        let mut admitted = admitted()?;
        admitted.game_session_id = GameSessionId::decode(&id(46)).map_err(debug)?;
        admitted
            .item_fence
            .as_mut()
            .ok_or("House fence")?
            .game_session_id = admitted.game_session_id;
        let mut stream = Stream::new(&fresh, admitted, &[]).await?;
        stream.suffix = io::Cursor::new(frames(1, &[(1, QUERY)]).await?);
        stream.after_service = true;
        stream.stop_after = Some(1);
        stream.serve(admitted).await?;
        assert_eq!(fresh.replies(), [(1, Accepted)]);
        assert_eq!(fresh.attempts.get(), 2);
        let log = fresh.log.borrow();
        let first_approach = log
            .iter()
            .position(|e| matches!(e, Trace::Approach(..)))
            .ok_or("fresh query")?;
        assert!(log[..first_approach].contains(&Trace::Service));
        assert!(
            !log[..first_approach]
                .iter()
                .any(|e| matches!(e, Trace::Attempt(..)))
        );
        Ok(())
    })
}
