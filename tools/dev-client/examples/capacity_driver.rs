//! Login burst and movement capacity driver for isolated full-stack qualification.
use oteryn_dev_client::{
    DevClientError, DevClientSession, JoinRequest, SessionError, connect_session_attempt,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{CharacterId, CommandStatus, FoundationProtocolError, MessageType};
use rustls::pki_types::{CertificateDer, pem::PemObject};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

const MAX_PLAYERS: usize = 1500;
const JOIN_TIMEOUT: Duration = Duration::from_secs(45);
const STEP_TIMEOUT: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(100);
/// A burst measures the grant wait, so its poll adds at most this much to a result.
const BURST_POLL: Duration = Duration::from_millis(5);
/// Period of the task that measures how late this process wakes up during a burst.
const LAG_PROBE: Duration = Duration::from_millis(5);
const MAX_GRANT_BYTES: usize = 16_384;
const MAX_CONFIG_BYTES: usize = 1_048_576;
const DIRECTIONS: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayerConfig {
    character_id: String,
    grant_file: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum StartMode {
    /// Every player connects as soon as its own grant is written.
    #[default]
    Ramp,
    /// As `Ramp`, but the issuer releases all logins together.
    BurstFull,
    /// Every grant is loaded first; the start file then releases all connects together.
    BurstGame,
}

impl StartMode {
    const fn is_burst(self) -> bool {
        matches!(self, Self::BurstFull | Self::BurstGame)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    address: SocketAddr,
    server_name: String,
    ca_file: PathBuf,
    players: Vec<PlayerConfig>,
    #[serde(default = "default_measurement")]
    measured_seconds: u64,
    #[serde(default = "default_pace")]
    step_delay_ms: u64,
    #[serde(default = "default_admission")]
    admission_timeout_seconds: u64,
    #[serde(default)]
    start_mode: StartMode,
    /// Created by the driver once every player waits for its grant or for the start.
    #[serde(default)]
    ready_file: Option<PathBuf>,
    /// Created by the issuer to release a `burst-game` cohort.
    #[serde(default)]
    start_file: Option<PathBuf>,
}

fn default_measurement() -> u64 {
    120
}
fn default_pace() -> u64 {
    250
}
fn default_admission() -> u64 {
    120
}

struct Player {
    character_id: CharacterId,
    grant_file: PathBuf,
}

struct Runtime {
    address: SocketAddr,
    server_name: String,
    ca: CertificateDer<'static>,
    pace: Duration,
    admit_until: Instant,
    grant_poll: Duration,
    clock: HostClock,
}

/// Time since boot, which the issuer reads too, so both processes can compare instants. The wall
/// clock cannot do this: a virtual machine whose host corrects it can move by half a second in a run.
#[derive(Clone, Copy)]
struct HostClock {
    base: Instant,
    boot_ms: f64,
}

impl HostClock {
    /// The kernel prints hundredths of a second. Reading until the value changes makes it exact.
    fn now() -> io::Result<Self> {
        let first = uptime_ms()?;
        loop {
            let boot_ms = uptime_ms()?;
            if boot_ms > first {
                return Ok(Self {
                    base: Instant::now(),
                    boot_ms,
                });
            }
            std::hint::spin_loop();
        }
    }

    fn at(&self, instant: Instant) -> f64 {
        self.boot_ms + instant.saturating_duration_since(self.base).as_secs_f64() * 1_000.0
    }

    /// How far the two clocks moved apart since the start. A suspended machine shows up here.
    fn step_ms(&self) -> f64 {
        Self::now().map_or(f64::MAX, |now| (now.boot_ms - self.at(now.base)).abs())
    }
}

fn uptime_ms() -> io::Result<f64> {
    fs::read_to_string("/proc/uptime")?
        .split_whitespace()
        .next()
        .and_then(|seconds| seconds.parse::<f64>().ok())
        .map(|seconds| seconds * 1_000.0)
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// The one instant at which a `burst-game` cohort may connect.
type Start = watch::Receiver<Option<Instant>>;

#[derive(Clone, Copy)]
enum Gate {
    Waiting,
    Measure(Instant),
    Abort,
}

#[derive(Serialize)]
struct Report {
    schema: u32,
    scenario: &'static str,
    target: usize,
    admitted: usize,
    min_concurrent_admitted: usize,
    measured_seconds: u64,
    unexpected_disconnects: usize,
    scheduler_lag_max_ms: f64,
    admission_failures: usize,
    failed_players: usize,
    accepted_steps_by_player: Vec<usize>,
    accepted_step_latency_ms: Vec<f64>,
    server_pacing_ms: Vec<u32>,
    players: Vec<PlayerReport>,
    burst_scheduler_lag_max_ms: f64,
    clock_step_ms: f64,
    passed: bool,
}

#[derive(Serialize)]
struct PlayerReport {
    index: usize,
    admitted: bool,
    completed_measurement: bool,
    failure: Option<&'static str>,
    failure_wire_code: Option<u32>,
    failure_entry_message: Option<u32>,
    failure_expected_entry_message: Option<u32>,
    server_accepted_before_failure: bool,
    attempted_steps: usize,
    server_replies: usize,
    refused_or_unmoved: usize,
    scheduler_lag_max_ms: f64,
    grant_ready_boot_ms: Option<f64>,
    connect_boot_ms: Option<f64>,
    in_game_boot_ms: Option<f64>,
    #[serde(skip)]
    accepted: Vec<(f64, u32)>,
}

impl PlayerReport {
    fn new(index: usize) -> Self {
        Self {
            index,
            admitted: false,
            completed_measurement: false,
            failure: None,
            failure_wire_code: None,
            failure_entry_message: None,
            failure_expected_entry_message: None,
            server_accepted_before_failure: false,
            attempted_steps: 0,
            server_replies: 0,
            refused_or_unmoved: 0,
            scheduler_lag_max_ms: 0.0,
            grant_ready_boot_ms: None,
            connect_boot_ms: None,
            in_game_boot_ms: None,
            accepted: Vec::new(),
        }
    }

    fn fail(mut self, code: &'static str) -> Self {
        self.failure = Some(code);
        self
    }
}

fn character_bytes(value: &str) -> Option<[u8; 16]> {
    let source = value.as_bytes();
    if source.len() != 36 {
        return None;
    }
    let mut digits = [0_u8; 32];
    let mut write = 0;
    for (offset, byte) in source.iter().copied().enumerate() {
        if matches!(offset, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
        } else {
            if !byte.is_ascii_hexdigit() {
                return None;
            }
            digits[write] = byte;
            write += 1;
        }
    }
    let mut result = [0_u8; 16];
    for (field, pair) in result.iter_mut().zip(digits.as_chunks::<2>().0) {
        let hex = std::str::from_utf8(pair).ok()?;
        *field = u8::from_str_radix(hex, 16).ok()?;
    }
    Some(result)
}

fn read_bounded(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    fs::File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut out)?;
    if out.len() > max {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(out)
}

fn prepare(config: &Config) -> Result<(CertificateDer<'static>, Vec<Player>), &'static str> {
    if !config.address.ip().is_loopback()
        || config.address.port() == 0
        || !config.server_name.eq_ignore_ascii_case("localhost")
    {
        return Err("target_must_be_loopback_with_localhost_sni");
    }
    if config.players.is_empty() || config.players.len() > MAX_PLAYERS {
        return Err("unsupported_player_count");
    }
    if !(1..=600).contains(&config.measured_seconds)
        || !(100..=5_000).contains(&config.step_delay_ms)
        || !(1..=21600).contains(&config.admission_timeout_seconds)
    {
        return Err("timing_out_of_range");
    }
    if (config.start_mode == StartMode::BurstGame) != config.start_file.is_some() {
        return Err("start_file_only_for_burst_game");
    }
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    let mut players = Vec::with_capacity(config.players.len());
    for candidate in &config.players {
        let bytes = character_bytes(&candidate.character_id).ok_or("invalid_character_id")?;
        let character_id = CharacterId::decode(&bytes).map_err(|_| "invalid_character_id")?;
        if !ids.insert(bytes) || !files.insert(&candidate.grant_file) {
            return Err("duplicate_player_or_grant_path");
        }
        players.push(Player {
            character_id,
            grant_file: candidate.grant_file.clone(),
        });
    }
    let bytes = read_bounded(&config.ca_file, MAX_CONFIG_BYTES).map_err(|_| "cannot_read_ca")?;
    let ca = if bytes.starts_with(b"-----BEGIN") {
        CertificateDer::from_pem_slice(&bytes).map_err(|_| "invalid_ca")?
    } else {
        CertificateDer::from(bytes)
    };
    Ok((ca, players))
}

async fn wait_for_grant(
    path: &Path,
    until: Instant,
    poll: Duration,
) -> Result<Vec<u8>, &'static str> {
    loop {
        if Instant::now() >= until {
            return Err("grant_deadline");
        }
        match read_bounded(path, MAX_GRANT_BYTES) {
            Ok(mut bytes) => {
                while bytes
                    .last()
                    .is_some_and(|last| matches!(*last, b'\n' | b'\r'))
                {
                    let _ = bytes.pop();
                }
                if bytes.is_empty() || bytes.iter().any(u8::is_ascii_whitespace) {
                    return Err("malformed_grant_file");
                }
                return Ok(bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                tokio::time::sleep_until((Instant::now() + poll).min(until)).await;
            }
            Err(_) => return Err("grant_file_unreadable"),
        }
    }
}

/// Waits until the whole cohort is released. The same instant is returned to every player.
async fn wait_for_start(start: &mut Start, until: Instant) -> Result<Instant, &'static str> {
    match timeout_at(until, start.wait_for(Option::is_some)).await {
        Ok(Ok(released)) => released.ok_or("burst_not_started"),
        Ok(Err(_)) | Err(_) => Err("burst_not_started"),
    }
}

/// Releases the cohort once the issuer has created the start file.
async fn release_on_file(path: PathBuf, until: Instant, start: watch::Sender<Option<Instant>>) {
    while Instant::now() < until {
        if path.exists() {
            let _ = start.send(Some(Instant::now()));
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// The largest lateness of a short periodic wake-up until the cohort has finished its logins.
async fn probe_lag(mut stop: watch::Receiver<bool>) -> f64 {
    let mut worst = 0.0_f64;
    while !*stop.borrow_and_update() {
        let due = Instant::now() + LAG_PROBE;
        tokio::time::sleep_until(due).await;
        let late = Instant::now().saturating_duration_since(due);
        worst = worst.max(late.as_secs_f64() * 1_000.0);
    }
    worst
}

async fn wait_for_stage(
    session: &mut DevClientSession,
    gate: &mut watch::Receiver<Gate>,
) -> Result<Instant, &'static str> {
    loop {
        let state = *gate.borrow_and_update();
        match state {
            Gate::Measure(end) => return Ok(end),
            Gate::Abort => return Err("stage_not_started"),
            Gate::Waiting => {}
        }
        // Do not cancel a partially read frame when the barrier opens.
        session.service_liveness(POLL).await.map_err(|err| {
            if closed_connection(&err) {
                "pre_measurement_disconnect"
            } else {
                "pre_measurement_liveness_error"
            }
        })?;
        let _ = session.take_events();
    }
}

fn underlying_error(err: &DevClientError) -> &DevClientError {
    match err {
        DevClientError::Context { source, .. } => underlying_error(source),
        _ => err,
    }
}

fn closed_connection(err: &DevClientError) -> bool {
    match underlying_error(err) {
        DevClientError::Io(error) | DevClientError::Session(SessionError::Io(error)) => matches!(
            error.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::NotConnected
        ),
        DevClientError::Session(SessionError::ServerProtocolError { .. }) => true,
        _ => false,
    }
}

fn recoverable_refusal(err: &DevClientError) -> bool {
    matches!(
        underlying_error(err),
        DevClientError::Session(
            SessionError::CommandRefused { .. } | SessionError::MapResynchronized { .. }
        )
    )
}

fn accepted_movement(status: CommandStatus, disposition: StepDisposition) -> bool {
    status == CommandStatus::Accepted && disposition == StepDisposition::Moved
}

fn admission_failure(error: &DevClientError, server_accepted: bool) -> (&'static str, Option<u32>) {
    match error {
        DevClientError::Context {
            phase: "connect",
            source,
            ..
        } => match source.as_ref() {
            DevClientError::Timeout(_) => ("game_connect_timeout", None),
            DevClientError::Io(_) => ("game_connect_io", None),
            other => admission_failure(other, server_accepted),
        },
        DevClientError::Context { source, .. } => admission_failure(source, server_accepted),
        DevClientError::Tls(_) => ("game_tls", None),
        DevClientError::InvalidServerName => ("game_tls_server_name", None),
        DevClientError::AlpnMismatch => ("game_alpn", None),
        DevClientError::Io(_) => ("game_connect_io", None),
        DevClientError::Timeout(_) => ("game_connect_timeout", None),
        DevClientError::Session(SessionError::ServerProtocolError { code, .. })
            if !server_accepted
                && *code == FoundationProtocolError::SessionJoinUnavailable.code() =>
        {
            ("game_bootstrap_join_unavailable", Some(*code))
        }
        DevClientError::Session(
            SessionError::AdmissionRefused { code }
            | SessionError::ChannelFull { code }
            | SessionError::AdmissionQueued { code, .. }
            | SessionError::ServerProtocolError { code, .. },
        ) => ("game_wire_refusal", Some(*code)),
        DevClientError::Session(SessionError::PremiumRequired(_)) => {
            ("game_premium_required", None)
        }
        DevClientError::Session(SessionError::Timeout(_)) => (
            if server_accepted {
                "game_snapshot_timeout"
            } else {
                "game_admit_timeout"
            },
            None,
        ),
        DevClientError::Session(SessionError::Io(_)) => (
            if server_accepted {
                "game_snapshot_io"
            } else {
                "game_admit_io"
            },
            None,
        ),
        DevClientError::Session(SessionError::NotAdmitted(_)) => {
            ("game_unexpected_entry_frame", None)
        }
        DevClientError::Session(_) => (
            if server_accepted {
                "game_snapshot_invalid"
            } else {
                "game_admit_protocol"
            },
            None,
        ),
    }
}

fn entry_messages(error: &DevClientError, server_accepted: bool) -> (Option<u32>, Option<u32>) {
    match underlying_error(error) {
        DevClientError::Session(SessionError::NotAdmitted(actual)) => (
            Some(*actual as u32),
            Some(MessageType::ServerAccepted as u32),
        ),
        DevClientError::Session(SessionError::UnexpectedMessage { expected, actual }) => {
            (Some(*actual as u32), Some(*expected as u32))
        }
        DevClientError::Session(SessionError::ServerProtocolError { .. }) => (
            Some(MessageType::ProtocolError as u32),
            (!server_accepted).then_some(MessageType::ServerAccepted as u32),
        ),
        _ => (None, None),
    }
}

async fn player_task(
    index: usize,
    player: Player,
    runtime: Arc<Runtime>,
    ready: mpsc::Sender<usize>,
    start: Option<Start>,
    mut gate: watch::Receiver<Gate>,
) -> PlayerReport {
    let mut report = PlayerReport::new(index);
    let grant = wait_for_grant(&player.grant_file, runtime.admit_until, runtime.grant_poll).await;
    let grant = match grant {
        Ok(grant) => grant,
        Err(code) => return report.fail(code),
    };
    report.grant_ready_boot_ms = Some(runtime.clock.at(Instant::now()));
    if let Some(mut start) = start
        && let Err(code) = wait_for_start(&mut start, runtime.admit_until).await
    {
        return report.fail(code);
    }
    report.connect_boot_ms = Some(runtime.clock.at(Instant::now()));
    let join_end = (Instant::now() + JOIN_TIMEOUT).min(runtime.admit_until);
    let mut session = match timeout_at(
        join_end,
        connect_session_attempt(JoinRequest {
            address: runtime.address,
            server_name: &runtime.server_name,
            root_certificate: &runtime.ca,
            schema_revision: 1,
            character_id: player.character_id,
            admission_material: &grant,
            client_build_id: "oteryn-capacity-driver",
            deadline: JOIN_TIMEOUT,
        }),
    )
    .await
    {
        Ok(Ok(session)) => session,
        Ok(Err(error)) => {
            report.server_accepted_before_failure = error.accepted_session().is_some();
            let error = error.into_source();
            let (category, code) = admission_failure(&error, report.server_accepted_before_failure);
            report.failure_wire_code = code;
            (
                report.failure_entry_message,
                report.failure_expected_entry_message,
            ) = entry_messages(&error, report.server_accepted_before_failure);
            return report.fail(category);
        }
        Err(_) => return report.fail("admission_deadline"),
    };
    report.in_game_boot_ms = Some(runtime.clock.at(Instant::now()));
    drop(grant);
    report.admitted = true;
    if ready.send(index).await.is_err() {
        return report.fail("stage_not_started");
    }
    let end = match wait_for_stage(&mut session, &mut gate).await {
        Ok(end) => end,
        Err(code) => return report.fail(code),
    };
    let mut direction = index % DIRECTIONS.len();
    while Instant::now() < end {
        let start = Instant::now();
        report.attempted_steps += 1;
        let step_deadline = (start + STEP_TIMEOUT).min(end);
        match timeout_at(step_deadline, session.step(DIRECTIONS[direction])).await {
            Ok(Ok(reply)) => {
                if Instant::now() >= end {
                    break;
                }
                report.server_replies += 1;
                if accepted_movement(reply.status, reply.disposition) {
                    report
                        .accepted
                        .push((start.elapsed().as_secs_f64() * 1_000.0, reply.step_wait_ms));
                    direction = (direction + 2) % DIRECTIONS.len();
                } else {
                    report.refused_or_unmoved += 1;
                    direction = (direction + 1) % DIRECTIONS.len();
                }
            }
            Ok(Err(err)) if recoverable_refusal(&err) => {
                if Instant::now() >= end {
                    break;
                }
                report.server_replies += 1;
                report.refused_or_unmoved += 1;
                direction = (direction + 1) % DIRECTIONS.len();
            }
            Ok(Err(err)) if closed_connection(&err) => return report.fail("unexpected_disconnect"),
            Ok(Err(_)) => return report.fail("step_transport_or_protocol_error"),
            Err(_) if step_deadline == end => break,
            Err(_) => return report.fail("step_reply_timeout"),
        }
        let _ = session.take_events();
        let now = Instant::now();
        let delay = runtime.pace.min(end.saturating_duration_since(now));
        if !delay.is_zero() {
            let next_step_due = now + delay;
            if let Err(err) = session.service_liveness(delay).await {
                return report.fail(if closed_connection(&err) {
                    "unexpected_disconnect"
                } else {
                    "liveness_error"
                });
            }
            let late_ms = Instant::now()
                .saturating_duration_since(next_step_due)
                .as_secs_f64()
                * 1_000.0;
            report.scheduler_lag_max_ms = report.scheduler_lag_max_ms.max(late_ms);
            let _ = session.take_events();
        }
    }
    report.completed_measurement = true;
    report
}

async fn run(config: Config) -> Result<Report, &'static str> {
    let (ca, players) = prepare(&config)?;
    let burst = config.start_mode.is_burst();
    let count = players.len();
    let runtime = Arc::new(Runtime {
        address: config.address,
        server_name: config.server_name,
        ca,
        pace: Duration::from_millis(config.step_delay_ms),
        admit_until: Instant::now() + Duration::from_secs(config.admission_timeout_seconds),
        grant_poll: if burst { BURST_POLL } else { POLL },
        clock: HostClock::now().map_err(|_| "clock_unavailable")?,
    });
    let (ready_tx, mut ready_rx) = mpsc::channel(count);
    let (gate_tx, gate_rx) = watch::channel(Gate::Waiting);
    let (start_tx, start_rx) = watch::channel(None);
    let start_rx = config.start_file.is_some().then_some(start_rx);
    let (lag_stop, lag_rx) = watch::channel(false);
    let lag = burst.then(|| tokio::spawn(probe_lag(lag_rx)));
    let mut tasks = JoinSet::new();
    for (index, player) in players.into_iter().enumerate() {
        let _ = tasks.spawn(player_task(
            index,
            player,
            runtime.clone(),
            ready_tx.clone(),
            start_rx.clone(),
            gate_rx.clone(),
        ));
    }
    drop(ready_tx);
    drop(gate_rx);
    drop(start_rx);
    if let Some(path) = config.start_file {
        drop(tokio::spawn(release_on_file(
            path,
            runtime.admit_until,
            start_tx,
        )));
    }
    if let Some(path) = &config.ready_file {
        fs::write(path, b"").map_err(|_| "cannot_write_ready_file")?;
    }
    let mut results = Vec::with_capacity(count);
    let mut ready = BTreeSet::new();
    let mut stage_started = false;
    let mut task_errors = 0;
    // A ramp ends at the first failure. A burst waits for every player, so one failure neither
    // disconnects those already in game nor hides how the others fared.
    while ready.len()
        + results
            .iter()
            .filter(|report: &&PlayerReport| !ready.contains(&report.index))
            .count()
        + task_errors
        < count
    {
        tokio::select! {
            biased;
            result = tasks.join_next(), if !tasks.is_empty() => {
                match result {
                    Some(Ok(report)) => { results.push(report); }
                    Some(Err(_)) => task_errors += 1,
                    None => {}
                }
                if !burst {
                    break;
                }
            }
            player = ready_rx.recv() => {
                let Some(index) = player else { break };
                let _ = ready.insert(index);
            }
            () = tokio::time::sleep_until(runtime.admit_until) => break,
        }
    }
    let _ = lag_stop.send(true);
    let burst_scheduler_lag_max_ms = match lag {
        Some(probe) => probe.await.map_err(|_| "lag_probe_failed")?,
        None => 0.0,
    };
    if ready.len() == count && results.is_empty() && task_errors == 0 {
        let end = Instant::now() + Duration::from_secs(config.measured_seconds);
        let _ = gate_tx.send(Gate::Measure(end));
        stage_started = true;
    } else {
        let _ = gate_tx.send(Gate::Abort);
    }
    while let Some(join) = tasks.join_next().await {
        match join {
            Ok(report) => results.push(report),
            Err(_) => task_errors += 1,
        }
    }
    results.sort_by_key(|report| report.index);
    let admitted = results.iter().filter(|player| player.admitted).count();
    let completed = results
        .iter()
        .filter(|player| player.completed_measurement)
        .count();
    let disconnects = results
        .iter()
        .filter(|player| {
            matches!(
                player.failure,
                Some("unexpected_disconnect" | "pre_measurement_disconnect")
            )
        })
        .count();
    let mut accepted_steps_by_player = vec![0; count];
    let mut accepted_step_latency_ms = Vec::new();
    let mut server_pacing_ms = Vec::new();
    for player in &results {
        accepted_steps_by_player[player.index] = player.accepted.len();
        for &(latency, pace) in &player.accepted {
            accepted_step_latency_ms.push(latency);
            server_pacing_ms.push(pace);
        }
    }
    let passed = stage_started
        && completed == count
        && accepted_steps_by_player.iter().all(|count| *count > 0);
    Ok(Report {
        schema: 1,
        scenario: "movement",
        target: count,
        admitted,
        min_concurrent_admitted: if stage_started { completed } else { 0 },
        measured_seconds: if stage_started {
            config.measured_seconds
        } else {
            0
        },
        unexpected_disconnects: disconnects,
        scheduler_lag_max_ms: results
            .iter()
            .map(|p| p.scheduler_lag_max_ms)
            .fold(0.0, f64::max),
        admission_failures: count - admitted,
        failed_players: results
            .iter()
            .filter(|player| player.failure.is_some())
            .count()
            + task_errors,
        accepted_steps_by_player,
        accepted_step_latency_ms,
        server_pacing_ms,
        players: results,
        burst_scheduler_lag_max_ms,
        clock_step_ms: runtime.clock.step_ms(),
        passed,
    })
}

fn load_config() -> Result<Config, &'static str> {
    let mut args = env::args_os().skip(1);
    if args.next().is_none_or(|flag| flag != "--config") {
        return Err("expected_--config_PATH");
    }
    let path = PathBuf::from(args.next().ok_or("expected_--config_PATH")?);
    if args.next().is_some() {
        return Err("expected_--config_PATH");
    }
    let data = read_bounded(&path, MAX_CONFIG_BYTES).map_err(|_| "cannot_read_config")?;
    serde_json::from_slice(&data).map_err(|_| "invalid_config_json")
}

fn main() -> std::process::ExitCode {
    // All errors are fixed codes; never serialize a grant, path, identity, raw session error,
    // or configuration into workflow logs/artifacts.
    let config = match load_config() {
        Ok(config) => config,
        Err(code) => {
            eprintln!("capacity driver: {code}");
            return std::process::ExitCode::FAILURE;
        }
    };
    // One thread is enough for a ramp; a burst must not queue its own players behind each other.
    let mut builder = if config.start_mode.is_burst() {
        tokio::runtime::Builder::new_multi_thread()
    } else {
        tokio::runtime::Builder::new_current_thread()
    };
    let Ok(executor) = builder.enable_all().build() else {
        eprintln!("capacity driver: runtime_unavailable");
        return std::process::ExitCode::FAILURE;
    };
    match executor.block_on(run(config)) {
        Ok(report) => {
            let passed = report.passed;
            let mut out = io::stdout().lock();
            if serde_json::to_writer(&mut out, &report).is_err()
                || writeln!(out).is_err()
                || out.flush().is_err()
                || !passed
            {
                return std::process::ExitCode::FAILURE;
            }
            std::process::ExitCode::SUCCESS
        }
        Err(code) => {
            eprintln!("capacity driver: {code}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_character_format() {
        let lower = character_bytes("01934f10-7c04-7001-805b-3b1122334401");
        assert!(lower.is_some());
        assert_eq!(
            lower,
            character_bytes("01934F10-7C04-7001-805B-3B1122334401")
        );
        assert!(character_bytes("01934f10-7c04-7001-805b-3b112233440g").is_none());
        assert!(character_bytes("01934f107c047001805b3b1122334401").is_none());
    }

    #[test]
    fn start_mode_defaults_to_ramp_and_accepts_only_known_names() -> Result<(), serde_json::Error> {
        let base =
            r#""address":"127.0.0.1:1","server_name":"localhost","ca_file":"ca","players":[]"#;
        let config: Config = serde_json::from_str(&format!("{{{base}}}"))?;
        assert_eq!(config.start_mode, StartMode::Ramp);
        assert!(!config.start_mode.is_burst());
        for (name, mode) in [
            ("burst-full", StartMode::BurstFull),
            ("burst-game", StartMode::BurstGame),
        ] {
            let config: Config =
                serde_json::from_str(&format!(r#"{{{base},"start_mode":"{name}"}}"#))?;
            assert_eq!(config.start_mode, mode);
            assert!(config.start_mode.is_burst());
        }
        assert!(
            serde_json::from_str::<Config>(&format!(r#"{{{base},"start_mode":"x"}}"#)).is_err()
        );
        Ok(())
    }

    #[test]
    fn every_player_gets_the_same_start_and_none_before_release() -> io::Result<()> {
        let executor = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        executor.block_on(async {
            let until = Instant::now() + Duration::from_secs(30);
            let (release, start) = watch::channel(None);
            let mut waiting = JoinSet::new();
            for _ in 0..200 {
                let mut start = start.clone();
                let _ = waiting.spawn(async move { wait_for_start(&mut start, until).await });
            }
            for _ in 0..200 {
                tokio::task::yield_now().await;
            }
            assert!(waiting.try_join_next().is_none());
            let instant = Instant::now();
            assert!(release.send(Some(instant)).is_ok());
            let mut released = 0;
            while let Some(result) = waiting.join_next().await {
                assert!(matches!(result, Ok(Ok(at)) if at == instant));
                released += 1;
            }
            assert_eq!(released, 200);
        });
        Ok(())
    }

    #[test]
    fn a_lost_release_is_a_failure_and_not_a_start() -> io::Result<()> {
        let executor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        executor.block_on(async {
            let (release, mut start) = watch::channel(None);
            drop(release);
            let until = Instant::now() + Duration::from_secs(30);
            assert_eq!(
                wait_for_start(&mut start, until).await,
                Err("burst_not_started")
            );
        });
        Ok(())
    }

    #[test]
    fn distinguishes_bootstrap_unavailable_and_reports_only_enum_fields() {
        let wire = DevClientError::Session(SessionError::ServerProtocolError {
            code: FoundationProtocolError::SessionJoinUnavailable.code(),
            connection_trace: Some([19; 16]),
        });
        assert_eq!(
            admission_failure(&wire, false),
            ("game_bootstrap_join_unavailable", Some(1051))
        );
        assert_eq!(
            admission_failure(&wire, true),
            ("game_wire_refusal", Some(1051))
        );
        assert_eq!(
            entry_messages(&wire, false),
            (
                Some(MessageType::ProtocolError as u32),
                Some(MessageType::ServerAccepted as u32)
            )
        );
        let unexpected =
            DevClientError::Session(SessionError::NotAdmitted(MessageType::ServerResumeAccepted));
        assert_eq!(
            entry_messages(&unexpected, false),
            (
                Some(MessageType::ServerResumeAccepted as u32),
                Some(MessageType::ServerAccepted as u32)
            )
        );
    }

    #[test]
    fn blocked_server_acceptance_is_not_proof_of_movement() {
        assert!(accepted_movement(
            CommandStatus::Accepted,
            StepDisposition::Moved
        ));
        assert!(!accepted_movement(
            CommandStatus::Accepted,
            StepDisposition::Blocked
        ));
    }
}
