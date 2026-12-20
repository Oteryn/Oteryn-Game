//! Movement-only capacity driver for isolated full-stack qualification.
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
}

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
    for (field, pair) in result.iter_mut().zip(digits.chunks_exact(2)) {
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

async fn wait_for_grant(path: &Path, until: Instant) -> Result<Vec<u8>, &'static str> {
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
                tokio::time::sleep_until((Instant::now() + POLL).min(until)).await;
            }
            Err(_) => return Err("grant_file_unreadable"),
        }
    }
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
            if !server_accepted && *code == FoundationProtocolError::SessionJoinUnavailable.code() =>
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
        DevClientError::Session(SessionError::UnexpectedMessage { expected, actual }) => (
            Some(*actual as u32),
            Some(*expected as u32),
        ),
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
    mut gate: watch::Receiver<Gate>,
) -> PlayerReport {
    let mut report = PlayerReport::new(index);
    let grant = match wait_for_grant(&player.grant_file, runtime.admit_until).await {
        Ok(grant) => grant,
        Err(code) => return report.fail(code),
    };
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
            (report.failure_entry_message, report.failure_expected_entry_message) =
                entry_messages(&error, report.server_accepted_before_failure);
            return report.fail(category);
        }
        Err(_) => return report.fail("admission_deadline"),
    };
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
    let count = players.len();
    let runtime = Arc::new(Runtime {
        address: config.address,
        server_name: config.server_name,
        ca,
        pace: Duration::from_millis(config.step_delay_ms),
        admit_until: Instant::now() + Duration::from_secs(config.admission_timeout_seconds),
    });
    let (ready_tx, mut ready_rx) = mpsc::channel(count);
    let (gate_tx, gate_rx) = watch::channel(Gate::Waiting);
    let mut tasks = JoinSet::new();
    for (index, player) in players.into_iter().enumerate() {
        let _ = tasks.spawn(player_task(
            index,
            player,
            runtime.clone(),
            ready_tx.clone(),
            gate_rx.clone(),
        ));
    }
    drop(ready_tx);
    drop(gate_rx);
    let mut results = Vec::with_capacity(count);
    let mut ready = BTreeSet::new();
    let mut stage_started = false;
    let mut task_errors = 0;
    while ready.len() < count {
        tokio::select! {
            biased;
            result = tasks.join_next(), if !tasks.is_empty() => {
                match result {
                    Some(Ok(report)) => { results.push(report); }
                    Some(Err(_)) => task_errors += 1,
                    None => {}
                }
                break;
            }
            player = ready_rx.recv() => {
                let Some(index) = player else { break };
                let _ = ready.insert(index);
            }
            () = tokio::time::sleep_until(runtime.admit_until) => break,
        }
    }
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

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    // All errors are fixed codes; never serialize a grant, path, identity, raw session error,
    // or configuration into workflow logs/artifacts.
    let config = match load_config() {
        Ok(config) => config,
        Err(code) => {
            eprintln!("capacity driver: {code}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match run(config).await {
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
    fn distinguishes_bootstrap_unavailable_and_reports_only_enum_fields() {
        let wire = DevClientError::Session(SessionError::ServerProtocolError {
            code: FoundationProtocolError::SessionJoinUnavailable.code(),
            connection_trace: Some([19; 16]),
        });
        assert_eq!(admission_failure(&wire, false), ("game_bootstrap_join_unavailable", Some(1051)));
        assert_eq!(admission_failure(&wire, true), ("game_wire_refusal", Some(1051)));
        assert_eq!(entry_messages(&wire, false), (Some(MessageType::ProtocolError as u32), Some(MessageType::ServerAccepted as u32)));
        let unexpected = DevClientError::Session(SessionError::NotAdmitted(MessageType::ServerResumeAccepted));
        assert_eq!(
            entry_messages(&unexpected, false),
            (Some(MessageType::ServerResumeAccepted as u32), Some(MessageType::ServerAccepted as u32))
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
