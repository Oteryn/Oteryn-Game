//! Movement-only capacity driver for isolated full-stack qualification.
use oteryn_dev_client::{
    DevClientError, DevClientSession, JoinRequest, SessionError, connect_session_attempt,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection, StepDisposition};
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
const WARM_RETRY: Duration = Duration::from_secs(15);
const WARM_NO_PROGRESS: Duration = Duration::from_secs(600);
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
struct WarmupConfig {
    bundle_digest: String,
    interval_seconds: u64,
    lanes: Vec<[[i32; 3]; 2]>,
    #[serde(default)]
    parking_paths: Option<Vec<Vec<[i32; 3]>>>,
}

#[derive(Clone, Copy)]
struct WarmupLane {
    a: ActorPosition,
    b: ActorPosition,
    there: StepDirection,
    back: StepDirection,
}

impl WarmupLane {
    fn new([a, b]: [[i32; 3]; 2]) -> Option<Self> {
        fn point([x, y, floor]: [i32; 3]) -> Option<ActorPosition> {
            if x < 0 || y < 0 || !(0..=15).contains(&floor) {
                return None;
            }
            Some(ActorPosition { x, y, floor: i16::try_from(floor).ok()? })
        }
        let a = point(a)?;
        let b = point(b)?;
        if a.floor != b.floor {
            return None;
        }
        let (there, back) = match (b.x.checked_sub(a.x)?, b.y.checked_sub(a.y)?) {
            (1, 0) => (StepDirection::East, StepDirection::West),
            (-1, 0) => (StepDirection::West, StepDirection::East),
            (0, 1) => (StepDirection::South, StepDirection::North),
            (0, -1) => (StepDirection::North, StepDirection::South),
            _ => return None,
        };
        Some(Self { a, b, there, back })
    }

    fn next_step(self, at: ActorPosition) -> Option<(StepDirection, ActorPosition)> {
        if at == self.a {
            Some((self.there, self.b))
        } else if at == self.b {
            Some((self.back, self.a))
        } else {
            None
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RampConfig {
    world_id: String,
    channel_id: String,
    hold_seconds: u64,
    progress_directory: PathBuf,
    #[serde(default)]
    parking_canary: bool,
}

struct RuntimeRamp {
    world_id: [u8; 16],
    channel_id: [u8; 16],
    hold: Duration,
    progress_directory: PathBuf,
    thresholds: Vec<usize>,
}

#[derive(Clone, Copy, Serialize)]
struct RampMark {
    threshold: usize,
    held_seconds: u64,
    continuously_connected: usize,
    route_bound_snapshots: usize,
    fresh_probe_acks: usize,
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
    warmup: Option<WarmupConfig>,
    #[serde(default)]
    ramp: Option<RampConfig>,
    #[serde(default)]
    newhaven_entry_probe: bool,
    #[serde(default)]
    diagnostic_native_admission: bool,
    #[serde(default)]
    parking_pacing_diagnostics: bool,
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

type RouteStep = (StepDirection, ActorPosition);

struct RuntimeWarmup {
    digest: [u8; 32],
    cadence: Duration,
    lanes: Vec<WarmupLane>,
    parking_paths: Option<Vec<Vec<RouteStep>>>,
}

#[derive(Serialize)]
struct ParkedMark {
    index: usize,
    entry_steps: usize,
    approach_steps: usize,
    reciprocal_steps: usize,
    elapsed_ms: u64,
    remaining_enrollment_ms: u64,
}

struct Runtime {
    address: SocketAddr,
    server_name: String,
    ca: CertificateDer<'static>,
    pace: Duration,
    admit_until: Instant,
    warmup: Option<RuntimeWarmup>,
    ramp: Option<RuntimeRamp>,
    newhaven_entry_probe: bool,
    diagnostic_native_admission: bool,
    parking_pacing_diagnostics: bool,
}

#[derive(Clone, Copy)]
enum Gate {
    Waiting,
    RampHold { threshold: usize, until: Instant },
    RampDone,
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
    newhaven_entry_steps_verified: usize,
    accepted_step_latency_ms: Vec<f64>,
    server_pacing_ms: Vec<u32>,
    warmup_accepted_steps: usize,
    parking_players_verified: usize,
    parking_steps_verified: usize,
    clean_logout_count: usize,
    native_ramp_marks: Vec<RampMark>,
    native_ramp_failure: Option<&'static str>,
    players: Vec<PlayerReport>,
    passed: bool,
}

#[derive(Serialize)]
struct ParkingReply {
    step_index: usize,
    direction: &'static str,
    disposition: &'static str,
    latency_ms: u64,
    server_wait_ms: u32,
    previous_accepted_wait_ms: u32,
}

#[derive(Serialize)]
struct PlayerReport {
    index: usize,
    admitted: bool,
    wire_attempted: bool,
    completed_measurement: bool,
    newhaven_entry_steps_verified: usize,
    failure: Option<&'static str>,
    failure_wire_code: Option<u32>,
    failure_entry_message: Option<u32>,
    failure_expected_entry_message: Option<u32>,
    server_accepted_before_failure: bool,
    attempted_steps: usize,
    warmup_accepted_steps: usize,
    parking_steps_verified: usize,
    parked: bool,
    last_parking_reply: Option<ParkingReply>,
    clean_logout: bool,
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
            wire_attempted: false,
            completed_measurement: false,
            newhaven_entry_steps_verified: 0,
            failure: None,
            failure_wire_code: None,
            failure_entry_message: None,
            failure_expected_entry_message: None,
            server_accepted_before_failure: false,
            attempted_steps: 0,
            warmup_accepted_steps: 0,
            parking_steps_verified: 0,
            parked: false,
            last_parking_reply: None,
            clean_logout: false,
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

fn ramp_player_thresholds(count: usize, parking_canary: bool, parked_paths: bool) -> Option<Vec<usize>> {
    if parking_canary {
        return match (count, parked_paths) {
            (1, true) => Some(vec![1]),
            (2, true) => Some(vec![1, 2]),
            _ => None,
        };
    }
    let thresholds = [10, 20, 50, 100, 250];
    thresholds
        .contains(&count)
        .then(|| thresholds.into_iter().filter(|threshold| *threshold <= count).collect())
}

fn configured_ramp(config: &Config) -> Result<Option<RuntimeRamp>, &'static str> {
    let Some(ramp) = &config.ramp else { return Ok(None); };
    let parked_paths = config.warmup.as_ref().is_some_and(|warmup| warmup.parking_paths.is_some());
    let thresholds = ramp_player_thresholds(config.players.len(), ramp.parking_canary, parked_paths)
        .ok_or("unsupported_ramp_without_verified_warmup")?;
    if !(20..=120).contains(&ramp.hold_seconds)
        || (config.players.len() >= 100 && config.warmup.is_none())
    {
        return Err("unsupported_ramp_without_verified_warmup");
    }
    Ok(Some(RuntimeRamp {
        world_id: character_bytes(&ramp.world_id).ok_or("invalid_ramp_world")?,
        channel_id: character_bytes(&ramp.channel_id).ok_or("invalid_ramp_channel")?,
        hold: Duration::from_secs(ramp.hold_seconds),
        progress_directory: ramp.progress_directory.clone(),
        thresholds,
    }))
}

fn raw_position(at: ActorPosition) -> [i32; 3] {
    [at.x, at.y, i32::from(at.floor)]
}

fn configured_parking(
    paths: &[Vec<[i32; 3]>],
    lanes: &[WarmupLane],
) -> Result<Vec<Vec<RouteStep>>, &'static str> {
    if paths.len() != lanes.len() {
        return Err("parking_plan_count");
    }
    let mut previous_endpoints = BTreeSet::new();
    let mut result = Vec::with_capacity(paths.len());
    for (path, lane) in paths.iter().zip(lanes) {
        let start = raw_position(NEWHAVEN_LANDING);
        if path.is_empty()
            || path.len() > 350
            || path.last() != Some(&raw_position(lane.a))
            || lane.a.floor != NEWHAVEN_LANDING.floor
            || !((32506..=32634).contains(&lane.b.x) && (32405..=32522).contains(&lane.b.y))
            || raw_position(lane.b) == start
            || previous_endpoints.contains(&start)
            || previous_endpoints.contains(&raw_position(lane.a))
            || previous_endpoints.contains(&raw_position(lane.b))
        {
            return Err("parking_plan_lane_scope");
        }
        let mut current = start;
        let mut steps = Vec::with_capacity(path.len());
        let mut visited = BTreeSet::from([start]);
        for &next in path {
            if previous_endpoints.contains(&next)
                || !visited.insert(next)
                || next[2] != start[2]
                || !(32506..=32634).contains(&next[0])
                || !(32405..=32522).contains(&next[1])
            {
                return Err("parking_plan_scope_or_occupied");
            }
            let edge = WarmupLane::new([current, next]).ok_or("parking_plan_nonorthogonal_step")?;
            steps.push((edge.there, edge.b));
            current = next;
        }
        let _ = previous_endpoints.insert(raw_position(lane.a));
        let _ = previous_endpoints.insert(raw_position(lane.b));
        result.push(steps);
    }
    Ok(result)
}

fn configured_warmup(
    config: &Config,
) -> Result<Option<RuntimeWarmup>, &'static str> {
    let Some(warmup) = &config.warmup else { return Ok(None); };
    if warmup.lanes.len() != config.players.len()
        || !(60..=360).contains(&warmup.interval_seconds)
        || warmup.bundle_digest.len() != 64
        || !warmup.bundle_digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("invalid_warmup_manifest");
    }
    let mut digest = [0_u8; 32];
    for (field, pair) in digest.iter_mut().zip(warmup.bundle_digest.as_bytes().chunks_exact(2)) {
        let hex = std::str::from_utf8(pair).map_err(|_| "invalid_warmup_digest")?;
        *field = u8::from_str_radix(hex, 16).map_err(|_| "invalid_warmup_digest")?;
    }
    let lanes = warmup.lanes.iter().copied().map(WarmupLane::new)
        .collect::<Option<Vec<_>>>().ok_or("invalid_warmup_lane")?;
    let parking_paths = if let Some(paths) = &warmup.parking_paths {
        if digest != NEWHAVEN_BUNDLE || config.ramp.is_none() {
            return Err("parking_plan_unpinned");
        }
        Some(configured_parking(paths, &lanes)?)
    } else {
        None
    };
    Ok(Some(RuntimeWarmup {
        digest,
        cadence: Duration::from_secs(warmup.interval_seconds),
        lanes,
        parking_paths,
    }))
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
    if config.parking_pacing_diagnostics
        && (!config.ramp.as_ref().is_some_and(|ramp| ramp.parking_canary)
            || !config.warmup.as_ref().is_some_and(|warmup| warmup.parking_paths.is_some()))
    {
        return Err("parking_pacing_diagnostics_requires_canary");
    }
    if config.diagnostic_native_admission
        && (config.players.len() != 10
            || config.ramp.as_ref().is_none_or(|ramp| ramp.parking_canary)
            || config.warmup.is_some()
            || config.newhaven_entry_probe)
    {
        return Err("diagnostic_requires_ten_without_measurement");
    }
    if config.newhaven_entry_probe
        && (config.players.len() != 1 || config.ramp.is_some() || config.warmup.is_some())
    {
        return Err("newhaven_entry_probe_requires_one_player");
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

async fn warmup_step(
    session: &mut DevClientSession,
    digest: &[u8; 32],
    lane: WarmupLane,
) -> Result<bool, &'static str> {
    let at = session.world_spatial().actor_position;
    let (direction, expected) = lane.next_step(at).ok_or("warmup_actor_outside_lane")?;
    let map = session.session_mut().world_map_snapshot().ok_or("warmup_map_missing")?;
    if &map.header.bundle_digest != digest || map.header.origin != at
        || !map.tiles.iter().any(|tile| tile.position == expected && tile.ground_speed != 0)
    {
        return Err("warmup_map_lane_unverified");
    }
    let result = timeout_at(Instant::now() + STEP_TIMEOUT, session.step(direction)).await;
    match result {
        Ok(Ok(reply)) if accepted_movement(reply.status, reply.disposition) => {
            if session.world_spatial().actor_position != expected {
                return Err("warmup_unexpected_landing");
            }
            Ok(true)
        }
        Ok(Ok(_)) => Ok(false),
        Ok(Err(err)) if recoverable_refusal(&err) => Ok(false),
        Ok(Err(err)) if closed_connection(&err) => Err("pre_measurement_disconnect"),
        Ok(Err(_)) => Err("warmup_step_protocol"),
        Err(_) => Err("warmup_step_timeout"),
    }
}

async fn await_abort(gate: &mut watch::Receiver<Gate>) {
    let _ = gate.wait_for(|signal| matches!(signal, Gate::Abort)).await;
}

async fn wait_for_stage(
    session: &mut DevClientSession,
    gate: &mut watch::Receiver<Gate>,
    index: usize,
    ramp_proof: mpsc::Sender<(usize, usize)>,
    warmup: Option<(&[u8; 32], Duration, WarmupLane)>,
    accepted: &mut usize,
) -> Result<Option<Instant>, &'static str> {
    let mut confirmed = Instant::now();
    let mut next = warmup.map(|(_, cadence, _)| {
        confirmed + cadence + Duration::from_secs((index % 31) as u64)
    });
    let mut current_threshold = 0;
    let mut first_probe = 0;
    let mut fresh_probe = false;
    let mut reported = false;
    loop {
        let state = *gate.borrow_and_update();
        match state {
            Gate::Measure(end) => return Ok(Some(end)),
            Gate::RampDone => return Ok(None),
            Gate::Abort => return Err("stage_not_started"),
            Gate::RampHold { threshold, until } => {
                if index >= threshold {
                    return Err("ramp_unexpected_extra_player");
                }
                let probe = session.session_mut().last_flushed_liveness_probe_id();
                if current_threshold != threshold {
                    current_threshold = threshold;
                    first_probe = probe;
                    fresh_probe = false;
                    reported = false;
                } else if Instant::now() < until && probe > first_probe {
                    fresh_probe = true;
                }
                if Instant::now() >= until && !reported {
                    if !fresh_probe {
                        return Err("ramp_fresh_probe_missing");
                    }
                    ramp_proof.send((threshold, index)).await.map_err(|_| "stage_not_started")?;
                    reported = true;
                }
            }
            Gate::Waiting => {
                if let Some((digest, cadence, lane)) = warmup
                    && next.is_some_and(|due| Instant::now() >= due)
                {
                    if Instant::now().saturating_duration_since(confirmed) >= WARM_NO_PROGRESS {
                        return Err("warmup_no_committed_movement");
                    }
                    if warmup_step(session, digest, lane).await? {
                        *accepted += 1;
                        confirmed = Instant::now();
                        next = Some(confirmed + cadence);
                    } else {
                        next = Some(Instant::now() + WARM_RETRY);
                    }
                }
            }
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

// Exact stock one-player canary d1a535cb / Actions 50695670854.
const NEWHAVEN_ENTRY_PACE_FLOOR: Duration = Duration::from_millis(700);
const NEWHAVEN_BUNDLE: [u8; 32] = [
    0x40, 0x05, 0x34, 0xbe, 0xb7, 0xfd, 0xe4, 0xcf, 0x8a, 0xe9, 0x59, 0x3e, 0xd2, 0xa5, 0xe9, 0x0c,
    0x49, 0x09, 0xfc, 0x2d, 0x70, 0x1a, 0x22, 0x62, 0x47, 0xcc, 0xbd, 0xae, 0x62, 0x3d, 0xbf, 0x3e,
];
const NEWHAVEN_SPAWN: ActorPosition = ActorPosition { x: 32534, y: 32513, floor: 7 };
const NEWHAVEN_LANDING: ActorPosition = ActorPosition { x: 32544, y: 32515, floor: 7 };
const NEWHAVEN_ENTRY: [(StepDirection, ActorPosition); 5] = [
    (StepDirection::East, ActorPosition { x: 32535, y: 32513, floor: 7 }),
    (StepDirection::East, ActorPosition { x: 32536, y: 32513, floor: 7 }),
    (StepDirection::South, ActorPosition { x: 32536, y: 32514, floor: 7 }),
    (StepDirection::East, ActorPosition { x: 32537, y: 32514, floor: 7 }),
    // This is a regular east STEP onto the authored portal, not a teleport command.
    (StepDirection::East, NEWHAVEN_LANDING),
];

async fn probe_newhaven_entry(
    session: &mut DevClientSession,
    runtime: &Runtime,
    verified: &mut usize,
    deadline: Instant,
) -> Result<(), &'static str> {
    let map = session.session_mut().world_map_snapshot().ok_or("newhaven_entry_wrong_bundle")?;
    if map.header.bundle_digest != NEWHAVEN_BUNDLE || map.header.origin != NEWHAVEN_SPAWN {
        return Err("newhaven_entry_wrong_bundle");
    }
    if session.world_spatial().actor_position != NEWHAVEN_SPAWN {
        return Err("newhaven_entry_wrong_spawn");
    }
    for (direction, expected) in NEWHAVEN_ENTRY {
        let until = (Instant::now() + STEP_TIMEOUT).min(deadline);
        let reply = timeout_at(until, session.step(direction))
            .await.map_err(|_| "newhaven_entry_deadline")?
            .map_err(|_| "newhaven_entry_step_refused")?;
        if !accepted_movement(reply.status, reply.disposition) {
            return Err("newhaven_entry_step_refused");
        }
        if session.world_spatial().actor_position != expected {
            return Err("newhaven_entry_position_mismatch");
        }
        *verified += 1;
        let wait = runtime.pace.max(NEWHAVEN_ENTRY_PACE_FLOOR)
            .max(Duration::from_millis(u64::from(reply.step_wait_ms) + 25));
        timeout_at(deadline, session.service_liveness(wait))
            .await.map_err(|_| "newhaven_entry_deadline")?
            .map_err(|_| "newhaven_entry_liveness")?;
        let _ = session.take_events();
    }
    Ok(())
}

async fn approach_step(
    session: &mut DevClientSession,
    runtime: &Runtime,
    direction: StepDirection,
    expected: ActorPosition,
    deadline: Instant,
    report: &mut PlayerReport,
) -> Result<(), &'static str> {
    if Instant::now() >= deadline {
        return Err("parking_deadline");
    }
    let at = session.world_spatial().actor_position;
    let map = session.session_mut().world_map_snapshot().ok_or("parking_map_missing")?;
    if map.header.bundle_digest != NEWHAVEN_BUNDLE || map.header.origin != at
        || !map.tiles.iter().any(|tile| tile.position == expected && tile.ground_speed != 0)
    {
        return Err("parking_map_lane_unverified");
    }
    let began = Instant::now();
    let mut busy = false;
    let reply = timeout_at((began + STEP_TIMEOUT).min(deadline), session.step_with_busy(direction, &mut busy))
        .await.map_err(|_| "parking_deadline")?
        .map_err(|error| if closed_connection(&error) { "parking_disconnect" } else { "parking_step_error" })?;
    let disposition = if busy {
        "busy"
    } else {
        match reply.disposition {
            StepDisposition::Blocked => "blocked",
            StepDisposition::TooEarly => "too_early",
            StepDisposition::Rejected => "rejected",
            StepDisposition::Moved if reply.status == CommandStatus::Accepted => "accepted_moved",
            StepDisposition::Moved => "mismatched",
        }
    };
    if runtime.parking_pacing_diagnostics {
        let previous_accepted_wait_ms = report.last_parking_reply.as_ref()
            .map_or(0, |previous| previous.server_wait_ms);
        report.last_parking_reply = Some(ParkingReply {
            step_index: report.parking_steps_verified + 1,
            direction: match direction {
                StepDirection::North => "north",
                StepDirection::East => "east",
                StepDirection::South => "south",
                StepDirection::West => "west",
                _ => "invalid",
            },
            disposition,
            latency_ms: millis(began.elapsed()),
            server_wait_ms: reply.step_wait_ms,
            previous_accepted_wait_ms,
        });
    }
    if disposition != "accepted_moved" {
        return Err("parking_step_refused");
    }
    if runtime.parking_pacing_diagnostics && reply.step_wait_ms == 0 {
        return Err("parking_pacing_receipt_missing");
    }
    if session.world_spatial().actor_position != expected {
        return Err("parking_position_mismatch");
    }
    let pause = runtime.pace.max(Duration::from_millis(u64::from(reply.step_wait_ms) + 25));
    timeout_at(deadline, session.service_liveness(pause)).await.map_err(|_| "parking_deadline")?
        .map_err(|error| if closed_connection(&error) { "parking_disconnect" } else { "parking_liveness_error" })?;
    let _ = session.take_events();
    Ok(())
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

async fn park_player(
    session: &mut DevClientSession,
    runtime: &Runtime,
    index: usize,
    report: &mut PlayerReport,
) -> Result<(), &'static str> {
    let ramp = runtime.ramp.as_ref().ok_or("parking_ramp_missing")?;
    let warmup = runtime.warmup.as_ref().ok_or("parking_warmup_missing")?;
    let path = warmup.parking_paths.as_ref().and_then(|paths| paths.get(index))
        .ok_or("parking_plan_count")?;
    let lane = *warmup.lanes.get(index).ok_or("parking_plan_count")?;
    if index != 0 && !ramp.progress_directory.join(format!("parked-{}.json", index - 1)).is_file() {
        return Err("parking_transit_order_violation");
    }
    if runtime.parking_pacing_diagnostics && !session.selected_capabilities().contains(
        &oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    ) {
        return Err("parking_pacing_capability_missing");
    }
    let start = Instant::now();
    let deadline = (start + Duration::from_secs(path.len() as u64 + 25)).min(runtime.admit_until);
    probe_newhaven_entry(session, runtime, &mut report.newhaven_entry_steps_verified, deadline).await?;
    for &(direction, expected) in path {
        approach_step(session, runtime, direction, expected, deadline, report).await?;
        report.parking_steps_verified += 1;
    }
    for (direction, expected) in [(lane.there, lane.b), (lane.back, lane.a)] {
        approach_step(session, runtime, direction, expected, deadline, report).await?;
        report.parking_steps_verified += 1;
    }
    let mark = ParkedMark {
        index,
        entry_steps: report.newhaven_entry_steps_verified,
        approach_steps: path.len(),
        reciprocal_steps: 2,
        elapsed_ms: millis(start.elapsed()),
        remaining_enrollment_ms: millis(runtime.admit_until.saturating_duration_since(Instant::now())),
    };
    write_progress(&ramp.progress_directory, &format!("parked-{index}"), &mark)
        .map_err(|_| "parking_progress_write_failed")?;
    report.parked = true;
    Ok(())
}

async fn clean_ramp_logout(session: &mut DevClientSession, index: usize) -> bool {
    // Smooth only test-client cleanup load; keep live probes served while waiting.
    let wait = Duration::from_millis(150 * index as u64);
    if session.service_liveness(wait).await.is_err() {
        return false;
    }
    let _ = session.take_events();
    let deadline = Instant::now() + Duration::from_secs(75);
    loop {
        if Instant::now() >= deadline {
            return false;
        }
        let reply = match timeout_at(deadline, session.session_mut().logout()).await {
            Ok(Ok(reply)) => reply,
            _ => return false,
        };
        let pause = match reply.result {
            Some(LogoutResult::Accepted) => return reply.status == CommandStatus::Accepted,
            Some(LogoutResult::InFight { retry_after_ms }) => {
                Duration::from_millis(u64::from(retry_after_ms).max(100))
            }
            Some(LogoutResult::Busy) => Duration::from_millis(200),
            _ => return false,
        };
        let wait = pause.min(deadline.saturating_duration_since(Instant::now()));
        if wait.is_zero() || session.service_liveness(wait).await.is_err() {
            return false;
        }
        let _ = session.take_events();
    }
}

async fn player_task(
    index: usize,
    player: Player,
    runtime: Arc<Runtime>,
    ready: mpsc::Sender<usize>,
    ramp_proof: mpsc::Sender<(usize, usize)>,
    mut gate: watch::Receiver<Gate>,
) -> PlayerReport {
    let mut report = PlayerReport::new(index);
    let grant = tokio::select! {
        biased;
        () = await_abort(&mut gate) => return report.fail("stage_not_started"),
        grant = wait_for_grant(&player.grant_file, runtime.admit_until) => match grant {
            Ok(grant) => grant,
            Err(code) => return report.fail(code),
        },
    };
    report.wire_attempted = true;
    let join_end = (Instant::now() + JOIN_TIMEOUT).min(runtime.admit_until);
    let join = timeout_at(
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
    );
    let mut session = match tokio::select! {
        biased;
        () = await_abort(&mut gate) => return report.fail("stage_not_started"),
        result = join => result,
    } {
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
    if let Some(ramp) = &runtime.ramp
        && session.session_mut().admission_route() != Some((ramp.world_id, ramp.channel_id))
    {
        return report.fail("ramp_wrong_server_route");
    }
    report.admitted = true;
    if runtime.newhaven_entry_probe {
        return match probe_newhaven_entry(
            &mut session, &runtime, &mut report.newhaven_entry_steps_verified, runtime.admit_until,
        ).await {
            Ok(()) => report,
            Err(reason) => report.fail(reason),
        };
    }
    let parking = runtime.warmup.as_ref().is_some_and(|warmup| warmup.parking_paths.is_some());
    if parking && let Err(reason) = park_player(&mut session, &runtime, index, &mut report).await {
        return report.fail(reason);
    }
    if ready.send(index).await.is_err() {
        return report.fail("stage_not_started");
    }
    let warmup = runtime.warmup.as_ref().map(|warmup| {
        (&warmup.digest, warmup.cadence, warmup.lanes[index])
    });
    let end = match wait_for_stage(&mut session, &mut gate, index, ramp_proof, warmup,
                                   &mut report.warmup_accepted_steps).await {
        Ok(Some(end)) => end,
        Ok(None) => {
            if parking {
                report.clean_logout = clean_ramp_logout(&mut session, index).await;
                if !report.clean_logout {
                    return report.fail("parking_cleanup_logout_unconfirmed");
                }
            }
            return report;
        }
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

fn write_progress<T: Serialize>(directory: &Path, name: &str, mark: &T) -> Result<(), &'static str> {
    let temp = directory.join(format!("pending-{name}.json"));
    let target = directory.join(format!("{name}.json"));
    let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&temp)
        .map_err(|_| "ramp_progress_write_failed")?;
    serde_json::to_writer(&mut file, mark).map_err(|_| "ramp_progress_write_failed")?;
    file.flush().map_err(|_| "ramp_progress_write_failed")?;
    drop(file);
    fs::rename(&temp, &target).map_err(|_| "ramp_progress_write_failed")
}

async fn run(config: Config) -> Result<Report, &'static str> {
    let (ca, players) = prepare(&config)?;
    let warmup = configured_warmup(&config)?;
    let ramp = configured_ramp(&config)?;
    if warmup.is_some() && ramp.is_none() {
        return Err("warmup_only_supported_in_native_ramp");
    }
    let count = players.len();
    let runtime = Arc::new(Runtime {
        address: config.address,
        server_name: config.server_name,
        ca,
        pace: Duration::from_millis(config.step_delay_ms),
        admit_until: Instant::now() + Duration::from_secs(config.admission_timeout_seconds),
        ramp,
        warmup,
        newhaven_entry_probe: config.newhaven_entry_probe,
        diagnostic_native_admission: config.diagnostic_native_admission,
        parking_pacing_diagnostics: config.parking_pacing_diagnostics,
    });
    let (ready_tx, mut ready_rx) = mpsc::channel(count);
    let (ramp_tx, mut ramp_rx) = mpsc::channel(count);
    let (gate_tx, gate_rx) = watch::channel(Gate::Waiting);
    let mut tasks = JoinSet::new();
    for (index, player) in players.into_iter().enumerate() {
        let _ = tasks.spawn(player_task(
            index,
            player,
            runtime.clone(),
            ready_tx.clone(),
            ramp_tx.clone(),
            gate_rx.clone(),
        ));
    }
    drop(ready_tx);
    drop(ramp_tx);
    drop(gate_rx);
    let mut results = Vec::with_capacity(count);
    let mut ready = BTreeSet::new();
    let mut stage_started = false;
    let mut task_errors = 0;
    let ramp_mode = runtime.ramp.is_some();
    let mut ramp_marks = Vec::new();
    let mut ramp_failure = None;
    let thresholds = runtime.ramp.as_ref()
        .map_or_else(|| vec![count], |ramp| ramp.thresholds.clone());
    if runtime.diagnostic_native_admission {
        // Preserve the load from already admitted peers while attributing every
        // offered join. Unlike qualification, one refusal cannot stop the cohort.
        let mut resolved = BTreeSet::new();
        while resolved.len() + task_errors < count {
            tokio::select! {
                result = tasks.join_next(), if !tasks.is_empty() => match result {
                    Some(Ok(report)) => {
                        let _ = resolved.insert(report.index);
                        results.push(report);
                    }
                    Some(Err(_)) => task_errors += 1,
                    None => break,
                },
                player = ready_rx.recv() => {
                    let Some(index) = player else { break };
                    let _ = ready.insert(index);
                    let _ = resolved.insert(index);
                }
                () = tokio::time::sleep_until(runtime.admit_until) => break,
            }
        }
        let _ = gate_tx.send(Gate::RampDone);
    }
    'stages: for threshold in thresholds {
        if runtime.diagnostic_native_admission {
            break;
        }
        while ready.len() < threshold {
            tokio::select! {
                biased;
                result = tasks.join_next(), if !tasks.is_empty() => {
                    match result {
                        Some(Ok(report)) => { results.push(report); }
                        Some(Err(_)) => task_errors += 1,
                        None => {}
                    }
                    break 'stages;
                }
                player = ready_rx.recv() => {
                    let Some(index) = player else { break 'stages };
                    let _ = ready.insert(index);
                }
                () = tokio::time::sleep_until(runtime.admit_until) => break 'stages,
            }
        }
        if let Some(ramp) = &runtime.ramp {
            if !ready.iter().copied().eq(0..threshold) {
                ramp_failure = Some("ramp_native_prefix_mismatch");
                break;
            }
            let until = Instant::now() + ramp.hold;
            let _ = gate_tx.send(Gate::RampHold { threshold, until });
            let deadline = until + Duration::from_secs(3);
            let mut proof = BTreeSet::new();
            while proof.len() < threshold {
                tokio::select! {
                    biased;
                    result = tasks.join_next(), if !tasks.is_empty() => {
                        match result {
                            Some(Ok(report)) => { results.push(report); }
                            Some(Err(_)) => task_errors += 1,
                            None => {}
                        }
                        break 'stages;
                    }
                    item = ramp_rx.recv() => {
                        let Some((seen, index)) = item else { break 'stages; };
                        if seen != threshold || index >= threshold || !proof.insert(index) {
                            break 'stages;
                        }
                    }
                    () = tokio::time::sleep_until(deadline) => break 'stages,
                }
            }
            let mark = RampMark {
                threshold,
                held_seconds: ramp.hold.as_secs(),
                continuously_connected: proof.len(),
                route_bound_snapshots: ready.len(),
                fresh_probe_acks: proof.len(),
            };
            // Publish only after moving back to Waiting: enrollment for the next exact
            // prefix may begin as soon as the issuer sees the previous receipt.
            let _ = gate_tx.send(Gate::Waiting);
            if let Err(code) = write_progress(&ramp.progress_directory, &threshold.to_string(), &mark) {
                ramp_failure = Some(code);
                break;
            }
            ramp_marks.push(mark);
        }
    }
    let ramp_done = ramp_mode && ramp_marks.last().is_some_and(|mark| mark.threshold == count);
    if !runtime.diagnostic_native_admission && ramp_mode && !ramp_done && ramp_failure.is_none() {
        ramp_failure = Some("ramp_incomplete_live_cohort");
    }
    if runtime.diagnostic_native_admission {
        // The diagnostic deliberately has no qualification gate.
    } else if ramp_done {
        let _ = gate_tx.send(Gate::RampDone);
    } else if !ramp_mode && ready.len() == count && results.is_empty() && task_errors == 0 {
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
                Some("unexpected_disconnect" | "pre_measurement_disconnect" | "parking_disconnect")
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
    let newhaven_entry_steps_verified =
        results.iter().map(|player| player.newhaven_entry_steps_verified).sum();
    let passed = if runtime.diagnostic_native_admission {
        false
    } else if runtime.newhaven_entry_probe {
        admitted == 1 && task_errors == 0 && newhaven_entry_steps_verified == NEWHAVEN_ENTRY.len()
            && results.iter().all(|player| player.failure.is_none())
    } else if ramp_mode {
        ramp_done && admitted == count && task_errors == 0
            && results.iter().all(|player| player.failure.is_none())
    } else {
        stage_started && completed == count && accepted_steps_by_player.iter().all(|count| *count > 0)
    };
    Ok(Report {
        schema: 1,
        scenario: if runtime.diagnostic_native_admission {
            "native_admission_diagnostic"
        } else if runtime.newhaven_entry_probe {
            "newhaven_entry_probe"
        } else if ramp_mode {
            "native_login_ramp"
        } else {
            "movement"
        },
        target: count,
        admitted,
        min_concurrent_admitted: if ramp_mode {
            ramp_marks.last().map_or(0, |mark| mark.continuously_connected)
        } else if stage_started { completed } else { 0 },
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
        newhaven_entry_steps_verified,
        accepted_step_latency_ms,
        server_pacing_ms,
        warmup_accepted_steps: results.iter().map(|p| p.warmup_accepted_steps).sum(),
        parking_players_verified: results.iter().filter(|p| p.parked).count(),
        parking_steps_verified: results.iter().map(|p| p.parking_steps_verified).sum(),
        clean_logout_count: results.iter().filter(|p| p.clean_logout).count(),
        native_ramp_marks: ramp_marks,
        native_ramp_failure: ramp_failure,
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
    let config: Config = serde_json::from_slice(&data).map_err(|_| "invalid_config_json")?;
    if let Some(ramp) = &config.ramp
        && (path.parent().is_none_or(|parent| parent.join("ramp") != ramp.progress_directory)
            || !ramp.progress_directory.is_dir())
    {
        return Err("invalid_ramp_progress_directory");
    }
    Ok(config)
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
    fn small_parking_ramp_has_exact_nonempty_gates_and_requires_paths() {
        assert_eq!(ramp_player_thresholds(1, true, true), Some(vec![1]));
        assert_eq!(ramp_player_thresholds(2, true, true), Some(vec![1, 2]));
        assert_eq!(ramp_player_thresholds(2, true, false), None);
        assert_eq!(ramp_player_thresholds(2, false, true), None);
        assert_eq!(ramp_player_thresholds(10, true, true), None);
        assert_eq!(ramp_player_thresholds(20, false, false), Some(vec![10, 20]));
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
