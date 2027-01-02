//! `oteryn-game-server serve --config <path>`: the boot sequence of one
//! serving GameNode (OPS-NODE-BOOT-01 D3).
//!
//! The node holds only the runtime database credential. It registers exactly
//! one incarnation, establishes S2 custody, opens Character authority, waits
//! for the operator's assignment, binds, publishes readiness and then serves
//! gameplay, the Character bootstrap control socket and audit expiry until a
//! signal or the end of any loop. Events are single stderr lines without
//! secrets (D6).

mod analytics_spool;
use super::{
    boot_report::{self, Step},
    runtime_status::workers::{self, Worker},
    scheduler_diagnostics::pass,
};

mod audit_collector;
mod channel_boot;
mod channel_set;
mod content_preload;
mod house_auctions;
mod journal_worker;
mod public_house_catalogue;
mod qualification_fixture;
#[cfg(test)]
pub(crate) use qualification_fixture::{
    FIXTURE_ITEM_ENTRIES, FIXTURE_ITEM_QUANTITY, W11_BOSS_LEVEL, W11_BOSS_PROFILE,
    exercise_busy_spawn, fixture_build_spec, fixture_gear_claim, p04_delivery_weight_revision,
    reserve_p04_delivery_bag,
};
#[cfg(test)]
#[path = "serve/postgres_tests/readiness.rs"]
mod readiness_postgres_tests;
#[path = "recovery_locator.rs"]
mod recovery_locator;
mod supervision;
mod t94;
#[cfg(test)]
#[path = "serve/postgres_tests/two_channel_boot.rs"]
mod two_channel_boot_postgres_tests;
pub mod world_cutover;
mod world_reset;
#[cfg(test)]
pub(crate) use world_reset::recover_retiring;

use super::cancellation::first;
use super::config::NodeConfig;
use super::descriptor_facts::{MAX_PEM_BYTES, certificates, descriptor_facts};
use super::operator_files::{
    LaunchAuthorizationFile, S2AuthorizationFile, hex, hex_bytes, uuid_v7,
};
use super::secure_file::{self, FileClass, FileError, effective_uid};
use super::{StartupError, connect_root, read_file, uuid_text};
use crate::character_bootstrap_intent::{
    BootstrapVersion, IntentReadError, read_authenticated_intent,
};
use crate::character_recovery_fence::CharacterRecoveryStore;
use crate::content::native_gameplay::NativeGameplayInput;
use crate::content::{
    ContentActivationController, NativeEntryActivationError, NativeEntryActivationIssuance,
    NativeEntryContentPin, NodeBootQuiescence, activate_native_entry_room,
};
use crate::durability::admission_authority_guards::{
    AdmissionGuardStore, GuardPublicationDisposition,
};
use crate::durability::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority,
};
use crate::durability::character_command::{
    Classified, RetainedCreatePublisherStore, classify_intent,
};
use crate::durability::native_admission_source::{DescriptorRegistration, FreshStoreProvenance};
use crate::durability::runtime_scope_assignment::{
    AssignmentError, AssignmentState, BootstrapSecret, LaunchBinding, NodeIncarnationProof,
    RegistrationError, RuntimeScopeAssignment,
};
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    AdmissionAuthorityOwningPublisherV1, AdmissionAuthorityPublicationChangeV1,
    AdmissionAuthorityPublicationErrorV1, AdmissionAuthorityPublicationV1,
    AdmissionPublicationPreconditionV1, AdmissionPublicationPurposeV1,
    AdmissionPublicationSourceV1,
};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, NodeId, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};
use crate::gameplay_transport::{EvidenceUnavailable, FreshEvidenceSource};
use crate::native_admission_source::account_characters::{
    self, EpochFence, EpochFenceFile, MtlsSink, ProjectionDescriptor, Publisher,
};
use crate::native_admission_source::bazaar::transport as bazaar_transport;
use crate::native_admission_source::character_commands::{
    CommandDescriptor, Consumer, CreateSendability, Decider, Decision, Input, MtlsSource,
};
use crate::native_admission_source::descriptor::ProducerDescriptor;
use crate::native_admission_source::public_projections::{
    self, MtlsPublicSink, PublicProjectionDescriptor,
};
use crate::native_admission_source::recovery_locator::{MAX_COUNTER, RecoveryLocatorDescriptor};
use crate::native_admission_source::runtime_status::{
    RuntimeStatusDescriptor, SystemClock, certificate_key_conflicts, private_key_conflicts,
};
use crate::native_admission_source::{
    CHARACTER_BOOTSTRAP_INTENT_ISSUER, SourceError, TransientCapacity,
};
use crate::{GameplayListenerConfig, GameplaySeamOwners};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_entities::carrier::ActivationSpawnPoint;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_social::platform_streams::{StreamPuller, enabled_identity_paths};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::future::{Future, poll_fn};
use std::path::Path;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::Mutex;

pub(crate) mod bundle_npcs;
pub(crate) mod daily_world_changes;
#[cfg(test)]
mod seasonal_projections;

/// Registered protocol facts fixed by the build (D5).
const PROTOCOL_MAJOR: u64 = 1;
const TRANSPORT_PROFILE: u64 = 1;
/// Accepted clock uncertainty bound for readiness `source_observed_at` (D3).
const CLOCK_WAIT_BOUND_SECONDS: i64 = 5;
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(10 * 60);
const MAINTENANCE_POLL: Duration = Duration::from_secs(1);
const RETRY_BACKOFF_MAX: Duration = Duration::from_secs(5);
const ASSIGNMENT_POLL: Duration = Duration::from_secs(1);
const PENDING_RECONCILE_ATTEMPTS: u32 = 5;
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(10);
/// The share of [`SHUTDOWN_BUDGET`] the shutdown last-position write may take (CHAR-POSITION-1).
const LAST_POSITION_FLUSH_BUDGET: Duration = Duration::from_secs(3);
const AUDIT_INTERVAL: Duration = Duration::from_secs(60 * 60);
const AUDIT_BATCH: u16 = 64;
const AUDIT_RUN_CAP: u32 = 64;
/// The longest valid control line: `spawn <36-byte session> <key of at most 128 bytes>\n`
/// (172 bytes); `qualify` and operation ids are shorter. A longer line is refused unread.
const CONTROL_REQUEST_BYTES: usize = 6 + 36 + 1 + 128 + 1;
#[cfg(feature = "qualification-spawn")]
const FORGE_CONTROL_REQUEST_BYTES: usize =
    qualification_fixture::FORGE_SPAWN_PREFIX.len() + 36 + 1 + 128 + 12 + 12 + 7 + 13 + 1;
const CONTROL_DEADLINE: Duration = Duration::from_secs(30);
/// Allow two complete three-second source exchanges, plus backoff and S2 acceptance.
const BOOTSTRAP_SECURITY_WINDOW: Duration = Duration::from_secs(8);
const MAX_GAMEPLAY_KEY_BYTES: usize = 16 * 1024;

/// A boot failure; every variant exits non-zero with a distinct code.
#[derive(Debug)]
pub enum BootError {
    Startup(StartupError),
    Registration,
    SourceCustody(&'static str),
    CharacterAuthority,
    AssignmentWait,
    Bind(&'static str),
    Readiness(&'static str),
    ClockSkew,
    Serve,
    GameplayServe(crate::gameplay_transport::GameplayServeError),
    ContentActivation(&'static str),
    /// MAP-CUTOVER-1a: the configured world bundle failed a boot check.
    WorldBundle(crate::map::boot::BootRefusal),
    /// The loaded NPC catalogue is not the one the World bundle was compiled against.
    NpcCatalogueMismatch {
        bundle: String,
        loaded: String,
    },
    /// The World's RETIRING reset or active epoch names other content than this node serves.
    WorldEpochMismatch {
        epoch: u64,
        phase: &'static str,
        field: &'static str,
        expected: String,
        configured: String,
    },
}

oteryn_error_codes::error_kinds! {
    /// The registered code of each [`BootError`] variant.
    pub enum BootErrorKind {
        ConfigInvalid = (2001, "CONFIG_INVALID", InvalidInput, Terminal),
        DatabaseUnavailable = (2002, "BOOT_DATABASE_UNAVAILABLE", DependencyUnavailable, Retryable),
        RegistrationRejected = (2003, "BOOT_REGISTRATION_REJECTED", Conflict, Terminal),
        SourceCustodyFailed = (2004, "BOOT_SOURCE_CUSTODY_FAILED", InternalUnavailable, Terminal),
        CharacterAuthorityUnavailable = (2005, "BOOT_CHARACTER_AUTHORITY_UNAVAILABLE", DependencyUnavailable, Retryable),
        AssignmentWaitTimeout = (2006, "BOOT_ASSIGNMENT_WAIT_TIMEOUT", Timeout, Retryable),
        BindFailed = (2007, "BOOT_BIND_FAILED", DependencyUnavailable, Retryable),
        ReadinessFailed = (2008, "BOOT_READINESS_FAILED", DependencyUnavailable, Retryable),
        ClockSkew = (2009, "BOOT_CLOCK_SKEW", InternalUnavailable, Retryable),
        ServeConfigRejected = (2010, "BOOT_SERVE_CONFIG_REJECTED", InvalidInput, Terminal),
        ContentActivationRefused = (2011, "BOOT_CONTENT_ACTIVATION_REFUSED", Conflict, Terminal),
        WorldBundleRefused = (2012, "BOOT_WORLD_BUNDLE_REFUSED", InvalidInput, Terminal),
        SchemaMismatch = (2016, "BOOT_SCHEMA_MISMATCH", Conflict, Terminal),
        NpcCatalogueMismatch = (2017, "BOOT_NPC_CATALOGUE_MISMATCH", Conflict, Terminal),
        WorldEpochMismatch = (2018, "BOOT_WORLD_EPOCH_MISMATCH", Conflict, Terminal),
    }
}

oteryn_error_codes::error_kinds! {
    /// Node diagnostics codes that no [`BootError`] carries.
    pub enum LogKind {
        SpecInvalid = (2014, "LOG_SPEC_INVALID", InvalidInput, Terminal),
    }
}

impl BootError {
    /// The registered kind of this failure; the match has no wildcard arm.
    #[must_use]
    pub const fn kind(&self) -> BootErrorKind {
        match self {
            Self::Startup(StartupError::Database(_)) => BootErrorKind::DatabaseUnavailable,
            Self::Startup(StartupError::Schema(_)) => BootErrorKind::SchemaMismatch,
            Self::Startup(_) => BootErrorKind::ConfigInvalid,
            Self::Registration => BootErrorKind::RegistrationRejected,
            Self::SourceCustody(_) => BootErrorKind::SourceCustodyFailed,
            Self::CharacterAuthority => BootErrorKind::CharacterAuthorityUnavailable,
            Self::AssignmentWait => BootErrorKind::AssignmentWaitTimeout,
            Self::Bind(_) => BootErrorKind::BindFailed,
            Self::Readiness(_) => BootErrorKind::ReadinessFailed,
            Self::ClockSkew => BootErrorKind::ClockSkew,
            Self::Serve | Self::GameplayServe(_) => BootErrorKind::ServeConfigRejected,
            Self::ContentActivation(_) => BootErrorKind::ContentActivationRefused,
            Self::WorldBundle(_) => BootErrorKind::WorldBundleRefused,
            Self::NpcCatalogueMismatch { .. } => BootErrorKind::NpcCatalogueMismatch,
            Self::WorldEpochMismatch { .. } => BootErrorKind::WorldEpochMismatch,
        }
    }

    /// The registered code of this failure.
    #[must_use]
    pub const fn code(&self) -> oteryn_error_codes::ErrorCode {
        self.kind().code()
    }

    /// Closed process exit codes.
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Startup(StartupError::Database(_)) => 11,
            Self::Startup(StartupError::Schema(_)) => 22,
            Self::Startup(_) => 10,
            Self::Registration => 12,
            Self::SourceCustody(_) => 13,
            Self::CharacterAuthority => 14,
            Self::AssignmentWait => 15,
            Self::Bind(_) => 16,
            Self::Readiness(_) | Self::ClockSkew => 17,
            Self::Serve | Self::GameplayServe(_) => 18,
            Self::ContentActivation(_) => 19,
            Self::WorldBundle(_) => 20,
            // 21 belonged to the retired BOOT_WORLD_BUNDLE_UNSERVED.
            Self::NpcCatalogueMismatch { .. } => 23,
            Self::WorldEpochMismatch { .. } => 24,
        }
    }
}

impl std::fmt::Display for BootError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Startup(error) => write!(formatter, "{error}"),
            Self::Registration => formatter.write_str("registration rejected"),
            Self::SourceCustody(stage) => write!(formatter, "S2 custody failed at {stage}"),
            Self::CharacterAuthority => formatter.write_str("Character authority unavailable"),
            Self::AssignmentWait => formatter.write_str("no operator assignment within the wait"),
            Self::Bind(what) => write!(formatter, "bind failed: {what}"),
            Self::Readiness(stage) => write!(formatter, "readiness failed at {stage}"),
            Self::ClockSkew => formatter.write_str("clock skew beyond the uncertainty bound"),
            Self::Serve => formatter.write_str("gameplay listener configuration rejected"),
            Self::GameplayServe(error) => write!(formatter, "gameplay serving failed: {error}"),
            Self::ContentActivation(stage) => {
                write!(
                    formatter,
                    "native entry Content activation refused at {stage}"
                )
            }
            Self::WorldBundle(refusal) => write!(formatter, "world bundle refused: {refusal}"),
            Self::NpcCatalogueMismatch { bundle, loaded } => write!(
                formatter,
                "NPC catalogue mismatch: the world bundle was compiled against {bundle}, \
                 the loaded catalogue is {loaded}"
            ),
            Self::WorldEpochMismatch {
                epoch,
                phase,
                field,
                expected,
                configured,
            } => write!(
                formatter,
                "World epoch mismatch: the {phase} epoch {epoch} names {field} {expected}, this \
                 server has {configured}; start the matching server release, or move the World to \
                 this one with `oteryn-game-ops world-reset cutover`"
            ),
        }
    }
}

impl From<StartupError> for BootError {
    fn from(error: StartupError) -> Self {
        Self::Startup(error)
    }
}

static PROCESS_STARTED_AT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
pub(super) static BOOT_TRACE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static LAST_ERRORS: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<OpsError>>> =
    std::sync::OnceLock::new();
pub(super) const PROCESS: &str = "oteryn-game-server";

#[derive(Clone, serde::Serialize)]
struct OpsError {
    ts: u64,
    code: String,
    module: String,
    event: String,
    trace: Option<String>,
}

/// Write one leveled diagnostic line of `process` to stderr unless `OTERYN_LOG` drops it
/// (ERR-NODE-1). Warn, error and coded lines are always written.
pub fn emit(process: &str, line: &oteryn_error_codes::Line<'_>) {
    record_error(line);
    if oteryn_error_codes::filter().allows(line.level, line.module, line.code.is_some()) {
        let at = oteryn_error_codes::unix_ms();
        oteryn_error_codes::write_line(process, line, at);
        super::log_file::write(process, line, at);
    }
}

fn record_error(line: &oteryn_error_codes::Line<'_>) {
    super::metrics_exporter::record_error(line);
    if let Some(code) = line.code {
        let errors = LAST_ERRORS.get_or_init(Default::default);
        let mut errors = errors
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if errors.len() == 10 {
            errors.pop_front();
        }
        errors.push_back(OpsError {
            ts: oteryn_error_codes::unix_ms(),
            code: format!("E{:04}", code.number),
            module: line.module.to_owned(),
            event: line.event.to_owned(),
            trace: line.trace.map(str::to_owned),
        });
    }
}

pub(super) fn install_error_sink() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        oteryn_error_codes::install_observer(|line| {
            record_error(line);
            if oteryn_error_codes::filter().allows(line.level, line.module, line.code.is_some()) {
                super::log_file::write(PROCESS, line, oteryn_error_codes::unix_ms());
            }
        });
    });
}

/// Start of a game-server process, before anything else: mint the boot trace, install the
/// panic hook, read `OTERYN_LOG` once and write the `process_start` line. A malformed
/// `OTERYN_LOG` writes its coded line and returns the error; the caller exits.
pub fn begin_process(
    process: &'static str,
    version: &str,
    log_spec_code: oteryn_error_codes::ErrorCode,
) -> Result<String, oteryn_error_codes::LogSpecError> {
    use oteryn_error_codes::{Level, Line};
    install_error_sink();
    let trace = uuid_v7().ok().map(|bytes| uuid_text(&bytes));
    let build = oteryn_error_codes::build_id(version);
    oteryn_error_codes::install_panic_hook(process, build.clone(), trace.clone());
    if let Some(trace) = &trace {
        let _ = BOOT_TRACE.set(trace.clone());
    }
    // A non-UTF-8 value is lossy-decoded: U+FFFD is in no spec, so it takes the malformed path.
    let spec = std::env::var_os("OTERYN_LOG").map(|value| value.to_string_lossy().into_owned());
    let filtered = oteryn_error_codes::init_filter(spec.as_deref());
    let start = Line::new(Level::Info, "process", "process_start").build(&build);
    let started_at = oteryn_error_codes::unix_ms();
    PROCESS_STARTED_AT.get_or_init(|| started_at);
    // The first line of every process carries the build whatever the filter says.
    eprintln!(
        "{}",
        trace
            .as_deref()
            .map_or(start.clone(), |trace| start.clone().trace(trace))
            .render(process, started_at)
    );
    if let Err(error) = filtered {
        let detail = error.to_string();
        let mut line = Line::new(Level::Error, "process", "log_spec_invalid")
            .code(log_spec_code)
            .detail(&detail);
        if let Some(trace) = &trace {
            line = line.trace(trace);
        }
        emit(process, &line);
        return Err(error);
    }
    Ok(trace.unwrap_or_default())
}

/// The failure line of a one-shot tool: a registered SQLSTATE on the error's source chain gives
/// that code, any other error gives `default`, with the error text in `detail`.
pub fn tool_failure_line(
    process: &str,
    default: oteryn_error_codes::ErrorCode,
    error: &(dyn std::error::Error + 'static),
    trace: Option<&str>,
    ts_ms: u64,
) -> String {
    use oteryn_error_codes::{Level, Line};
    let code = crate::durability::sqlstate_codes::SqlstateKind::of_error(error)
        .map_or(default, |kind| kind.code());
    let detail = error.to_string();
    let mut line = Line::new(Level::Error, "tool", "failed")
        .code(code)
        .detail(&detail);
    if let Some(trace) = trace {
        line = line.trace(trace);
    }
    line.render(process, ts_ms)
}

/// Run a one-shot game-server tool: panic hook, `process_start`, `--version`, then `run`. A
/// failure writes exactly one coded line and exits 1.
pub fn run_tool(
    process: &'static str,
    version: &str,
    failure: oteryn_error_codes::ErrorCode,
    run: impl FnOnce() -> Result<(), Box<dyn std::error::Error>>,
) -> std::process::ExitCode {
    let Ok(trace) = begin_process(process, version, LogKind::SpecInvalid.code()) else {
        return std::process::ExitCode::from(2);
    };
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{process} {}", oteryn_error_codes::build_id(version));
        return std::process::ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "{}",
                tool_failure_line(
                    process,
                    failure,
                    error.as_ref(),
                    Some(trace.as_str()).filter(|trace| !trace.is_empty()),
                    oteryn_error_codes::unix_ms(),
                )
            );
            std::process::ExitCode::from(1)
        }
    }
}

/// The `boot_failed` line: the code and the free-text reason in `detail`.
pub fn boot_failed_line(
    process: &str,
    error: &BootError,
    trace: Option<&str>,
    ts_ms: u64,
) -> String {
    let detail = error.to_string();
    boot_failure(error, trace, &detail).render(process, ts_ms)
}

fn boot_failure<'a>(
    error: &BootError,
    trace: Option<&'a str>,
    detail: &'a str,
) -> oteryn_error_codes::Line<'a> {
    let mut line =
        oteryn_error_codes::Line::new(oteryn_error_codes::Level::Error, "node", "boot_failed")
            .code(error.code())
            .detail(detail);
    line.trace = trace;
    line
}

/// Write the `boot_failed` line for `error` (always written: it is coded).
pub fn report_boot_failure(error: &BootError) {
    emit(
        PROCESS,
        &boot_failure(
            error,
            BOOT_TRACE.get().map(String::as_str),
            &error.to_string(),
        ),
    );
}

/// One structured stderr event line (D6). Only non-secret values are passed: the
/// `event=<name>` token becomes the `event` field and the rest is `detail`.
pub(super) fn event(line: &str) {
    event_traced(line, BOOT_TRACE.get().map(String::as_str));
}

fn coded_event(line: &str, kind: BootErrorKind) {
    emit_event(line, BOOT_TRACE.get().map(String::as_str), Some(kind));
}

fn event_traced(line: &str, trace: Option<&str>) {
    emit_event(line, trace, None);
}

fn emit_event(line: &str, trace: Option<&str>, kind: Option<BootErrorKind>) {
    let (mut level, module, event, detail) = split_event(line);
    if kind.is_some() {
        level = oteryn_error_codes::Level::Warn;
    }
    let mut out = oteryn_error_codes::Line::new(level, module, event);
    if let Some(trace) = trace {
        out = out.trace(trace);
    }
    if !detail.is_empty() {
        out = out.detail(detail);
    }
    if let Some(kind) = kind {
        out = out.code(kind.code());
    }
    emit(PROCESS, &out);
}

/// `event=<name> rest` as level, module, event and detail.
fn split_event(line: &str) -> (oteryn_error_codes::Level, &'static str, &str, &str) {
    let (name, rest) = match line.strip_prefix("event=") {
        Some(tail) => tail.split_once(' ').unwrap_or((tail, "")),
        None => ("unnamed", line),
    };
    (oteryn_error_codes::Level::Info, "node", name, rest)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or(0)
}

/// PREM-WIRE-1 production composition (PREMIUM-ACTIVATION-0 §1.1-§1.2): the one Premium fence,
/// the system trusted clock, the durable latch and an optional operator activation record.
fn production_premium_reads(
    root: &DurabilityRoot,
    activation: Option<&super::config::PremiumActivationConfig>,
) -> crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator {
    use crate::gameplay_transport::spell_premium_coordinator::{
        PremiumActivation, SpellPremiumCoordinator, SystemTrustedClock,
    };
    SpellPremiumCoordinator::new(
        std::sync::Arc::default(),
        Some(std::sync::Arc::new(SystemTrustedClock)),
        activation.map(|record| PremiumActivation {
            activation_id: record.activation_id.clone(),
            switch_over_us: record.switch_over_us,
        }),
        Some(root.clone()),
    )
}

fn invalid(key: &'static str) -> BootError {
    BootError::Startup(StartupError::Invalid { key })
}

type ServiceProjectionMaterial = (
    crate::native_admission_source::character_services_projection::Descriptor,
    String,
    std::path::PathBuf,
);

#[doc(hidden)]
pub type CommandTransportMaterial = (
    CommandDescriptor,
    String,
    crate::durability::character_command::account_deletion::Config,
    bool,
    bool,
    bool,
    bool,
    bool,
    Option<ServiceProjectionMaterial>,
);

type BazaarTransportMaterial = (
    bazaar_transport::BazaarDescriptor,
    ProducerDescriptor,
    String,
    String,
    bool,
);

struct PreparedRecoveryLocator {
    descriptor: RecoveryLocatorDescriptor,
    leaf: CertificateDer<'static>,
}

impl PreparedRecoveryLocator {
    fn for_serving<'a>(
        self,
        cast: Option<&'a crate::gameplay_transport::cast::CastRuntimeConfig>,
        journal: Option<&'a journal_worker::PreparedJournal>,
        peers: impl IntoIterator<Item = &'a CertificateDer<'static>>,
    ) -> Result<RecoveryLocatorDescriptor, BootError> {
        let invalid_identity = || invalid("platform.recovery_locator.client_certificate_file");
        let own = leaf_spki(std::slice::from_ref(&self.leaf)).ok_or_else(invalid_identity)?;
        for peer in peers
            .into_iter()
            .chain(cast.map(|cast| cast.access.client_leaf()))
            .chain(journal.map(|journal| &journal.leaf))
        {
            let other = leaf_spki(std::slice::from_ref(peer)).ok_or_else(invalid_identity)?;
            if own == other {
                return Err(invalid_identity());
            }
        }
        Ok(self.descriptor)
    }
}

struct RuntimeReportingMaterial {
    status: std::sync::Arc<RuntimeStatusDescriptor>,
    epoch: u64,
    recovery_locator: std::sync::Mutex<Option<PreparedRecoveryLocator>>,
}

/// Everything read before any socket is bound (D1).
struct Material {
    config: NodeConfig,
    gameplay_chain: Vec<rustls::pki_types::CertificateDer<'static>>,
    gameplay_key: PrivateKeyDer<'static>,
    evidence: FreshEvidenceSource,
    intents: ProducerDescriptor,
    platform_client_leaves: Vec<CertificateDer<'static>>,
    store: Option<ProducerDescriptor>,
    prey_store_v2: Option<ProducerDescriptor>,
    coins: std::sync::Mutex<Option<[crate::native_admission_source::coins::CoinClient; 2]>>,
    /// Reporting credentials and their shared assignment epoch.
    runtime_status: Option<RuntimeReportingMaterial>,
    /// `ListCharactersForAccount` publisher: its identity, source authority
    /// and epoch fence; `None` disables it. Taken once by the serving loop.
    account_characters:
        std::sync::Mutex<Option<(ProjectionDescriptor, String, std::path::PathBuf)>>,
    /// Character-command consumer identity and source authority; `None`
    /// (the default) disables it. Taken once by the serving loop.
    character_commands: std::sync::Mutex<Option<CommandTransportMaterial>>,
    bazaar: std::sync::Mutex<Option<BazaarTransportMaterial>>,
    /// Public-projection publisher: its identity, source authority and epoch
    /// fence `F_pub`; `None` (absent or not enabled) disables it. Taken once
    /// by the serving loop.
    public_projections: std::sync::Mutex<
        Option<(
            PublicProjectionDescriptor,
            String,
            std::path::PathBuf,
            public_projections::v2::Activation,
        )>,
    >,
    world_event_outcomes: std::sync::Mutex<Option<t94::Material>>,
    descriptor: DescriptorRegistration,
    launch: LaunchAuthorizationFile,
    s2: Option<S2AuthorizationFile>,
    world: WorldId,
    channel: ChannelId,
    /// Further Channels of this World (`[[channels]]`).
    further: Vec<channel_set::FurtherChannel>,
}

fn private_key(key: &'static str, pem: &[u8]) -> Result<PrivateKeyDer<'static>, BootError> {
    PrivateKeyDer::from_pem_slice(pem).map_err(|_| invalid(key))
}

fn platform_client_leaf(
    chain: &[CertificateDer<'static>],
    key: &'static str,
) -> Result<CertificateDer<'static>, BootError> {
    chain.first().cloned().ok_or_else(|| invalid(key))
}

fn leaf_spki(chain: &[CertificateDer<'_>]) -> Option<Vec<u8>> {
    chain
        .first()
        .and_then(|leaf| rustls::server::ParsedCertificate::try_from(leaf).ok())
        .map(|parsed| parsed.subject_public_key_info().as_ref().to_vec())
}

pub fn store_client(
    store: &ProducerDescriptor,
) -> crate::native_admission_source::store::StoreClient {
    use crate::native_admission_source::store::{MtlsStoreTransport, StoreClient};
    StoreClient::new(
        Box::new(MtlsStoreTransport::new(store.clone())),
        store.source_authority().to_owned(),
    )
}
const STORE_CLIENT_CERTIFICATE: &str = "platform.store.client_certificate_file";
const PREY_STORE_CLIENT_CERTIFICATE: &str = "platform.prey_store_v2.client_certificate_file";

pub fn store_descriptor(
    config: &NodeConfig,
    endpoint: &(String, u16),
    roots: &[CertificateDer<'static>],
    gameplay_chain: &[CertificateDer<'static>],
    secret: impl Fn(&'static str, &Path, usize) -> Result<Vec<u8>, StartupError>,
) -> Result<(Option<ProducerDescriptor>, Option<CertificateDer<'static>>), BootError> {
    let Some(store) = &config.platform.store else {
        return Ok((None, None));
    };
    dedicated_store_descriptor(
        config,
        endpoint,
        roots,
        gameplay_chain,
        (STORE_CLIENT_CERTIFICATE, &store.client_certificate_file),
        ("platform.store.client_key_file", &store.client_key_file),
        "platform.store",
        secret,
    )
    .map(|(descriptor, leaf)| (Some(descriptor), Some(leaf)))
}

/// A Store client identity of its own: distinct from the listener and every other
/// Platform client identity. Returns the descriptor and its leaf certificate.
#[allow(clippy::too_many_arguments)] // each dedicated Store identity names its own certificate, key and config section
fn dedicated_store_descriptor(
    config: &NodeConfig,
    endpoint: &(String, u16),
    roots: &[CertificateDer<'static>],
    gameplay_chain: &[CertificateDer<'static>],
    certificate: (&'static str, &Path),
    key_file: (&'static str, &Path),
    section: &'static str,
    secret: impl Fn(&'static str, &Path, usize) -> Result<Vec<u8>, StartupError>,
) -> Result<(ProducerDescriptor, CertificateDer<'static>), BootError> {
    let platform = &config.platform;
    let read_chain = |key, path: &Path| {
        certificates(&secret(key, path, MAX_PEM_BYTES)?).map_err(|_| invalid(key))
    };
    let chain = read_chain(certificate.0, certificate.1)?;
    let leaf = platform_client_leaf(&chain, certificate.0)?;
    let key = private_key(
        key_file.0,
        &secret(key_file.0, key_file.1, MAX_GAMEPLAY_KEY_BYTES)?,
    )?;
    let own = webpki::EndEntityCert::try_from(chain.first().ok_or_else(|| invalid(section))?)
        .map_err(|_| invalid(section))?;
    let check_identity = |key, other: &[CertificateDer<'_>]| {
        let other = webpki::EndEntityCert::try_from(other.first().ok_or_else(|| invalid(key))?)
            .map_err(|_| invalid(key))?;
        if own.subject() == other.subject()
            || own.subject_public_key_info() == other.subject_public_key_info()
        {
            return Err(invalid(section));
        }
        Ok(())
    };
    check_identity("listener.certificate_chain_file", gameplay_chain)?;
    for (key, path) in platform_client_identity_paths(config)
        .into_iter()
        .filter(|(key, _)| *key != certificate.0)
    {
        check_identity(key, &read_chain(key, path)?)?;
    }
    for (key, path) in enabled_identity_paths(|key| std::env::var_os(key)) {
        check_identity(key, &read_chain(key, Path::new(&path))?)?;
    }
    ProducerDescriptor::new(
        platform.source_authority.clone(),
        endpoint.clone(),
        platform.peer_name.clone(),
        platform.peer_name.clone(),
        roots.to_vec(),
        chain,
        key,
    )
    .map(|descriptor| (descriptor, leaf))
    .map_err(|_| invalid(section))
}

/// The projection identity is its own, never the evidence or status one (§3); the
/// runtime-status chain is compared only when `[platform.runtime_status]` is configured.
fn projection_descriptor(
    endpoint: (String, u16),
    peer_name: String,
    roots: Vec<CertificateDer<'static>>,
    (chain, key): (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>),
    evidence: &[CertificateDer<'static>],
    status: Option<&[CertificateDer<'static>]>,
) -> Result<ProjectionDescriptor, BootError> {
    let others: Vec<&[CertificateDer<'static>]> = std::iter::once(evidence).chain(status).collect();
    ProjectionDescriptor::new(endpoint, peer_name, roots, chain, key, &others)
        .map_err(|_| invalid("platform.account_characters"))
}

/// Reads one listener identity: the certificate chain and the key that belongs to it.
fn listener_pair(
    (chain_key, chain_path): (&'static str, &Path),
    (key_key, key_path): (&'static str, &Path),
    owner: u32,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), BootError> {
    let pair_directory = chain_path
        .parent()
        .filter(|parent| Some(*parent) == key_path.parent())
        .map(|parent| {
            secure_file::open_listener_pair_directory(parent, owner).map_err(|error| {
                StartupError::File {
                    key: chain_key,
                    error,
                }
            })
        })
        .transpose()?;
    let listener_secret = |key: &'static str, path: &Path, max: usize| {
        let Some(directory) = &pair_directory else {
            return read_file(key, path, FileClass::Secret, owner, max);
        };
        path.file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or(FileError::InvalidPath)
            .and_then(|name| secure_file::read_in(directory, name, FileClass::Secret, owner, max))
            .map_err(|error| StartupError::File { key, error })
    };
    let gameplay_chain = certificates(&listener_secret(chain_key, chain_path, MAX_PEM_BYTES)?)
        .map_err(|_| invalid(chain_key))?;
    let gameplay_key = private_key(
        key_key,
        &listener_secret(key_key, key_path, MAX_GAMEPLAY_KEY_BYTES)?,
    )?;
    // The pair must form the served TLS configuration (D3 step 1), so a
    // mismatched chain and key fail before registration or readiness.
    crate::gameplay_transport::validate_gameplay_tls(&gameplay_chain, &gameplay_key)
        .map_err(|_| invalid(key_key))?;
    Ok((gameplay_chain, gameplay_key))
}

fn load(config_path: &Path) -> Result<Material, BootError> {
    let owner = effective_uid();
    let document = read_file(
        "--config",
        config_path,
        FileClass::Trusted,
        owner,
        super::config::MAX_CONFIG_BYTES,
    )?;
    let config = NodeConfig::parse(&document).map_err(|error| invalid(error.key))?;
    boot_report::revision(&config.readiness.content_revision);
    if let Some(path) = &config.diagnostic_log_file {
        super::log_file::configure(path, &config.scope.world_id, &config.scope.channel_id)
            .map_err(|_| BootError::Bind("diagnostic log file"))?;
        if let Some(at) = PROCESS_STARTED_AT.get() {
            let build = oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION"));
            let mut line = oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Info,
                "process",
                "process_start",
            )
            .build(&build);
            line.trace = BOOT_TRACE.get().map(String::as_str);
            super::log_file::write(PROCESS, &line, *at);
        }
    }
    let secret = |key: &'static str, path: &Path, max: usize| {
        read_file(key, path, FileClass::Secret, owner, max)
    };
    let (gameplay_chain, gameplay_key) = listener_pair(
        (
            "listener.certificate_chain_file",
            &config.listener.certificate_chain_file,
        ),
        (
            "listener.private_key_file",
            &config.listener.private_key_file,
        ),
        owner,
    )?;
    let platform = &config.platform;
    let roots = certificates(&secret(
        "platform.trust_roots_file",
        &platform.trust_roots_file,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("platform.trust_roots_file"))?;
    let client = certificates(&secret(
        "platform.client_certificate_file",
        &platform.client_certificate_file,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("platform.client_certificate_file"))?;
    let mut platform_client_leaves = vec![platform_client_leaf(
        &client,
        "platform.client_certificate_file",
    )?];
    let client_key = private_key(
        "platform.client_key_file",
        &secret(
            "platform.client_key_file",
            &platform.client_key_file,
            MAX_GAMEPLAY_KEY_BYTES,
        )?,
    )?;
    let endpoint = (platform.endpoint.ip().to_string(), platform.endpoint.port());
    // One channel, two authenticated namespaces: the S1 evidence authority
    // and the compiled Character intent issuer (D1).
    let evidence = ProducerDescriptor::new(
        platform.source_authority.clone(),
        endpoint.clone(),
        platform.peer_name.clone(),
        platform.peer_name.clone(),
        roots.clone(),
        client.clone(),
        client_key.clone_key(),
    )
    .map_err(|_| invalid("platform"))?;
    let mut runtime_status = match &platform.runtime_status {
        None => None,
        Some(status) => {
            let chain = certificates(&secret(
                "platform.runtime_status.client_certificate_file",
                &status.client_certificate_file,
                MAX_PEM_BYTES,
            )?)
            .map_err(|_| invalid("platform.runtime_status.client_certificate_file"))?;
            platform_client_leaves.push(platform_client_leaf(
                &chain,
                "platform.runtime_status.client_certificate_file",
            )?);
            let key = private_key(
                "platform.runtime_status.client_key_file",
                &secret(
                    "platform.runtime_status.client_key_file",
                    &status.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            // Its own identity, never the evidence one (contract §3).
            let descriptor = RuntimeStatusDescriptor::new(
                endpoint.clone(),
                platform.peer_name.clone(),
                roots.clone(),
                chain,
                key,
                &[&client],
            )
            .map_err(|_| invalid("platform.runtime_status"))?;
            Some(RuntimeReportingMaterial {
                status: std::sync::Arc::new(descriptor),
                epoch: status.assignment_epoch,
                recovery_locator: std::sync::Mutex::new(None),
            })
        }
    };
    let account_characters = match &platform.account_characters {
        None => None,
        Some(projection) => {
            let chain = certificates(&secret(
                "platform.account_characters.client_certificate_file",
                &projection.client_certificate_file,
                MAX_PEM_BYTES,
            )?)
            .map_err(|_| invalid("platform.account_characters.client_certificate_file"))?;
            platform_client_leaves.push(platform_client_leaf(
                &chain,
                "platform.account_characters.client_certificate_file",
            )?);
            let key = private_key(
                "platform.account_characters.client_key_file",
                &secret(
                    "platform.account_characters.client_key_file",
                    &projection.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            let status_chain = match &platform.runtime_status {
                None => None,
                Some(status) => Some(
                    certificates(&secret(
                        "platform.runtime_status.client_certificate_file",
                        &status.client_certificate_file,
                        MAX_PEM_BYTES,
                    )?)
                    .map_err(|_| invalid("platform.runtime_status.client_certificate_file"))?,
                ),
            };
            let descriptor = projection_descriptor(
                endpoint.clone(),
                platform.peer_name.clone(),
                roots.clone(),
                (chain, key),
                &client,
                status_chain.as_deref(),
            )?;
            Some((
                descriptor,
                projection.source_authority.clone(),
                projection.epoch_fence_file.clone(),
            ))
        }
    };
    let character_commands = match &platform.character_commands {
        None => None,
        Some(commands) => {
            let chain = |key: &'static str, path: &Path| {
                certificates(&secret(key, path, MAX_PEM_BYTES)?).map_err(|_| invalid(key))
            };
            let own = chain(
                "platform.character_commands.client_certificate_file",
                &commands.client_certificate_file,
            )?;
            platform_client_leaves.push(platform_client_leaf(
                &own,
                "platform.character_commands.client_certificate_file",
            )?);
            let key = private_key(
                "platform.character_commands.client_key_file",
                &secret(
                    "platform.character_commands.client_key_file",
                    &commands.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            let mut others = vec![client.clone()];
            if let Some(status) = &platform.runtime_status {
                others.push(chain(
                    "platform.runtime_status.client_certificate_file",
                    &status.client_certificate_file,
                )?);
            }
            if let Some(projection) = &platform.account_characters {
                others.push(chain(
                    "platform.account_characters.client_certificate_file",
                    &projection.client_certificate_file,
                )?);
            }
            let others: Vec<&[CertificateDer<'static>]> =
                others.iter().map(Vec::as_slice).collect();
            let descriptor = CommandDescriptor::new(
                endpoint.clone(),
                platform.peer_name.clone(),
                roots.clone(),
                own,
                key,
                &others,
            )
            .map_err(|_| invalid("platform.character_commands"))?;
            let services = if platform.services_v2_enabled {
                let services = platform
                    .character_services
                    .as_ref()
                    .ok_or_else(|| invalid("platform.character_services"))?;
                let own = chain(
                    "platform.character_services.client_certificate_file",
                    &services.client_certificate_file,
                )?;
                let key = private_key(
                    "platform.character_services.client_key_file",
                    &secret(
                        "platform.character_services.client_key_file",
                        &services.client_key_file,
                        MAX_GAMEPLAY_KEY_BYTES,
                    )?,
                )?;
                let mut other_chains = vec![client.clone(), gameplay_chain.clone()];
                let mut paths = vec![&commands.client_certificate_file];
                if let Some(v) = &platform.bootstrap_intents {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = &platform.runtime_status {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = &platform.account_characters {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = &platform.bazaar {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = platform.public_projections.as_ref().filter(|v| v.enabled) {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = platform.world_event_outcomes.as_ref().filter(|v| v.enabled) {
                    paths.push(&v.client_certificate_file);
                }
                if let Some(v) = config
                    .journal
                    .as_ref()
                    .filter(|_| config.game_journal_items_export_enabled)
                {
                    paths.push(&v.client_certificate_file);
                }
                for path in paths {
                    other_chains.push(chain(
                        "platform.character_services.identity_separation",
                        path,
                    )?);
                }
                for (_, path) in enabled_identity_paths(|key| std::env::var_os(key)) {
                    other_chains.push(chain(
                        "platform.character_services.identity_separation",
                        Path::new(&path),
                    )?);
                }
                let others: Vec<_> = other_chains.iter().map(Vec::as_slice).collect();
                platform_client_leaves.push(platform_client_leaf(
                    &own,
                    "platform.character_services.client_certificate_file",
                )?);
                let service_descriptor =
                    crate::native_admission_source::character_services_projection::Descriptor::new(
                        endpoint.clone(),
                        platform.peer_name.clone(),
                        roots.clone(),
                        own,
                        key,
                        &others,
                    )
                    .map_err(|_| invalid("platform.character_services.identity_separation"))?;
                Some((
                    service_descriptor,
                    services.source_authority.clone(),
                    services.epoch_fence_file.clone(),
                ))
            } else {
                None
            };
            Some((
                descriptor,
                commands.source_authority.clone(),
                commands.account_deletion.clone(),
                platform.services_v2_enabled,
                platform.world_transfer_receipts_enabled,
                platform.world_transfer_enabled,
                platform.world_transfer_recovery_enabled,
                platform.world_creation_policy_enabled,
                services,
            ))
        }
    };
    let bazaar = match &platform.bazaar {
        None => None,
        Some(bazaar) => {
            let chain = |key: &'static str, path: &Path| {
                certificates(&secret(key, path, MAX_PEM_BYTES)?).map_err(|_| invalid(key))
            };
            let own = chain(
                "platform.bazaar.client_certificate_file",
                &bazaar.client_certificate_file,
            )?;
            platform_client_leaves.push(platform_client_leaf(
                &own,
                "platform.bazaar.client_certificate_file",
            )?);
            let key = private_key(
                "platform.bazaar.client_key_file",
                &secret(
                    "platform.bazaar.client_key_file",
                    &bazaar.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            let Some((receipt, receipt_source, ..)) = &character_commands else {
                return Err(invalid("platform.bazaar.character_receipt_identity"));
            };
            let mut others = vec![client.clone()];
            if let Some(status) = &platform.runtime_status {
                others.push(chain(
                    "platform.runtime_status.client_certificate_file",
                    &status.client_certificate_file,
                )?);
            }
            if let Some(projection) = &platform.account_characters {
                others.push(chain(
                    "platform.account_characters.client_certificate_file",
                    &projection.client_certificate_file,
                )?);
            }
            if let Some(commands) = &platform.character_commands {
                others.push(chain(
                    "platform.character_commands.client_certificate_file",
                    &commands.client_certificate_file,
                )?);
            }
            if let Some(public) = platform.public_projections.as_ref().filter(|p| p.enabled) {
                others.push(chain(
                    "platform.public_projections.client_certificate_file",
                    &public.client_certificate_file,
                )?);
            }
            let others: Vec<&[CertificateDer<'static>]> =
                others.iter().map(Vec::as_slice).collect();
            let descriptor = bazaar_transport::BazaarDescriptor::new(
                endpoint.clone(),
                platform.peer_name.clone(),
                roots.clone(),
                own,
                key,
                &others,
            )
            .map_err(|_| invalid("platform.bazaar"))?;
            Some((
                descriptor,
                receipt.producer().clone(),
                bazaar.source_authority.clone(),
                receipt_source.clone(),
                bazaar.enabled,
            ))
        }
    };
    let public_projections = match &platform.public_projections {
        Some(public) if public.enabled => {
            let chain = |key: &'static str, path: &Path| {
                certificates(&secret(key, path, MAX_PEM_BYTES)?).map_err(|_| invalid(key))
            };
            let own = chain(
                "platform.public_projections.client_certificate_file",
                &public.client_certificate_file,
            )?;
            platform_client_leaves.push(platform_client_leaf(
                &own,
                "platform.public_projections.client_certificate_file",
            )?);
            let key = private_key(
                "platform.public_projections.client_key_file",
                &secret(
                    "platform.public_projections.client_key_file",
                    &public.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            // Its own identity, never one of the other purposes' (contract §3).
            let mut others = vec![client.clone()];
            if let Some(status) = &platform.runtime_status {
                others.push(chain(
                    "platform.runtime_status.client_certificate_file",
                    &status.client_certificate_file,
                )?);
            }
            if let Some(projection) = &platform.account_characters {
                others.push(chain(
                    "platform.account_characters.client_certificate_file",
                    &projection.client_certificate_file,
                )?);
            }
            if let Some(commands) = &platform.character_commands {
                others.push(chain(
                    "platform.character_commands.client_certificate_file",
                    &commands.client_certificate_file,
                )?);
            }
            let others: Vec<&[CertificateDer<'static>]> =
                others.iter().map(Vec::as_slice).collect();
            let descriptor = PublicProjectionDescriptor::new(
                endpoint.clone(),
                platform.peer_name.clone(),
                roots.clone(),
                own,
                key,
                &others,
            )
            .map_err(|_| invalid("platform.public_projections"))?;
            Some((
                descriptor,
                public.source_authority.clone(),
                public.epoch_fence_file.clone(),
                public_projections::v2::Activation {
                    character_skills: public.character_skills_enabled,
                    character_achievements: public.character_achievements_enabled,
                    character_equipment: public.character_equipment_enabled,
                    character_outfit: public.character_outfit_enabled,

                    character_online_sessions: public.character_online_sessions_enabled,
                    world_daily_kills: public.world_daily_kills_enabled,
                    world_daily: public.world_daily_enabled,
                },
            ))
        }
        _ => None,
    };
    let world_event_outcomes = t94::material(platform, endpoint.clone(), &roots, &client)?;
    let (intent_chain, intent_key) = match &platform.bootstrap_intents {
        None => (client.clone(), client_key),
        Some(intents) => {
            let chain = certificates(&secret(
                "platform.bootstrap_intents.client_certificate_file",
                &intents.client_certificate_file,
                MAX_PEM_BYTES,
            )?)
            .map_err(|_| invalid("platform.bootstrap_intents.client_certificate_file"))?;
            let key = private_key(
                "platform.bootstrap_intents.client_key_file",
                &secret(
                    "platform.bootstrap_intents.client_key_file",
                    &intents.client_key_file,
                    MAX_GAMEPLAY_KEY_BYTES,
                )?,
            )?;
            // Same issuer and compiled endpoint; refuse reuse of the evidence key.
            let own = leaf_spki(&chain).ok_or_else(|| invalid("platform.bootstrap_intents"))?;
            let evidence =
                leaf_spki(&client).ok_or_else(|| invalid("platform.bootstrap_intents"))?;
            if own == evidence {
                return Err(invalid("platform.bootstrap_intents"));
            }
            (chain, key)
        }
    };
    if platform.bootstrap_intents.is_some() {
        platform_client_leaves.push(platform_client_leaf(
            &intent_chain,
            "platform.bootstrap_intents.client_certificate_file",
        )?);
    }
    platform_client_leaves.extend(
        world_event_outcomes
            .iter()
            .filter_map(|material| material.client_leaf.clone()),
    );
    let (store, store_leaf) =
        store_descriptor(&config, &endpoint, &roots, &gameplay_chain, secret)?;
    let prey_store_v2 = platform
        .prey_store_v2
        .as_ref()
        .map(|prey| {
            dedicated_store_descriptor(
                &config,
                &endpoint,
                &roots,
                &gameplay_chain,
                (PREY_STORE_CLIENT_CERTIFICATE, &prey.client_certificate_file),
                (
                    "platform.prey_store_v2.client_key_file",
                    &prey.client_key_file,
                ),
                "platform.prey_store_v2",
                secret,
            )
        })
        .transpose()?
        .map(|(descriptor, leaf)| {
            platform_client_leaves.push(leaf);
            descriptor
        });
    platform_client_leaves.extend(store_leaf);
    let coins = crate::native_admission_source::coins::CoinClient::configured_pair()
        .map_err(|_| BootError::Serve)?;
    if let (Some(locator), Some(reporting)) = (&platform.recovery_locator, &mut runtime_status) {
        let started = tokio::time::Instant::now();
        match load_recovery_locator(
            &config,
            locator,
            &platform_client_leaves,
            &gameplay_chain,
            &roots,
            owner,
            coins.as_ref().and_then(|[client, _]| client.client_leaf()),
        ) {
            Ok(reporter) => {
                reporting.recovery_locator = std::sync::Mutex::new(Some(reporter));
            }
            Err(_) => log_locator_identity_error(&config, started),
        }
    }
    let further = {
        let locator = runtime_status.as_mut().and_then(|reporting| {
            reporting
                .recovery_locator
                .get_mut()
                .ok()
                .and_then(|prepared| prepared.as_ref())
                .map(|prepared| &prepared.leaf)
        });
        let leaves: Vec<_> = platform_client_leaves
            .iter()
            .chain(locator)
            .chain(coins.as_ref().and_then(|[client, _]| client.client_leaf()))
            .collect();
        config
            .channels
            .iter()
            .map(|channel| {
                channel_set::load(
                    &config,
                    channel,
                    (&gameplay_chain, &gameplay_key),
                    &leaves,
                    owner,
                )
            })
            .collect::<Result<Vec<_>, _>>()?
    };

    let intents = ProducerDescriptor::new(
        CHARACTER_BOOTSTRAP_INTENT_ISSUER.into(),
        endpoint,
        platform.peer_name.clone(),
        platform.peer_name.clone(),
        roots.clone(),
        intent_chain,
        intent_key,
    )
    .map_err(|_| invalid("platform"))?;
    let descriptor = DescriptorRegistration {
        revision: platform.descriptor_revision,
        facts: descriptor_facts(
            &platform.source_authority,
            platform.endpoint,
            &platform.peer_name,
            &roots,
            &client,
        ),
        installed_at: platform.installed_at,
    };
    let launch = LaunchAuthorizationFile::decode(&secret(
        "launch.authorization_file",
        &config.launch.authorization_file,
        super::operator_files::MAX_OPERATOR_FILE_BYTES,
    )?)
    .map_err(|_| invalid("launch.authorization_file"))?;
    let s2 = match &config.launch.s2_authorization_file {
        Some(path) => Some(
            S2AuthorizationFile::decode(&secret(
                "launch.s2_authorization_file",
                path,
                super::operator_files::MAX_OPERATOR_FILE_BYTES,
            )?)
            .map_err(|_| invalid("launch.s2_authorization_file"))?,
        ),
        None => None,
    };
    let world = WorldId::decode(
        &super::uuid_bytes(&config.scope.world_id).ok_or_else(|| invalid("scope.world_id"))?,
    )
    .map_err(|_| invalid("scope.world_id"))?;
    let channel = ChannelId::decode(
        &super::uuid_bytes(&config.scope.channel_id).ok_or_else(|| invalid("scope.channel_id"))?,
    )
    .map_err(|_| invalid("scope.channel_id"))?;
    Ok(Material {
        config,
        gameplay_chain,
        gameplay_key,
        store,
        prey_store_v2,
        coins: std::sync::Mutex::new(coins),
        evidence: FreshEvidenceSource::new(evidence),
        intents,
        platform_client_leaves,
        runtime_status,
        account_characters: std::sync::Mutex::new(account_characters),
        character_commands: std::sync::Mutex::new(character_commands),
        bazaar: std::sync::Mutex::new(bazaar),
        public_projections: std::sync::Mutex::new(public_projections),
        world_event_outcomes: std::sync::Mutex::new(world_event_outcomes),
        descriptor,
        launch,
        s2,
        world,
        channel,
        further,
    })
}

/// Why an operator resync did not complete.
#[derive(Debug)]
pub enum ResyncError {
    /// F is missing, malformed or unreadable; nothing was changed.
    FenceInvalid,
    /// The raised epoch would not be above F; rolled back.
    NotAboveFence {
        epoch: u64,
        fence: u64,
    },
    /// The function's epoch differs from the one predicted under the lock;
    /// rolled back.
    Unexpected,
    /// The raise committed but F could not be persisted; the publisher
    /// persists F itself before sending anything of the new epoch.
    FenceUnwritten {
        epoch: u64,
    },
    HolderBusy(crate::durability::HolderBusy),
    Durability(crate::durability::DurabilityError),
}

impl std::fmt::Display for ResyncError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FenceInvalid => formatter.write_str("epoch fence missing or malformed"),
            Self::NotAboveFence { epoch, fence } => {
                write!(formatter, "raised epoch {epoch} is not above fence {fence}")
            }
            Self::Unexpected => formatter.write_str("resync returned an unexpected epoch"),
            Self::FenceUnwritten { epoch } => {
                write!(
                    formatter,
                    "epoch {epoch} committed; epoch fence not written"
                )
            }
            Self::HolderBusy(_) => formatter.write_str("resync holder busy; retry the operation"),
            Self::Durability(error) => write!(formatter, "{error}"),
        }
    }
}

const RESYNC_TIMEOUTS: &str = "SELECT set_config('transaction_timeout', $1, true), \
     set_config('statement_timeout', $1, true), set_config('lock_timeout', $1, true)";
const RESYNC_LOCK: &str = "SELECT projection_epoch, \
     floor(extract(epoch FROM transaction_timestamp()) * 1000)::bigint AS now_ms \
     FROM game_character_account_projection_epoch FOR UPDATE";
const PUBLIC_RESYNC_LOCK: &str = "SELECT projection_epoch, \
     floor(extract(epoch FROM transaction_timestamp()) * 1000)::bigint AS now_ms \
     FROM game_public_projection_epoch FOR UPDATE";

/// `oteryn-game-ops projection resync`: re-enqueue every account in one
/// transaction (migration 0024). With `raise_epoch` the epoch row is locked
/// first and the raise is refused unless the new epoch is above F; F is
/// persisted after the commit. Returns the epoch.
pub async fn resync(
    root: &DurabilityRoot,
    raise_epoch: bool,
    fence: &mut impl EpochFence,
) -> Result<u64, ResyncError> {
    resync_projection(
        root,
        raise_epoch,
        fence,
        RESYNC_LOCK,
        ("SELECT game_character_account_projection_resync($1)", None),
    )
    .await
}

/// `oteryn-game-ops public-projection resync` (migration 0091): re-enqueue
/// one family (`all`, `highscores`, `character_profile` or `world_online`)
/// in one transaction, under `PUBPROJ-RESYNC-DEADLINE` rather than the
/// ordinary pass deadline (the node is stopped). An epoch raise covers every
/// family and follows the same fence rules against `F_pub`. Returns the epoch.
pub async fn public_resync(
    root: &DurabilityRoot,
    family: &str,
    raise_epoch: bool,
    fence: &mut impl EpochFence,
) -> Result<u64, ResyncError> {
    let _recovery = root.boot_pass_deadline(crate::durability::public_projections::RESYNC_DEADLINE);
    resync_projection(
        root,
        raise_epoch,
        fence,
        PUBLIC_RESYNC_LOCK,
        (
            "SELECT game_public_projection_resync($1, $2)",
            Some(family.to_owned()),
        ),
    )
    .await
}

/// One resync transaction: `lock` reads the epoch row `FOR UPDATE`; `call`
/// is the resync function, bound to the family (when it takes one) and the
/// raise choice.
async fn resync_projection(
    root: &DurabilityRoot,
    raise_epoch: bool,
    fence: &mut impl EpochFence,
    lock: &'static str,
    (call, family): (&'static str, Option<String>),
) -> Result<u64, ResyncError> {
    use crate::durability::DurabilityError;
    use sqlx::Row;
    let floor = if raise_epoch {
        Some(
            fence
                .read()
                .map_err(|account_characters::FenceUnusable| ResyncError::FenceInvalid)?,
        )
    } else {
        None
    };
    let pass = match root.checkout_semantic_pass().checkout_outcome() {
        CheckoutOutcome::Acquired(pass) => pass,
        CheckoutOutcome::Busy(busy) => return Err(ResyncError::HolderBusy(busy)),
        CheckoutOutcome::Failed(error) => return Err(ResyncError::Durability(error)),
    };
    let outcome = pass
        .run(move |holder, deadline| {
            Box::pin(async move {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let millis = u64::try_from(remaining.as_millis().max(1))
                    .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
                let mut tx = sqlx::Connection::begin(&mut **holder).await?;
                sqlx::query(RESYNC_TIMEOUTS)
                    .bind(format!("{millis}ms"))
                    .execute(&mut *tx)
                    .await?;
                let mut expected = None;
                if let Some(fence) = floor {
                    let row = sqlx::query(lock).fetch_one(&mut *tx).await?;
                    let current: i64 = row.try_get("projection_epoch")?;
                    let now_ms: i64 = row.try_get("now_ms")?;
                    match account_characters::raised_epoch(current, now_ms, fence) {
                        Some(epoch) => expected = Some(epoch),
                        None => {
                            tx.rollback().await?;
                            let epoch = current
                                .saturating_add(1)
                                .max(now_ms)
                                .try_into()
                                .unwrap_or(0);
                            return Ok(Err(ResyncError::NotAboveFence { epoch, fence }));
                        }
                    }
                }
                let mut query = sqlx::query_scalar(call);
                if let Some(family) = family {
                    query = query.bind(family);
                }
                let epoch: i64 = query.bind(floor.is_some()).fetch_one(&mut *tx).await?;
                let epoch = u64::try_from(epoch).ok();
                if epoch.is_none() || expected.is_some_and(|e| Some(e) != epoch) {
                    tx.rollback().await?;
                    return Ok(Err(ResyncError::Unexpected));
                }
                tx.commit()
                    .await
                    .map_err(DurabilityError::from_commit_error)?;
                Ok(epoch.ok_or(ResyncError::Unexpected))
            })
        })
        .await
        .map_err(ResyncError::Durability)?;
    let epoch = outcome?;
    if floor.is_some() {
        fence
            .persist(epoch)
            .map_err(|account_characters::FenceUnusable| ResyncError::FenceUnwritten { epoch })?;
    }
    Ok(epoch)
}

const PRIVILEGES: &str = "SELECT has_table_privilege('game_character_roots', 'SELECT') \
     AND has_table_privilege('game_character_account_projections', 'SELECT') \
     AND has_table_privilege('game_character_account_projection_epoch', 'SELECT') \
     AND has_table_privilege('game_character_account_projection_outbox', 'SELECT') \
     AND has_table_privilege('game_character_account_projection_outbox', 'DELETE')";

/// Whether the node's database role can read Character ownership and
/// acknowledge the outbox. A busy holder is not a privilege refusal.
pub async fn store_readable(root: &DurabilityRoot) -> CheckoutOutcome<bool> {
    probe_privileges(root, PRIVILEGES).await
}

async fn probe_privileges(root: &DurabilityRoot, query: &'static str) -> CheckoutOutcome<bool> {
    let pass = match root.checkout_semantic_pass().checkout_outcome() {
        CheckoutOutcome::Acquired(pass) => pass,
        CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
        CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
    };
    match pass
        .run(move |holder, _| {
            Box::pin(async move {
                Ok(sqlx::query_scalar::<_, bool>(query)
                    .fetch_one(&mut **holder)
                    .await?)
            })
        })
        .await
    {
        Ok(readable) => CheckoutOutcome::Acquired(readable),
        Err(error) => CheckoutOutcome::Failed(error),
    }
}

/// Repeat `probe` with bounded backoff while it has no answer; only a
/// definite answer ends the wait.
async fn await_answer(mut probe: impl AsyncFnMut() -> CheckoutOutcome<bool>) -> bool {
    let mut attempt = 0;
    loop {
        match probe().await {
            CheckoutOutcome::Acquired(readable) => return readable,
            CheckoutOutcome::Busy(_) => {}
            CheckoutOutcome::Failed(error) => event(&format!(
                "event=projection_privilege_probe_failed error={error}"
            )),
        }
        backoff(&mut attempt).await;
    }
}

/// The `ListCharactersForAccount` publisher until `stop`, under the
/// reconciled Character authority. It starts only when the node's database
/// role can read Character ownership; otherwise the refusal is logged and
/// Platform keeps refusing issuance for lack of a fresh watermark.
async fn account_characters_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    projection: Option<(ProjectionDescriptor, String, std::path::PathBuf)>,
    stop: &CancellationToken,
) {
    let Some((descriptor, source_authority, fence)) = projection else {
        return;
    };
    match first(
        await_answer(async || store_readable(root).await),
        stop.cancelled(),
    )
    .await
    {
        None => return,
        Some(false) => {
            event("event=account_characters_projection state=refused reason=privileges");
            return;
        }
        Some(true) => {}
    }
    event("event=account_characters_projection state=started");
    let publisher = Publisher::new(
        SystemClock::default(),
        crate::durability::account_characters_projection::AccountCharactersStore {
            root,
            authority,
        },
        MtlsSink::new(descriptor),
        EpochFenceFile::new(fence),
        source_authority,
        crate::durability::account_characters_projection::MAX_CHARACTER_TRANSACTION,
    );
    first(publisher.run(), stop.cancelled()).await;
}

const PUBLIC_PRIVILEGES: &str = "SELECT has_table_privilege('game_public_world_deaths', 'SELECT') \
     AND has_table_privilege('game_public_world_totals_heads', 'SELECT') \
     AND has_table_privilege('game_public_world_totals_samples', 'SELECT') \
     AND has_column_privilege('game_public_world_totals_samples', 'acked', 'UPDATE') \
     AND has_function_privilege('game_public_world_totals_sample(uuid)', 'EXECUTE') \
     AND has_table_privilege('game_character_roots', 'SELECT') \
     AND has_table_privilege('game_character_progression_state', 'SELECT') \
     AND has_table_privilege('game_character_build_state', 'SELECT') \
     AND has_table_privilege('game_durability_reconnect_sessions', 'SELECT') \
     AND has_table_privilege('game_public_projection_epoch', 'SELECT') \
     AND has_table_privilege('game_public_character_profiles', 'SELECT') \
     AND has_table_privilege('game_public_highscores', 'SELECT') \
     AND has_table_privilege('game_public_character_profile_outbox', 'SELECT') \
     AND has_table_privilege('game_public_character_profile_outbox', 'DELETE') \
     AND has_table_privilege('game_public_highscore_outbox', 'SELECT') \
     AND has_table_privilege('game_public_highscore_outbox', 'DELETE') \
     AND has_table_privilege('game_public_world_online', 'SELECT') \
     AND has_table_privilege('game_public_world_online', 'INSERT') \
     AND has_table_privilege('game_public_world_online', 'UPDATE')";

/// Whether the node's database role can read the public sources and
/// acknowledge the public outboxes. A busy holder is not a privilege refusal.
pub async fn public_store_readable(root: &DurabilityRoot) -> CheckoutOutcome<bool> {
    probe_privileges(root, PUBLIC_PRIVILEGES).await
}

/// The public-projection publisher until `stop`, under the reconciled
/// Character authority. Disabled unless configured and enabled; refused (and
/// logged) when the node's role lacks the privileges, so Platform keeps the
/// families stale and unserved.
// Insert in node/serve.rs; run beside audit_expiry_loop unconditionally from
// supervision (no Platform material or publication flag gate).
async fn online_statistics_retention_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    stop: &CancellationToken,
) {
    loop {
        match root.maintain_public_online_statistics(authority).await {
            Ok(changed) if changed > 0 => event(&format!(
                "event=statistics_retention family=character_online_sessions result=ok rows={changed}"
            )),
            Ok(_) => {}
            Err(_) => event(
                "event=statistics_retention family=character_online_sessions result=unavailable",
            ),
        }
        if first(tokio::time::sleep(Duration::from_secs(1)), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}

async fn public_projections_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    public: Option<(
        PublicProjectionDescriptor,
        String,
        std::path::PathBuf,
        public_projections::v2::Activation,
    )>,
    stop: &CancellationToken,
) {
    let Some((descriptor, source_authority, fence, activation)) = public else {
        return;
    };
    match first(
        await_answer(async || public_store_readable(root).await),
        stop.cancelled(),
    )
    .await
    {
        None => return,
        Some(false) => {
            event("event=public_projections state=refused reason=privileges");
            return;
        }
        Some(true) => {}
    }
    event("event=public_projections state=started");
    let mut publisher = public_projections::Publisher::new(
        SystemClock::default(),
        crate::durability::public_projections::PublicProjectionsStore { root, authority },
        MtlsPublicSink::new(descriptor).with_v2_activation(activation),
        EpochFenceFile::new(fence),
        source_authority,
        crate::durability::account_characters_projection::MAX_CHARACTER_TRANSACTION,
    );
    publisher.v2_activation = activation;
    first(publisher.run(), stop.cancelled()).await;
}

/// RANK-1 (HIGHSCORES0 §4): this World's highscore snapshot job for the serve lifetime. It
/// never gates serving and its end is not a shutdown reason. The job publishes under its own
/// group role (migration 0129) and schedules from durable database time, so a restart or a second
/// Channel of the World never publishes early. Category 10 reads the activated Achievement
/// catalogue. Category 11 is published only with an activated per-race Charm point source; none
/// exists yet (CHARM-6), so it is withheld and its query is `NOT_SUPPORTED`. Planned reset
/// cuts become due when the durable reset epoch activates after the drain.
async fn highscores_loop(
    root: &DurabilityRoot,
    world: crate::foundation::WorldId,
    achievements: &crate::achievement_catalogue::AchievementCatalogue,
    stop: &CancellationToken,
) {
    use crate::durability::highscore_snapshot::{SnapshotCatalogues, job::HighscoreWorldJob};
    let points: std::sync::Arc<dyn crate::durability::highscore_snapshot::AchievementPoints> =
        std::sync::Arc::new(achievements.clone());
    let Ok(catalogues) = SnapshotCatalogues::activated(points) else {
        event("event=highscores state=refused reason=catalogues");
        return;
    };
    let job = HighscoreWorldJob::new(std::sync::Arc::new(root.clone()), world, catalogues);
    let (_periodic_lifetime, receiver) = tokio::sync::mpsc::channel(1);
    event("event=highscores state=started");
    first(job.run(receiver), stop.cancelled()).await;
}

/// Both futures to completion on this task, retaining each child's ownership until both end.
/// Box before constructing the join future: nested joins otherwise embed every child in
/// each ancestor's state and debug poll temporaries, even when the outer node is boxed.
fn both(a: impl Future<Output = ()>, b: impl Future<Output = ()>) -> impl Future<Output = ()> {
    let mut a = Box::pin(a);
    let mut b = Box::pin(b);
    async move {
        let (mut a_done, mut b_done) = (false, false);
        poll_fn(|context| {
            if !a_done {
                a_done = a.as_mut().poll(context).is_ready();
            }
            if !b_done {
                b_done = b.as_mut().poll(context).is_ready();
            }
            if a_done && b_done {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// The Character Authority side of the command consumer: it refreshes the
/// account's security evidence of a decoded create, then decides under the
/// reconciled Character authority (contract §6).
struct CommandDecider<'a, 'r, 'c> {
    lifecycle_observed: bool,
    closure_epoch_fence: EpochFenceFile,
    deletion: crate::durability::character_command::account_deletion::Config,
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'r, 'c>,
    proof: &'a NodeIncarnationProof,
    evidence: &'a FreshEvidenceSource,
    deletion_cursor: Option<crate::durability::character_services::DeletionCursor>,
    source_authority: String,
}

/// Native node service decision boundary, including immutable receipt recovery.
pub async fn decide_character_service_for_node(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    evidence: &FreshEvidenceSource,
    source_authority: &str,
    entry: (&str, &str, u64),
    input: Input<'_>,
) -> Decision {
    if !crate::native_admission_source::character_commands::source_authority_valid(source_authority)
    {
        return Decision::Transient;
    }
    let (command, operation_id, source_revision) = entry;
    let prior = match root
        .replay_character_service(
            authority,
            proof,
            command,
            operation_id,
            source_revision,
            input,
        )
        .await
    {
        Ok(prior) => prior,
        Err(_) => return Decision::Transient,
    };
    if let Some(stored) = prior {
        return stored;
    }

    if !crate::native_admission_source::character_commands::character_service_command_enabled(
        command,
    ) {
        return root
            .decide_character_service(
                authority,
                proof,
                source_authority,
                (command, operation_id, source_revision),
                input,
            )
            .await;
    }

    let account = match input {
        Input::Intent(raw) => crate::native_admission_source::character_services_v2::CharacterCommandIntentV2::binding(raw)
            .ok()
            .and_then(|binding| binding.account_id),
        Input::ReadConflict => return Decision::Conflict,
        _ => None,
    };
    if let Some(account) = account
        && evidence
            .refresh_account(root, proof, &account)
            .await
            .is_err()
    {
        return Decision::Transient;
    }
    root.decide_character_service(
        authority,
        proof,
        source_authority,
        (command, operation_id, source_revision),
        input,
    )
    .await
}

impl Decider for CommandDecider<'_, '_, '_> {
    async fn reconcile_paid_world_transfer_receipt(
        &mut self,
        key: &crate::native_admission_source::character_commands::Key,
        input: Input<'_>,
        recover: bool,
    ) -> crate::native_admission_source::transfer_placement::WorldTransferReceiptEvidence {
        self.root
            .reconcile_paid_world_transfer_receipt(
                self.authority,
                self.proof,
                &self.source_authority,
                key,
                input,
                recover,
            )
            .await
    }

    async fn sendable_create(
        &mut self,
        operation_id: &str,
    ) -> Result<CreateSendability, crate::native_admission_source::SourceError> {
        self.root
            .sendable_create_receipt(
                self.authority,
                self.proof,
                &self.source_authority,
                operation_id,
            )
            .await
            .map_err(|_| crate::native_admission_source::SourceError::Unavailable)
    }

    async fn stop_retained_create_receipt(
        &mut self,
        operation_id: &str,
    ) -> Result<(), crate::native_admission_source::SourceError> {
        self.root
            .stop_retained_create_receipt(self.authority, self.proof, operation_id)
            .await
            .map_err(|_| {
                event(
                    "event=character_commands state=pending reason=retained_create_stop_dependency",
                );
                crate::native_admission_source::SourceError::Unavailable
            })
    }

    async fn stop_services_receipt(
        &mut self,
        operation: &str,
        receipt: &[u8],
    ) -> Result<(), crate::native_admission_source::SourceError> {
        self.root
            .stop_character_service_receipt(self.authority, self.proof, operation, receipt)
            .await
            .map_err(|_| crate::native_admission_source::SourceError::Unavailable)
    }

    async fn decide_world_transfer(
        &mut self,
        key: &crate::native_admission_source::character_commands::Key,
        input: Input<'_>,
    ) -> Decision {
        let account = match input {
            Input::Intent(raw) => {
                crate::native_admission_source::character_services_v2::CharacterCommandIntentV2::binding(raw)
                    .ok()
                    .and_then(|binding| binding.account_id)
            }
            _ => None,
        };
        let Some(account) = account else {
            return Decision::Transient;
        };
        if self
            .evidence
            .refresh_account(self.root, self.proof, &account)
            .await
            .is_err()
        {
            return Decision::Transient;
        }
        self.root
            .decide_world_transfer(
                self.authority,
                self.proof,
                &self.source_authority,
                (&key.operation_id, key.source_revision),
                input,
            )
            .await
    }

    async fn decide_services(
        &mut self,
        command: &str,
        operation_id: &str,
        source_revision: u64,
        input: Input<'_>,
    ) -> Decision {
        decide_character_service_for_node(
            self.root,
            self.authority,
            self.proof,
            self.evidence,
            &self.source_authority,
            (command, operation_id, source_revision),
            input,
        )
        .await
    }
    async fn maintain_services(&mut self, held: &std::collections::BTreeSet<String>) {
        match self
            .root
            .finalize_character_service_deletion_page(
                self.authority,
                self.proof,
                self.deletion_cursor.as_ref(),
                held,
            )
            .await
        {
            Ok(page) => {
                self.deletion_cursor = page.next;
                if page.failed != 0 {
                    event("event=character_services state=pending reason=finalization_dependency");
                }
            }
            Err(_) => event("event=character_services state=pending reason=finalization_scan"),
        }
    }

    async fn begin_closure_lifecycle_read(
        &mut self,
        request: &crate::native_admission_source::account_closure::LifecycleRequest,
    ) {
        self.lifecycle_observed = false;
        let _ = self
            .root
            .invalidate_account_closure_lifecycle(
                self.authority,
                self.proof,
                &request.account_id,
                &request.termination_id,
            )
            .await;
    }

    async fn quarantine_closure_publication(
        &mut self,
        p: &crate::native_admission_source::account_closure::Publication,
    ) {
        let _ = self
            .root
            .quarantine_account_closure_publication(self.authority, self.proof, p)
            .await;
    }

    fn lifecycle_recovery_generation(&self) -> Option<u64> {
        if !self.deletion.enabled || self.deletion.lifecycle_source!=crate::durability::character_command::account_deletion::LifecycleSource::PlatformPull {return None;}
        self.authority
            .record_for(self.root)
            .ok()
            .map(|r| r.recovery_generation)
    }
    async fn observe_closure_lifecycle(
        &mut self,
        request: &crate::native_admission_source::account_closure::LifecycleRequest,
        raw: &[u8],
    ) {
        self.lifecycle_observed = self
            .root
            .observe_account_closure_lifecycle(self.authority, self.proof, request, raw)
            .await
            .is_ok();
    }

    async fn next_closure_publication(
        &mut self,
    ) -> Option<crate::native_admission_source::account_closure::Publication> {
        // Pending jobs and outboxes survive disabling. Never erase or release them.
        use crate::native_admission_source::account_characters::EpochFence;
        let publication = self
            .root
            .next_account_closure_publication(self.authority, self.proof, &self.source_authority)
            .await
            .ok()
            .flatten()?;
        if publication.operation!=crate::native_admission_source::descriptor::Operation::PublishAccountClosureCommandReceiptV2 {
            let body:serde_json::Value=serde_json::from_str(&publication.body).ok()?;
            let epoch=body["projection_epoch"].as_str().and_then(crate::native_admission_source::character_commands::counter)?;
            let floor=self.closure_epoch_fence.read().ok()?;
            if epoch<floor {event("event=account_closure state=pending reason=epoch_resync");return None;}
            if epoch>floor {self.closure_epoch_fence.persist(epoch).ok()?;}
        }
        Some(publication)
    }
    async fn acknowledge_closure_publication(
        &mut self,
        p: &crate::native_admission_source::account_closure::Publication,
    ) {
        let _ = self
            .root
            .acknowledge_account_closure(self.authority, self.proof, None, Some(p))
            .await;
    }
    async fn acknowledge_receipt(&mut self, command: &str, operation: &str) {
        if crate::native_admission_source::character_commands::account_deletion_command(command) {
            let _ = self
                .root
                .acknowledge_account_closure(self.authority, self.proof, Some(operation), None)
                .await;
        }
    }

    async fn decide(&mut self, command: &str, operation_id: &str, input: Input<'_>) -> Decision {
        let refresh_account = match input {
            Input::Intent(raw) => match classify_intent(raw, command, operation_id) {
                Classified::Create(intent) => Some(uuid_text(&intent.account_id)),
                _ => crate::durability::bazaar::decode_transfer(raw, operation_id)
                    .map(|intent| intent.to_account_id.as_str().to_owned())
                    .or_else(|| {
                        if !self.deletion.enabled {
                            return None;
                        }
                        crate::durability::character_command::account_deletion::decode(
                            raw,
                            command,
                            operation_id,
                        )
                        .ok()
                        .map(|intent| intent.account_id)
                    }),
            },
            _ => None,
        };
        if let Some(account) = refresh_account {
            // A failed refresh leaves the evidence stale; the decision then
            // reads it as unknown and stays transient until the intent expires.
            let started = std::time::Instant::now();
            match self
                .evidence
                .refresh_account(self.root, self.proof, &account)
                .await
            {
                Ok(()) => event(&format!(
                    "event=character_commands operation=refresh command={command} result=accepted elapsed_ms={}",
                    started.elapsed().as_millis()
                )),
                Err(unavailable) => event(&format!(
                    "event=character_commands operation=refresh command={command} result=unavailable {unavailable} elapsed_ms={}",
                    started.elapsed().as_millis()
                )),
            }
        }
        let mut deletion = self.deletion.clone();
        if deletion.lifecycle_source
            == crate::durability::character_command::account_deletion::LifecycleSource::PlatformPull
            && !self.lifecycle_observed
        {
            deletion.lifecycle_source =
                crate::durability::character_command::account_deletion::LifecycleSource::Pending;
        }
        self.root
            .decide_character_command_configured(
                self.authority,
                self.proof,
                &self.source_authority,
                (command, operation_id),
                input,
                &deletion,
            )
            .await
    }
}

/// The World creation policies that Game holds, as the publisher reads them.
struct CreationPolicies<'a> {
    root: &'a DurabilityRoot,
}

impl crate::native_admission_source::creation_policy::Policies for CreationPolicies<'_> {
    async fn current(
        &mut self,
    ) -> Option<Vec<crate::native_admission_source::creation_policy::Policy>> {
        let held = self.root.world_creation_policies().await.ok()?;
        Some(
            held.into_iter()
                .map(
                    |policy| crate::native_admission_source::creation_policy::Policy {
                        world_id: super::uuid_text(policy.world_id.as_bytes()),
                        vocation_at_creation: policy.vocation_at_creation.token(),
                        policy_revision: policy.policy_revision,
                    },
                )
                .collect(),
        )
    }

    async fn raise(&mut self, world_id: &str, held: u64) -> bool {
        let Some(world) = super::uuid_bytes(world_id)
            .and_then(|bytes| crate::domain::WorldId::from_bytes(bytes).ok())
        else {
            return false;
        };
        self.root
            .raise_world_creation_policy(world, held)
            .await
            .is_ok()
    }
}

/// The character-command consumer until `stop`; configured only by an explicit
/// `[platform.character_commands]` section, so disabled by default.
#[doc(hidden)]
pub async fn character_commands_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    evidence: &FreshEvidenceSource,
    commands: Option<CommandTransportMaterial>,
    stop: &CancellationToken,
) {
    let Some((
        descriptor,
        source_authority,
        deletion,
        services_enabled,
        world_transfer_receipts_enabled,
        world_transfer_enabled,
        world_transfer_recovery_enabled,
        world_creation_policy_enabled,
        services,
    )) = commands
    else {
        return;
    };
    event("event=character_commands state=started");
    let make_decider = || CommandDecider {
        lifecycle_observed: false,
        closure_epoch_fence: EpochFenceFile::new(deletion.epoch_fence_file.clone()),
        deletion: deletion.clone(),
        root,
        authority,
        proof,
        evidence,
        deletion_cursor: None,
        source_authority: source_authority.clone(),
    };
    let publisher =
        crate::native_admission_source::character_commands::run_account_closure_publications(
            SystemClock::default(),
            MtlsSource::new(descriptor.clone()),
            make_decider(),
            event,
        );
    let descriptor_for_policies = descriptor.clone();
    let creation_policy_publisher = async {
        if world_creation_policy_enabled {
            crate::native_admission_source::creation_policy::run_publications(
                SystemClock::default(),
                MtlsSource::new(descriptor_for_policies),
                CreationPolicies { root },
                &source_authority,
                event,
            )
            .await;
        }
    };
    let descriptor_for_retained = descriptor.clone();
    let retained_create_publisher = async {
        match RetainedCreatePublisherStore::new(root, authority, proof, &source_authority) {
            Ok(store) => {
                crate::native_admission_source::character_commands::run_retained_create_publications(
                    SystemClock::default(),
                    MtlsSource::new(descriptor_for_retained),
                    store,
                    event,
                ).await;
            }
            Err(_) => event("event=character_commands alarm=retained_create_holder_unavailable"),
        }
    };
    let consumer = Consumer::new(
        SystemClock::default(),
        MtlsSource::new(descriptor),
        make_decider(),
        source_authority.clone(),
        event,
    )
    .with_services(services_enabled)
    .with_world_transfer_receipts(world_transfer_receipts_enabled)
    .with_world_transfer(world_transfer_enabled)
    .with_world_transfer_recovery(world_transfer_recovery_enabled);
    let delivery = async {
        if let Some((descriptor, source, fence)) = services {
            crate::native_admission_source::character_services_projection::Publisher::new(
                SystemClock::default(),
                crate::durability::character_services_projection::CharacterServicesStore {
                    root,
                    authority,
                    proof,
                },
                crate::native_admission_source::character_services_projection::MtlsPeer::new(
                    descriptor,
                ),
                EpochFenceFile::new(fence),
                source,
                crate::durability::account_characters_projection::MAX_CHARACTER_TRANSACTION,
            )
            .run()
            .await;
        }
    };
    first(
        both(
            both(consumer.run(), publisher),
            both(
                delivery,
                both(retained_create_publisher, creation_policy_publisher),
            ),
        ),
        stop.cancelled(),
    )
    .await;
}

/// One bounded owner reconciliation per cadence, independent of Platform reachability.
async fn account_closure_offline_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    runtime: &Mutex<ChannelRuntimeV1>,
    scope: (crate::foundation::WorldId, crate::foundation::ChannelId),
    stop: &CancellationToken,
) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if first(tick.tick(), stop.cancelled()).await.is_none() {
            return;
        }
        if let Ok(sessions) = root
            .next_account_closure_terminal(
                authority,
                proof,
                (*scope.0.as_bytes(), *scope.1.as_bytes()),
            )
            .await
        {
            for (session, scope) in sessions {
                let Ok(session) = crate::foundation::GameSessionId::decode(&session) else {
                    continue;
                };
                let absent = {
                    let runtime = runtime.lock().await;
                    runtime
                        .prove_player_session_absent_in(session, scope)
                        .ok()
                        .flatten()
                };
                if let Some(absent) = absent {
                    let _ = root
                        .acknowledge_account_closure_offline(authority, proof, absent)
                        .await;
                    break;
                }
            }
        }
    }
}

/// Production dispatch boundary after fresh-evidence refresh. Keeping it
/// explicit also lets qualification drive the actual durable caller.
pub(crate) async fn dispatch_bazaar_intent(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    receipt_source: &str,
    command: &str,
    operation: &str,
    raw: &[u8],
) -> Decision {
    root.decide_bazaar_command(authority, proof, receipt_source, command, operation, raw)
        .await
}

/// The production snapshot boundary uses the authority's own batch bound.
pub(crate) async fn snapshot_bazaar_transport(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    source: &str,
    enabled: bool,
) -> Result<bazaar_transport::TransportBatch, crate::native_admission_source::SourceError> {
    let mut batch = root
        .bazaar_transport_snapshot(
            authority,
            proof,
            source,
            crate::durability::bazaar::TRANSPORT_BATCH_LIMIT,
        )
        .await
        .map_err(|_| crate::native_admission_source::SourceError::Unavailable)?;
    batch.enabled &= enabled;
    Ok(batch)
}

struct BazaarAuthority<'a, 'r, 's> {
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'r, 's>,
    proof: &'a NodeIncarnationProof,
    evidence: &'a FreshEvidenceSource,
    source: String,
    receipt_source: String,
    enabled: bool,
}
impl bazaar_transport::Authority for BazaarAuthority<'_, '_, '_> {
    async fn decide(&mut self, command: &str, operation: &str, raw: &[u8]) -> Decision {
        if !self.enabled {
            return Decision::Transient;
        }
        let value = serde_json::from_slice::<serde_json::Value>(raw).ok();
        let mut accounts = std::collections::BTreeSet::new();
        for key in ["seller_account_id", "buyer_account_id"] {
            if let Some(account) = value
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(serde_json::Value::as_str)
                && crate::native_admission_source::character_commands::uuid_v7(account)
            {
                accounts.insert(account);
            }
        }
        for account in accounts {
            // Without fresh evidence the decision reads the account as unknown.
            let _ = self
                .evidence
                .refresh_account(self.root, self.proof, account)
                .await;
        }
        dispatch_bazaar_intent(
            self.root,
            self.authority,
            self.proof,
            &self.receipt_source,
            command,
            operation,
            raw,
        )
        .await
    }
    async fn read_failure(&mut self, command: &str, operation: &str, input: Input<'_>) -> Decision {
        if !self.enabled {
            return Decision::Transient;
        }
        self.root
            .decide_bazaar_input(
                self.authority,
                self.proof,
                &self.receipt_source,
                command,
                operation,
                input,
            )
            .await
    }
    async fn snapshot(
        &mut self,
    ) -> Result<bazaar_transport::TransportBatch, crate::native_admission_source::SourceError> {
        snapshot_bazaar_transport(
            self.root,
            self.authority,
            self.proof,
            &self.source,
            self.enabled,
        )
        .await
    }
    async fn acknowledge(
        &mut self,
        key: bazaar_transport::DeliveryKey,
        digest: [u8; 32],
        status: u16,
    ) -> Result<(), crate::native_admission_source::SourceError> {
        self.root
            .bazaar_transport_ack(self.authority, self.proof, key, digest, status)
            .await
            .map_err(|_| crate::native_admission_source::SourceError::Unavailable)
    }
    async fn reconcile(
        &mut self,
        state: &bazaar_transport::RemoteState,
    ) -> Result<(), crate::native_admission_source::SourceError> {
        self.root
            .bazaar_reconcile_receipt(self.authority, self.proof, state)
            .await
            .map_err(|_| crate::native_admission_source::SourceError::Unavailable)
    }
}

async fn bazaar_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    evidence: &FreshEvidenceSource,
    material: Option<BazaarTransportMaterial>,
    stop: &CancellationToken,
) {
    let Some((descriptor, receipt, source, receipt_source, enabled)) = material else {
        return;
    };
    let store = BazaarAuthority {
        root,
        authority,
        proof,
        evidence,
        source: source.clone(),
        receipt_source,
        enabled,
    };
    let transport = bazaar_transport::MtlsTransport::new(descriptor, receipt);
    let consumer = bazaar_transport::Consumer::new(store, transport, source);
    first(consumer.run(event), stop.cancelled()).await;
}

async fn backoff(attempt: &mut u32) {
    backoff_within(attempt, None).await;
}

/// The exponential retry delay for `attempt`, never longer than `remaining`.
fn retry_delay(attempt: u32, remaining: Option<Duration>) -> Duration {
    let delay =
        Duration::from_millis(200_u64.saturating_mul(1 << attempt.min(5))).min(RETRY_BACKOFF_MAX);
    remaining.map_or(delay, |remaining| delay.min(remaining))
}

/// Back off without sleeping past `budget`, so a budgeted retry loop
/// returns by its deadline.
async fn backoff_within(attempt: &mut u32, budget: Option<tokio::time::Instant>) {
    let remaining =
        budget.map(|deadline| deadline.saturating_duration_since(tokio::time::Instant::now()));
    let delay = retry_delay(*attempt, remaining);
    *attempt = attempt.saturating_add(1);
    tokio::time::sleep(delay).await;
}

/// Re-establish the durability holder after any reported demand, and at a
/// fixed interval well inside the 30-minute holder lifetime (D3 step 2).
async fn maintain(
    root: DurabilityRoot,
    stop: CancellationToken,
    heartbeat: oteryn_task_supervisor::Heartbeat,
) {
    let mut since = tokio::time::Instant::now();
    while !stop.is_cancelled() {
        heartbeat.beat();
        if first(tokio::time::sleep(MAINTENANCE_POLL), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
        if since.elapsed() >= MAINTENANCE_INTERVAL {
            root.request_ready();
            since = tokio::time::Instant::now();
        }
        if root.has_ready_demand() && root.maintain_ready_once().await.is_err() {
            root.request_ready();
        }
    }
}

/// D3 step 3: register exactly one `NodeId`, replaying the identical request
/// through any ambiguous outcome until it is definite.
async fn register(
    root: &DurabilityRoot,
    launch: &LaunchAuthorizationFile,
) -> Result<NodeIncarnationProof, BootError> {
    let secret = BootstrapSecret::from_bytes(
        hex_bytes::<32>(&launch.secret).map_err(|_| invalid("launch.authorization_file"))?,
    );
    let binding = LaunchBinding::new(&launch.launch_binding)
        .map_err(|_| invalid("launch.authorization_file"))?;
    let node_bytes = uuid_v7().map_err(|_| BootError::Registration)?;
    let node = NodeId::decode(&node_bytes).map_err(|_| BootError::Registration)?;
    event(&format!(
        "event=registering node_id={}",
        uuid_text(&node_bytes)
    ));
    let mut attempt = 0;
    loop {
        match root
            .register_node_incarnation(&secret, &binding, node)
            .await
        {
            Ok(proof) => {
                event(&format!(
                    "event=registered node_id={} registration_revision={}",
                    uuid_text(&node_bytes),
                    proof.fact().registration_revision()
                ));
                return Ok(proof);
            }
            Err(RegistrationError::Rejected | RegistrationError::NotCurrent) => {
                return Err(BootError::Registration);
            }
            Err(RegistrationError::Unavailable(_)) => {
                boot_report::retry(
                    Step::Registration,
                    BootErrorKind::DatabaseUnavailable.code(),
                );
                root.request_ready();
                backoff(&mut attempt).await;
                boot_report::start(Step::Registration);
            }
        }
    }
}

fn s2_parts(
    file: &S2AuthorizationFile,
) -> Result<(FreshStoreProvenance, DescriptorRegistration), BootError> {
    let facts_hex = &file.descriptor_facts;
    if !facts_hex.len().is_multiple_of(2) || facts_hex.len() > 8192 {
        return Err(invalid("launch.s2_authorization_file"));
    }
    let facts = (0..facts_hex.len() / 2)
        .map(|index| hex_bytes::<1>(&facts_hex[index * 2..index * 2 + 2]).map(|byte| byte[0]))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| invalid("launch.s2_authorization_file"))?;
    Ok((
        FreshStoreProvenance {
            namespace: file.namespace.clone(),
            authorization: file.authorization.clone(),
            source_authority: file.source_authority.clone(),
            initialized_at: file.initialized_at,
        },
        DescriptorRegistration {
            revision: file.descriptor_revision,
            facts,
            installed_at: file.installed_at,
        },
    ))
}

/// Whether a boot durability step that failed with `error` may run again
/// (NODE-BOOT-DEADLINE-1): only when no definite answer came back. The holder was not
/// ready (no transaction ran), the pass deadline expired, or the commit outcome is unknown.
/// Any database answer, refusal or stored-state failure is definite and ends the boot.
fn boot_step_retryable(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::DurabilityError;
    error.is_holder_unavailable()
        || matches!(error, DurabilityError::RootPassDeadlineExceeded)
        || matches!(error, DurabilityError::CommitOutcomeUnknown)
}

/// Whether a boot step only found the single holder busy.
const fn root_busy(error: &crate::durability::DurabilityError) -> bool {
    error.is_holder_unavailable()
}

/// [`boot_step_retryable`] for the Character authority open.
fn character_authority_retryable(
    error: &crate::durability::character_authority::CharacterAuthorityError,
) -> bool {
    matches!(
        error,
        crate::durability::character_authority::CharacterAuthorityError::Unavailable(inner)
            if boot_step_retryable(inner)
    )
}

/// Run one boot durability step under the boot pass deadline, retrying it a bounded
/// number of times while `retryable` holds; the last error is returned.
///
/// Only idempotent steps are wrapped: the S2 registration read and the Character
/// authority open are read-only, the custody claim writes nothing when custody is
/// already this incarnation's, and the descriptor registration writes nothing when the
/// same descriptor is already current. Each re-run first re-reads the stored row under
/// its lock, so an attempt that committed although its outcome was unknown (or its
/// deadline expired) is confirmed by that read, never applied twice.
async fn with_retries<T, E, F, Fut>(
    root: &DurabilityRoot,
    stage: (Step, BootErrorKind),
    deadline: Duration,
    retryable: impl Fn(&E) -> bool,
    busy: impl Fn(&E) -> bool,
    mut operation: F,
) -> Result<T, E>
where
    E: std::fmt::Debug,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let (step, failure) = stage;
    let mut attempt = 0;
    let mut runs = 0;
    loop {
        // Each attempt gets its own readiness window: one computed before the loop has
        // passed by a later attempt, which then neither waits nor lets the holder recover.
        let ready_by =
            tokio::time::Instant::now() + deadline.min(crate::durability::ROOT_RECOVERY_WINDOW);
        boot_report::start(step);
        // Earlier boot reads can retire their holder while returning valid
        // results. Prepare a real ready holder before the custody operation;
        // the operation still supplies its own authoritative typed outcome.
        if !root.is_ready() && root.await_ready_by(ready_by).await.is_err() {
            coded_event(
                "event=boot_holder_unavailable",
                BootErrorKind::DatabaseUnavailable,
            );
        }
        let result = {
            let _boot = root.boot_pass_deadline(deadline);
            operation().await
        };
        let error = match result {
            Ok(value) => {
                boot_report::ok(step);
                return Ok(value);
            }
            Err(error) => error,
        };
        runs += 1;
        if runs >= PENDING_RECONCILE_ATTEMPTS || !retryable(&error) {
            let detail = boot_step_detail(step.name(), &error);
            boot_report::failed_detail(step, failure.code(), Some(&detail));
            return Err(error);
        }
        let detail = boot_step_retry_detail(step.name(), runs, &error);
        boot_report::retry_detail(step, failure.code(), Some(&detail));
        root.request_ready();
        if busy(&error) {
            if !root.is_ready() {
                let now = tokio::time::Instant::now();
                let delay = retry_delay(attempt, None);
                attempt = attempt.saturating_add(1);
                let earliest = now + HOLDER_RETRY_FLOOR;
                root.wait_holder_retry(earliest, (now + delay).min(ready_by).max(earliest))
                    .await;
            }
        } else {
            backoff(&mut attempt).await;
        }
    }
}

/// The class of a boot step's error, from the durability error's own form: no SQL text,
/// parameter or credential is ever part of it.
fn boot_step_detail(step: &str, error: &impl std::fmt::Debug) -> String {
    format!("step=\"{step}\" error={error:?}")
}

fn boot_step_retry_detail(step: &str, runs: u32, error: &impl std::fmt::Debug) -> String {
    format!("run={runs} {}", boot_step_detail(step, error))
}

/// D3 step 4: establish S2 custody, confirm the recorded descriptor and
/// reconcile retained publication slots.
async fn establish_custody(
    root: &DurabilityRoot,
    proof: &NodeIncarnationProof,
    material: &Material,
    evidence: &FreshEvidenceSource,
) -> Result<(), BootError> {
    let deadline = material.config.boot_pass_deadline();
    let stored = with_retries(
        root,
        (Step::CustodyRead, BootErrorKind::SourceCustodyFailed),
        deadline,
        boot_step_retryable,
        root_busy,
        || root.read_native_admission_source_registration(),
    )
    .await
    .map_err(|_| BootError::SourceCustody("read"))?;
    match (stored, &material.s2) {
        (None, None) => {
            return Err(BootError::SourceCustody(
                "fresh-store authorization missing",
            ));
        }
        (None, Some(file)) => {
            let (provenance, descriptor) = s2_parts(file)?;
            boot_report::start(Step::Initialize);
            let initialized = {
                let _boot = root.boot_pass_deadline(deadline);
                root.initialize_native_admission_source(
                    proof,
                    provenance.clone(),
                    descriptor.clone(),
                )
                .await
            };
            if initialized.is_err() {
                boot_report::retry(Step::Initialize, BootErrorKind::SourceCustodyFailed.code());
                // An initialization whose response was lost: compare exactly.
                let after = with_retries(
                    root,
                    (Step::Initialize, BootErrorKind::SourceCustodyFailed),
                    deadline,
                    boot_step_retryable,
                    root_busy,
                    || root.read_native_admission_source_registration(),
                )
                .await
                .ok()
                .flatten();
                if after != Some((provenance, descriptor)) {
                    boot_report::failed(
                        Step::Initialize,
                        BootErrorKind::SourceCustodyFailed.code(),
                    );
                    return Err(BootError::SourceCustody("initialize"));
                }
            }
            boot_report::ok(Step::Initialize);
        }
        (Some((stored, _)), Some(file)) => {
            let (provenance, _) = s2_parts(file)?;
            if stored != provenance {
                return Err(BootError::SourceCustody(
                    "fresh-store authorization differs",
                ));
            }
        }
        (Some(_), None) => {}
    }
    with_retries(
        root,
        (Step::CustodyClaim, BootErrorKind::SourceCustodyFailed),
        deadline,
        boot_step_retryable,
        root_busy,
        || root.claim_native_admission_source_custody(proof),
    )
    .await
    .map_err(|_| BootError::SourceCustody("custody claim"))?;
    with_retries(
        root,
        (Step::Descriptor, BootErrorKind::SourceCustodyFailed),
        deadline,
        boot_step_retryable,
        root_busy,
        || root.register_native_admission_descriptor(proof, material.descriptor.clone()),
    )
    .await
    .map_err(|_| BootError::SourceCustody("descriptor"))?;
    for attempt in 0..PENDING_RECONCILE_ATTEMPTS {
        boot_report::start(Step::Retained);
        match evidence.reconcile_retained(root, proof).await {
            Ok(0) => {
                boot_report::ok(Step::Retained);
                event("event=s2_custody state=established retained_slots=0");
                return Ok(());
            }
            Ok(_) | Err(_) => {
                boot_report::retry(Step::Retained, BootErrorKind::SourceCustodyFailed.code());
                let mut step = attempt;
                backoff(&mut step).await;
            }
        }
    }
    boot_report::complete(
        Step::Retained,
        Err(BootError::SourceCustody("retained publication slots")),
    )
}

/// CHEST-QUEST-BIND-1 (ARCH-QUEST-WIRING-PACKETS-1 §0.1): a chest placement's quest transition must
/// be in the loaded quest catalogue. A key it lacks would record an obligation no session refresh
/// can apply, so boot refuses it instead.
pub(crate) fn check_chest_quest_transitions(
    content: &crate::content::CanonicalReferencePlayableContent,
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
) -> Result<(), BootError> {
    let unbound = content
        .definitions
        .iter()
        .filter_map(|definition| match &definition.kind {
            crate::content::ReferenceDefinitionKind::RewardClaim(claim) => Some(claim),
            _ => None,
        })
        .flat_map(|claim| &claim.placements)
        .filter_map(|entry| entry.quest_transition.as_deref())
        .any(|key| catalogue.transition(key).is_none());
    if unbound {
        return Err(BootError::ContentActivation(
            "reward claim quest transition not in the quest catalogue",
        ));
    }
    Ok(())
}

/// QUEST-CAT-BOOT-1 (ARCH-QUEST-WIRING-PACKETS-1 §1.1): the quest state catalogue `load`s for
/// `content_revision` or refuses readiness; an empty or partial catalogue is no fallback.
/// Boot passes the node's declared served revision, `readiness.content_revision` (D634; §1.2's
/// `REVISIONS[0]` is no valid quest or Character revision). Transitions with a `Computed` effect
/// load and refuse `NOT_SUPPORTED` (§1.3).
#[cfg(test)]
pub(crate) use super::quest_log_content::load_quest_catalogue;

/// #935 activation issuer: before the Channel runtime, listener or control socket exists, activate
/// the scope's current control-plane issuance of the committed native entry room. A missing,
/// stale or mismatching issuance refuses readiness; nothing is guessed or reset.
pub(super) async fn activate_content(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    reset_epoch: u64,
) -> Result<(ContentActivationController, NativeEntryContentPin), BootError> {
    activate_content_with_gameplay_input(root, world, channel, || {
        world_cutover::native_manifest(reset_epoch > 0)
            .map(|path| NativeGameplayInput::from_manifest(Path::new(&path)))
            .transpose()
            .map_err(|_| BootError::ContentActivation("native gameplay manifest"))
    })
    .await
}

pub(crate) async fn activate_content_with_gameplay_input(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    gameplay: impl FnOnce() -> Result<Option<NativeGameplayInput>, BootError>,
) -> Result<(ContentActivationController, NativeEntryContentPin), BootError> {
    activate_issued(root, world, channel, |controller, quiescence, issuance| {
        Ok(match &gameplay()? {
            Some(input) => crate::content::activate_native_entry_room_with_gameplay(
                controller, quiescence, world, issuance, input,
            ),
            None => activate_native_entry_room(controller, quiescence, world, issuance),
        })
    })
    .await
}

/// Activates a further Channel with the content that the first one of this boot read, checked and
/// compiled, under the issuance of its own scope.
async fn activate_further_content(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    first: &channel_boot::PreparedChannel,
) -> Result<(ContentActivationController, NativeEntryContentPin), BootError> {
    let active = first
        .active_content
        .active()
        .ok_or(BootError::ContentActivation("active generation"))?;
    activate_issued(root, world, channel, |controller, quiescence, issuance| {
        Ok(crate::content::activate_further_native_entry_room(
            controller,
            quiescence,
            issuance,
            &first.qualified_room,
            active,
        ))
    })
    .await
}

async fn activate_issued(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    activate: impl FnOnce(
        &mut ContentActivationController,
        &NodeBootQuiescence,
        &NativeEntryActivationIssuance,
    ) -> Result<
        Result<NativeEntryContentPin, NativeEntryActivationError>,
        BootError,
    >,
) -> Result<(ContentActivationController, NativeEntryContentPin), BootError> {
    let record = root
        .read_current_content_activation(world, channel)
        .await
        .map_err(|_| BootError::ContentActivation("issuance read"))?
        .ok_or(BootError::ContentActivation("no issuance for this scope"))?;
    let issuance = NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: record.activation_sequence,
        server_artifact_digest: record.server_artifact_digest,
        client_artifact_digest: record.client_artifact_digest,
        frame_binding_digest: record.frame_binding_digest,
    };
    let mut controller = ContentActivationController::new();
    let quiescence = NodeBootQuiescence::before_channel_runtime();
    let pin = activate(&mut controller, &quiescence, &issuance)?.map_err(|error| {
        BootError::ContentActivation(match error {
            NativeEntryActivationError::Qualification(_) => "qualification",
            NativeEntryActivationError::Activation(_) => "activation",
            NativeEntryActivationError::WorldMismatch => "world",
            NativeEntryActivationError::DigestMismatch => "digest",
            NativeEntryActivationError::FrameBindingMismatch => "frame binding",
        })
    })?;
    event(&format!(
        "event=content_activated activation_sequence={} server_digest={} client_digest={} frame_binding={}",
        pin.activation_sequence(),
        hex(&pin.identity().server_artifact_digest()),
        hex(&pin.identity().client_artifact_digest()),
        hex(&pin.frame_binding().digest()),
    ));
    Ok((controller, pin))
}

/// D3 step 6: the operator assigns exactly this incarnation within the wait.
async fn await_assignment(
    root: &DurabilityRoot,
    proof: &NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    wait: Duration,
) -> Result<RuntimeScopeAssignment, BootError> {
    let fact = proof.fact();
    event(&format!(
        "event=awaiting_assignment node_id={} registration_revision={}",
        uuid_text(fact.node_id().as_bytes()),
        fact.registration_revision()
    ));
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        match root.read_runtime_scope_assignment(scope).await {
            Ok(Some(assignment))
                if assignment.state == AssignmentState::Assigned
                    && assignment.holder == Some(fact) =>
            {
                event(&format!(
                    "event=assignment_received ownership_generation={}",
                    assignment.ownership_generation
                ));
                return Ok(assignment);
            }
            Err(_) => {
                boot_report::retry(Step::Assignment, BootErrorKind::DatabaseUnavailable.code());
            }
            Ok(_) => {}
        }
        tokio::time::sleep(ASSIGNMENT_POLL).await;
        boot_report::start(Step::Assignment);
    }
    Err(BootError::AssignmentWait)
}

/// D3 step 7: the control-socket directory is the service user's, mode 0700,
/// not writable by others. Only a stale socket of the service user is removed.
fn prepare_control_socket(path: &Path) -> Result<(), BootError> {
    let owner = effective_uid();
    let parent = path
        .parent()
        .ok_or(BootError::Bind("control socket path"))?;
    let directory = rustix::fs::openat(
        rustix::fs::CWD,
        parent,
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .map_err(|_| BootError::Bind("control socket directory"))?;
    let stat =
        rustix::fs::fstat(&directory).map_err(|_| BootError::Bind("control socket directory"))?;
    if stat.st_uid != owner || stat.st_mode & 0o077 != 0 {
        return Err(BootError::Bind(
            "control socket directory ownership or mode",
        ));
    }
    let name = path
        .file_name()
        .ok_or(BootError::Bind("control socket path"))?;
    match rustix::fs::statat(&directory, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        Ok(existing)
            if rustix::fs::FileType::from_raw_mode(existing.st_mode)
                == rustix::fs::FileType::Socket
                && existing.st_uid == owner =>
        {
            rustix::fs::unlinkat(&directory, name, rustix::fs::AtFlags::empty())
                .map_err(|_| BootError::Bind("stale control socket"))
        }
        _ => Err(BootError::Bind("foreign file at the control socket path")),
    }
}

/// The node's own readiness publication (D3 step 8).
struct RuntimeReadiness(AdmissionAuthorityPublicationChangeV1);
impl crate::foundation::fnd04_verifier::fresh_source_sealed::Sealed for RuntimeReadiness {}
impl AdmissionAuthorityOwningPublisherV1 for RuntimeReadiness {
    fn resolve_publication(
        &self,
        _now: i64,
    ) -> Result<Vec<AdmissionAuthorityPublicationChangeV1>, AdmissionAuthorityPublicationErrorV1>
    {
        Ok(vec![self.0.clone()])
    }
}

struct Readiness<'a> {
    root: &'a DurabilityRoot,
    proof: &'a NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    generation: u64,
    activation_sequence: u64,
    config: &'a NodeConfig,
}

struct BootReadiness<'a> {
    channel: Readiness<'a>,
    activity: Option<Readiness<'a>>,
}

impl BootReadiness<'_> {
    async fn publish(&self) -> Result<AdmissionAuthorityPublicationV1, BootError> {
        if let Some(activity) = &self.activity {
            activity.publish(true, None).await?;
        }
        self.channel.publish(true, None).await
    }

    async fn withdraw(
        &self,
        budget: tokio::time::Instant,
    ) -> (
        Result<AdmissionAuthorityPublicationV1, BootError>,
        Result<(), BootError>,
    ) {
        let channel = self.channel.publish(false, Some(budget)).await;
        let activity = match &self.activity {
            Some(activity) => activity.publish(false, Some(budget)).await.map(|_| ()),
            None => Ok(()),
        };
        (channel, activity)
    }
}

impl Readiness<'_> {
    fn holder_deadline(&self, budget: Option<tokio::time::Instant>) -> tokio::time::Instant {
        let cap = tokio::time::Instant::now()
            + self
                .config
                .boot_pass_deadline()
                .min(crate::durability::ROOT_RECOVERY_WINDOW);
        budget.map_or(cap, |deadline| cap.min(deadline))
    }

    async fn await_holder(&self, deadline: tokio::time::Instant) -> Result<(), DurabilityError> {
        if self.root.is_ready() {
            return Ok(());
        }
        self.root.await_ready_by(deadline).await
    }

    /// Prepare the exact successor of the current Runtime guard chain.
    async fn prepare(
        &self,
        ready: bool,
        budget: Option<tokio::time::Instant>,
    ) -> Result<AdmissionAuthorityPublicationV1, BootError> {
        let key = AdmissionAuthorityGuardKeyV1::Runtime(self.scope);
        let guards = AdmissionGuardStore::from_root(self.root.clone());
        // History without a current guard is invalid stored state (D3). A
        // durability holder that is re-establishing is retried within the
        // shutdown budget, or a bounded number of times at boot.
        let mut attempt = 0;
        let current = loop {
            // Per attempt, capped by the budget: a window from before the loop has passed later.
            let ready_by = self.holder_deadline(budget);
            let loaded = async {
                self.await_holder(ready_by).await?;
                guards.load(std::slice::from_ref(&key)).await
            }
            .await;
            match loaded {
                Ok(mut rows) => break rows.pop().flatten(),
                Err(error) => {
                    let exhausted = match budget {
                        Some(deadline) => tokio::time::Instant::now() >= deadline,
                        None => attempt >= PENDING_RECONCILE_ATTEMPTS,
                    };
                    if exhausted {
                        coded_event(
                            &format!("event=readiness_guard_chain error={error:?}"),
                            BootErrorKind::ReadinessFailed,
                        );
                        return Err(BootError::Readiness("guard chain"));
                    }
                    if ready {
                        boot_report::retry(Step::Readiness, BootErrorKind::ReadinessFailed.code());
                    }
                    self.root.request_ready();
                    backoff_within(&mut attempt, budget).await;
                    if ready {
                        boot_report::start(Step::Readiness);
                    }
                }
            }
        };
        let (precondition, publication_revision, source_revision, previous_observed) =
            match &current {
                None => (
                    AdmissionPublicationPreconditionV1::Bootstrap {
                        restored_publication_high_water: Some(0),
                    },
                    1,
                    1,
                    None,
                ),
                Some(current) => (
                    AdmissionPublicationPreconditionV1::CompareAndSet {
                        expected_publication_revision: current.publication_revision,
                    },
                    current
                        .publication_revision
                        .checked_add(1)
                        .ok_or(BootError::Readiness("publication revision"))?,
                    current
                        .source
                        .source_revision
                        .checked_add(1)
                        .ok_or(BootError::Readiness("source revision"))?,
                    Some(current.source.source_observed_at),
                ),
            };
        // Never decreasing and never future-dated: wait out a small lead.
        let mut now = unix_now();
        if let Some(previous) = previous_observed
            && previous > now
        {
            if previous - now > CLOCK_WAIT_BOUND_SECONDS {
                return Err(BootError::ClockSkew);
            }
            let wait = Duration::from_secs(u64::try_from(previous - now + 1).unwrap_or(1));
            if budget.is_some_and(|deadline| tokio::time::Instant::now() + wait > deadline) {
                return Err(BootError::Readiness("clock wait exceeds the budget"));
            }
            tokio::time::sleep(wait).await;
            now = unix_now();
        }
        let fact = self.proof.fact();
        let readiness = &self.config.readiness;
        let change = AdmissionAuthorityPublicationChangeV1 {
            key,
            source: AdmissionPublicationSourceV1 {
                authority: readiness.source_authority.clone(),
                purpose: AdmissionPublicationPurposeV1::RuntimeOwnershipAndReadiness,
                source_revision,
                decision_identity: format!(
                    "runtime-readiness:{}:{}:{}:{}",
                    hex(fact.node_id().as_bytes()),
                    self.generation,
                    source_revision,
                    ready
                ),
                source_observed_at: now,
                clock_uncertainty_seconds: 0,
            },
            precondition,
            publication_revision,
            state: AdmissionAuthorityGuardStateV1::Runtime {
                ownership_generation: self.generation,
                ready,
                route_revision: readiness.route_revision.clone(),
                runtime_observation_revision: readiness.runtime_observation_revision.clone(),
                protocol_major: PROTOCOL_MAJOR,
                transport_profile: TRANSPORT_PROFILE,
                ruleset_revision: readiness.ruleset_revision.clone(),
                content_revision: readiness.content_revision.clone(),
                map_revision: readiness.map_revision.clone(),
                world_policy_revision: readiness.world_policy_revision.clone(),
                offer_revision: readiness.offer_revision.clone(),
            },
        };
        AdmissionAuthorityPublicationV1::prepare(&RuntimeReadiness(change), now)
            .map_err(|_| BootError::Readiness("prepare"))
    }

    /// Publish; a stale or conflicting CAS rereads once. An ambiguous outcome
    /// replays the exact prepared publication within the boot retry ceiling or
    /// shutdown deadline. Holder waits and database passes are bounded too.
    async fn publish(
        &self,
        ready: bool,
        budget: Option<tokio::time::Instant>,
    ) -> Result<AdmissionAuthorityPublicationV1, BootError> {
        match budget {
            Some(deadline) => {
                tokio::time::timeout_at(deadline, self.publish_with_budget(ready, budget))
                    .await
                    .map_err(|_| BootError::Readiness("publication budget"))?
            }
            None => self.publish_with_budget(ready, None).await,
        }
    }

    async fn publish_with_budget(
        &self,
        ready: bool,
        budget: Option<tokio::time::Instant>,
    ) -> Result<AdmissionAuthorityPublicationV1, BootError> {
        // Background work keeps running during shutdown. Give the guard read
        // and its fenced withdrawal a single foreground reservation.
        let _foreground = if ready {
            None
        } else {
            Some(
                self.root
                    .foreground_demand()
                    .map_err(|_| BootError::Readiness("holder demand"))?,
            )
        };
        for _ in 0..2 {
            let publication = self.prepare(ready, budget).await?;
            let mut attempt = 0;
            loop {
                let exhausted = match budget {
                    Some(deadline) => tokio::time::Instant::now() >= deadline,
                    None => attempt >= PENDING_RECONCILE_ATTEMPTS,
                };
                if exhausted {
                    return Err(BootError::Readiness("publication budget"));
                }
                // Per attempt, capped by the budget, as in `prepare`.
                let ready_by = self.holder_deadline(budget);
                let outcome = match self.await_holder(ready_by).await {
                    Ok(()) => {
                        self.root
                            .publish_runtime_readiness_for_activation(
                                self.proof,
                                &publication,
                                (ready && self.scope.channel_id().is_some())
                                    .then_some(self.activation_sequence),
                            )
                            .await
                    }
                    Err(error) => Err(AssignmentError::from(error)),
                };
                match outcome {
                    Ok(None) => {
                        return Err(BootError::ContentActivation("no issuance for ready scope"));
                    }
                    Ok(Some(
                        GuardPublicationDisposition::Applied
                        | GuardPublicationDisposition::Existing,
                    )) => {
                        if matches!(self.scope, RuntimeScopeRefV1::Channel { .. }) {
                            if ready {
                                boot_report::log_completed_stages();
                            }
                            event(&format!(
                                "event=readiness ready={ready} ownership_generation={}",
                                self.generation
                            ));
                        }
                        return Ok(publication);
                    }
                    Ok(Some(
                        GuardPublicationDisposition::Stale | GuardPublicationDisposition::Conflict,
                    )) => break,
                    Err(
                        AssignmentError::NotCurrentHolder
                        | AssignmentError::InvalidInput
                        | AssignmentError::Unsupported,
                    ) => {
                        return Err(BootError::Readiness("not the current holder"));
                    }
                    Err(error) if readiness_publication_retryable(&error) => {
                        if ready {
                            boot_report::retry(
                                Step::Readiness,
                                BootErrorKind::ReadinessFailed.code(),
                            );
                        }
                        self.root.request_ready();
                        backoff_within(&mut attempt, budget).await;
                        if ready {
                            boot_report::start(Step::Readiness);
                        }
                    }
                    Err(_) => return Err(BootError::Readiness("publication")),
                }
            }
        }
        Err(BootError::Readiness("stale or conflicting publication"))
    }
}

fn readiness_publication_retryable(error: &AssignmentError) -> bool {
    match error {
        AssignmentError::Ambiguous | AssignmentError::ReconcileRequired => true,
        AssignmentError::Unavailable(error) => boot_step_retryable(error),
        _ => false,
    }
}

/// The closed control-socket result (D2).
async fn bootstrap_one(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    evidence: &FreshEvidenceSource,
    intents: &ProducerDescriptor,
    capacity: &TransientCapacity,
    (operation_id, version): ([u8; 16], BootstrapVersion),
) -> &'static str {
    let budget = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    // A committed result is answered without any external read.
    match retry_busy(Some(root), budget, holder_busy, async || {
        root.reconcile_character_bootstrap_version(authority, operation_id, version)
            .await
    })
    .await
    {
        Ok(Some(_)) => return "committed",
        Ok(None) => {}
        // The operation is already committed in the other contract version.
        Err(crate::durability::character_authority::CharacterAuthorityError::Conflict) => {
            return "rejected";
        }
        Err(_) => return bootstrap_unavailable("reconcile", "durability"),
    }
    let mut attempt = 0;
    let intent = loop {
        let read = {
            let Ok(mut permit) = capacity.try_queue() else {
                return bootstrap_unavailable("intent_queue", "capacity");
            };
            if permit.try_activate().is_err() {
                return bootstrap_unavailable("intent_activation", "capacity");
            }
            tokio::time::timeout_at(
                budget,
                read_authenticated_intent(intents, operation_id, version, &mut permit),
            )
            .await
        };
        let (reason, retryable) = match read {
            Ok(Ok(intent)) => break intent,
            Ok(Err(IntentReadError::Source(error))) => bootstrap_intent_source_failure(&error),
            Ok(Err(IntentReadError::Invalid(_))) => ("invalid_intent", false),
            Err(_) => ("bootstrap_deadline", false),
        };
        if !retryable {
            return bootstrap_unavailable("intent_read", reason);
        }
        // The intent read is side-effect free. Retry only a known transient failure,
        // after releasing its capacity permit and within the original bootstrap budget.
        backoff_within(&mut attempt, Some(budget)).await;
        if tokio::time::Instant::now() >= budget {
            return bootstrap_unavailable("intent_read", reason);
        }
    };
    let account = uuid_text(intent.account_id().as_bytes());
    // Current account security is fetched into S2 through the D4 lane; an
    // authenticated denial is accepted there and then rejects the bootstrap.
    // The refresh failure renders as fixed step/cause tokens only.
    let security_deadline = tokio::time::Instant::now() + BOOTSTRAP_SECURITY_WINDOW;
    let mut last_error = None;
    match tokio::time::timeout_at(
        security_deadline,
        bootstrap_account_security(Some(root), security_deadline, async || {
            evidence
                .refresh_account_until(root, proof, &account, security_deadline)
                .await
                .inspect_err(|error| last_error = Some(*error))
        }),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            event(&format!(
                "event=character_bootstrap_failure stage=account_security reason=evidence {error}"
            ));
            return "unavailable";
        }
        Err(_) => {
            if let Some(error) = last_error {
                event(&format!(
                    "event=character_bootstrap_failure stage=account_security reason=retry_deadline {error}"
                ));
                return "unavailable";
            }
            return bootstrap_unavailable("account_security", "retry_deadline");
        }
    }
    let budget = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    match retry_busy(Some(root), budget, holder_busy, async || {
        root.bootstrap_character(authority, proof, &intent).await
    })
    .await
    {
        Ok(_) => "committed",
        Err(
            crate::durability::character_authority::CharacterAuthorityError::Rejected
            | crate::durability::character_authority::CharacterAuthorityError::Conflict
            | crate::durability::character_authority::CharacterAuthorityError::NameUnavailable,
        ) => "rejected",
        Err(_) => bootstrap_unavailable("commit", "durability"),
    }
}

fn bootstrap_intent_source_failure(error: &SourceError) -> (&'static str, bool) {
    use std::io::ErrorKind;
    match error {
        SourceError::ServiceUnavailable => ("platform_unavailable", true),
        SourceError::TimedOut => ("transport_timeout", true),
        SourceError::Io(error) => match error.kind() {
            ErrorKind::ConnectionRefused => ("connection_refused", true),
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
                ("connection_lost", true)
            }
            ErrorKind::TimedOut => ("transport_timeout", true),
            _ => ("transport_io", false),
        },
        SourceError::Tls(_) => ("tls", false),
        SourceError::Unavailable => ("producer_refusal", false),
        SourceError::Unauthorized => ("unauthorized", false),
        SourceError::InvalidDescriptor => ("invalid_descriptor", false),
        SourceError::InvalidInput => ("invalid_response", false),
        SourceError::CapacityExceeded | SourceError::OversizedOk => ("response_capacity", false),
    }
}

pub(crate) async fn bootstrap_account_security(
    root: Option<&DurabilityRoot>,
    budget: tokio::time::Instant,
    mut refresh: impl AsyncFnMut() -> Result<(), EvidenceUnavailable>,
) -> Result<(), EvidenceUnavailable> {
    let mut attempt = 0;
    loop {
        match retry_busy(root, budget, EvidenceUnavailable::holder_busy, &mut refresh).await {
            Err(error) if error.source_retryable() && tokio::time::Instant::now() < budget => {
                event(&format!(
                    "event=character_bootstrap_retry stage=account_security reason=evidence {error}"
                ));
                backoff_within(&mut attempt, Some(budget)).await;
            }
            outcome => return outcome,
        }
    }
}

/// Runs one durable bootstrap `step`, retrying an outcome `busy` reports as a busy holder
/// until `budget` (DEFLAKE-4). Every step takes the single, non-blocking durability holder
/// that background passes also take, so a busy holder fails the step at once, before any SQL
/// runs; the bootstrap commit is idempotent by its operation id. Any other outcome is final.
///
/// With a `root`, a retry starts as soon as the busy holder is returned, not before
/// [`HOLDER_RETRY_FLOOR`] and not after the backoff (NODEBOOT-1): a step sleeping its
/// backoff lost the holder to the background passes that poll it on their own cadence.
async fn retry_busy<T, E>(
    root: Option<&DurabilityRoot>,
    budget: tokio::time::Instant,
    busy: impl Fn(&E) -> bool,
    mut step: impl AsyncFnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut attempt = 0;
    loop {
        let outcome = step().await;
        match &outcome {
            Err(error) if busy(error) && tokio::time::Instant::now() < budget => match root {
                // An owner that may not wait for the holder would retry at once, without
                // yielding, until its budget ran out; it fails closed instead.
                Some(_) if crate::durability::holder_wait_forbidden() => return outcome,
                Some(root) => {
                    let now = tokio::time::Instant::now();
                    let delay = retry_delay(attempt, Some(budget.saturating_duration_since(now)));
                    attempt = attempt.saturating_add(1);
                    root.wait_holder_retry(now + HOLDER_RETRY_FLOOR, now + delay)
                        .await;
                }
                None => backoff_within(&mut attempt, Some(budget)).await,
            },
            _ => return outcome,
        }
    }
}

/// The earliest retry of a bootstrap step after it found the holder busy (NODEBOOT-1).
const HOLDER_RETRY_FLOOR: Duration = Duration::from_millis(50);

/// Whether a Character authority step found the durability holder busy.
const fn holder_busy(error: &CharacterAuthorityError) -> bool {
    matches!(error, CharacterAuthorityError::Unavailable(error) if error.is_holder_unavailable())
}

// Only static stage/reason classes reach diagnostics. Never format the intent,
// account, operation or underlying database/TLS error into a bootstrap log.
fn bootstrap_unavailable(stage: &'static str, reason: &'static str) -> &'static str {
    event(&format!(
        "event=character_bootstrap_failure stage={stage} reason={reason}"
    ));
    "unavailable"
}

fn parse_operation_id(request: &[u8]) -> Option<[u8; 16]> {
    let text = std::str::from_utf8(request).ok()?.trim_end_matches('\n');
    let bytes = super::uuid_bytes(text)?;
    (bytes[6] >> 4 == 7 && bytes[8] & 0xc0 == 0x80).then_some(bytes)
}

/// A bootstrap request: the operation id alone reads the version 4 intent, and
/// `vocationless <operation id>` the version 5 one.
fn parse_bootstrap(request: &[u8]) -> Option<([u8; 16], BootstrapVersion)> {
    let (operation, version) = match request.strip_prefix(b"vocationless ") {
        Some(operation) => (operation, BootstrapVersion::WithoutVocation),
        None => (request, BootstrapVersion::WithVocation),
    };
    Some((parse_operation_id(operation)?, version))
}

async fn handle_control(stream: &mut UnixStream) -> Option<Vec<u8>> {
    #[cfg(feature = "qualification-spawn")]
    let read_bound = FORGE_CONTROL_REQUEST_BYTES;
    #[cfg(not(feature = "qualification-spawn"))]
    let read_bound = CONTROL_REQUEST_BYTES;
    let mut request = Vec::with_capacity(read_bound);
    let mut limited = (&mut *stream).take(read_bound as u64 + 1);
    limited.read_to_end(&mut request).await.ok()?;
    #[cfg(feature = "qualification-spawn")]
    if request.starts_with(qualification_fixture::FORGE_SPAWN_PREFIX) {
        return (request.len() <= read_bound).then_some(request);
    }
    if request.len() > CONTROL_REQUEST_BYTES {
        return None;
    }
    Some(request)
}

fn control_health_reply(request: &[u8], root: &DurabilityRoot) -> Option<String> {
    (request == b"health\n").then(|| control_health(root))
}

/// Bounded, privacy-safe node health for local read-only operations clients.
fn control_health(root: &DurabilityRoot) -> String {
    let last_errors = LAST_ERRORS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let stalled_tasks = oteryn_task_supervisor::supervised_tasks()
        .into_iter()
        .filter(|task| task.is_stalled(Duration::from_secs(30)))
        .map(|task| {
            serde_json::json!({
                "name": task.name,
                "age_ms": task.age_ms,
                "since_beat_ms": task.since_beat_ms,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "readiness": root.is_ready(),
        "db_pool": if root.is_ready() { "ready" } else { "unavailable" },
        "platform": "unknown",
        "tick_ms": null,
        "connections": 0,
        "stalled_tasks": stalled_tasks,
        "last_errors": last_errors,
        "boot_report": boot_report::snapshot(),
        "workers": workers::snapshot(),
    })
    .to_string()
}

fn control_diagnose(request: &[u8]) -> Option<String> {
    let remainder = request.strip_prefix(b"diagnose")?.strip_suffix(b"\n")?;
    let filter = if remainder.is_empty() {
        ""
    } else {
        std::str::from_utf8(remainder.strip_prefix(b" ")?).ok()?
    };
    if !filter.is_empty()
        && !(filter.len() == 5
            && filter.starts_with('E')
            && filter[1..].bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let errors = LAST_ERRORS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    serde_json::to_string(
        &errors
            .iter()
            .filter(|error| filter.is_empty() || error.code == filter)
            .collect::<Vec<_>>(),
    )
    .ok()
}

fn control_peer_allowed(peer_uid: u32, operator_uid: u32) -> bool {
    peer_uid == operator_uid
}

/// One request at a time, bounded size and deadline, with kernel peer credentials.
#[allow(clippy::too_many_arguments)]
async fn control_loop(
    listener: &UnixListener,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    proof: &NodeIncarnationProof,
    evidence: &FreshEvidenceSource,
    intents: &ProducerDescriptor,
    config: &NodeConfig,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    spawn: Option<qualification_fixture::SpawnOwners<'_>>,
    premium: Option<&crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator>,
    stop: &CancellationToken,
) {
    let capacity = TransientCapacity::new();
    let operator_uid = super::qualification_operator_uid().unwrap_or(0);
    while let Some(accepted) = first(listener.accept(), stop.cancelled()).await {
        let Ok((mut stream, _)) = accepted else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        // The peer is checked before any byte is read.
        if !stream
            .peer_cred()
            .is_ok_and(|credentials| control_peer_allowed(credentials.uid(), operator_uid))
        {
            continue;
        }
        // One trace per accepted connection, minted here and never read from the peer.
        let connection = uuid_v7().ok().map(|bytes| uuid_text(&bytes));
        let connection = connection.as_deref();
        let served = tokio::time::timeout(CONTROL_DEADLINE, async {
            let request = handle_control(&mut stream).await;
            let health_reply = request
                .as_deref()
                .and_then(|request| control_health_reply(request, root));
            let (answer, event_name) = match (health_reply, request) {
                (Some(reply), _) => (reply, "ops_health"),
                (_, Some(request)) if control_diagnose(&request).is_some() => (
                    control_diagnose(&request).unwrap_or_else(|| "[]".to_owned()),
                    "ops_diagnose",
                ),
                (_, Some(request)) if request.starts_with(b"qualify ") => (
                    Box::pin(qualification_fixture::prepare(
                        root, authority, proof, config, native, premium, &request,
                    ))
                    .await
                    .to_owned(),
                    "character_bootstrap",
                ),
                #[cfg(any(test, feature = "qualification-spawn"))]
                (_, Some(request)) if request.starts_with(b"inspect-damage ") => (
                    Box::pin(qualification_fixture::inspect_damage(
                        config, spawn, &request,
                    ))
                    .await
                    .unwrap_or_else(|| "rejected reason=damage_unavailable".to_owned()),
                    "qualification_damage",
                ),
                #[cfg(any(test, feature = "qualification-spawn"))]
                (_, Some(request)) if request.starts_with(b"dismiss ") => (
                    qualification_fixture::dismiss(config, spawn, &request)
                        .await
                        .unwrap_or_else(|| "rejected reason=creature_unavailable".to_owned()),
                    "qualification_dismiss",
                ),
                #[cfg(any(test, feature = "qualification-spawn"))]
                (_, Some(request)) if request.starts_with(b"inspect-forge ") => (
                    qualification_fixture::inspect_forge(config, spawn, &request)
                        .await
                        .unwrap_or_else(|| "rejected reason=forge_census_unavailable".to_owned()),
                    "qualification_forge",
                ),
                #[cfg(feature = "qualification-spawn")]
                (_, Some(request)) if request.starts_with(b"qualify-taming-draw ") => (
                    Box::pin(qualification_fixture::arm_taming_draw(
                        root, authority, config, &request,
                    ))
                    .await
                    .unwrap_or("rejected")
                    .to_owned(),
                    "qualification_taming",
                ),
                (_, Some(request)) if is_control_spawn(&request) => (
                    Box::pin(qualification_fixture::spawn(
                        root, authority, proof, config, native, spawn, &request,
                    ))
                    .await,
                    "character_bootstrap",
                ),
                (_, Some(request)) if parse_bootstrap(&request).is_some() => {
                    let Some(operation) = parse_bootstrap(&request) else {
                        return;
                    };
                    (
                        bootstrap_one(
                            root, authority, proof, evidence, intents, &capacity, operation,
                        )
                        .await
                        .to_owned(),
                        "character_bootstrap",
                    )
                }
                _ => ("rejected".to_owned(), "character_bootstrap"),
            };
            match event_name {
                "ops_health" => event_traced("event=ops_health result=served", connection),
                "qualification_damage" | "qualification_taming" => {}
                "qualification_forge" => {
                    event_traced(
                        &format!("event=qualification_forge DIAGNOSTIC marked={answer}"),
                        connection,
                    );
                }
                "ops_diagnose" => {
                    event_traced("event=ops_diagnose result=served", connection);
                }
                _ => event_traced(
                    &format!("event=character_bootstrap result={answer}"),
                    connection,
                ),
            }
            let _ = stream.write_all(format!("{answer}\n").as_bytes()).await;
            let _ = stream.shutdown().await;
        })
        .await;
        if served.is_err() {
            event_traced(
                "event=character_bootstrap result=unavailable reason=deadline",
                connection,
            );
        }
    }
}

fn is_control_spawn(request: &[u8]) -> bool {
    #[cfg(feature = "qualification-spawn")]
    if request.starts_with(qualification_fixture::FORGE_SPAWN_PREFIX) {
        return true;
    }
    request.starts_with(b"spawn ")
}

#[cfg(test)]
#[test]
fn forge_spawn_control_route_requires_qualification_spawn_feature() {
    assert_eq!(
        is_control_spawn(b"spawn-forge "),
        cfg!(feature = "qualification-spawn")
    );
    assert!(is_control_spawn(b"spawn "));
}

/// Ordinary Character audit expiry at start and then at a fixed interval
/// (D3 step 9). A failed run is logged and retried at the next interval.
async fn audit_expiry_loop(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    stop: &CancellationToken,
) {
    loop {
        let mut deleted = 0_u64;
        let mut failed = false;
        for _ in 0..AUDIT_RUN_CAP {
            let bazaar_deleted = match root.expire_bazaar_audit(authority, AUDIT_BATCH).await {
                Ok(count) => count,
                Err(_) => {
                    failed = true;
                    0
                }
            };
            deleted = deleted.saturating_add(bazaar_deleted);
            match root.expire_character_audit(authority, AUDIT_BATCH).await {
                Ok(count) => {
                    deleted = deleted.saturating_add(count);
                    if count < u64::from(AUDIT_BATCH) && bazaar_deleted < u64::from(AUDIT_BATCH) {
                        break;
                    }
                }
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        match root.expire_account_closure_audit(authority).await {
            Ok(count) => deleted = deleted.saturating_add(count),
            Err(_) => failed = true,
        }
        if root.t94_expire(authority).await.is_err() {
            failed = true;
        }
        match root.expire_staff_audit().await {
            Ok(count) => deleted = deleted.saturating_add(count),
            Err(_) => failed = true,
        }
        event(&format!(
            "event=audit_expiry deleted={deleted} result={}",
            if failed { "failed" } else { "ok" }
        ));
        if first(tokio::time::sleep(AUDIT_INTERVAL), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}

/// Resolves on SIGTERM or SIGINT.
async fn termination() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut terminate), Ok(mut interrupt)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        // Without signal delivery the node cannot shut down gracefully.
        std::future::pending::<()>().await;
        return;
    };
    let mut terminate = pin!(terminate.recv());
    let mut interrupt = pin!(interrupt.recv());
    poll_fn(|context| {
        if terminate.as_mut().poll(context).is_ready()
            || interrupt.as_mut().poll(context).is_ready()
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// Run the serving node until shutdown.
pub async fn run(config_path: &Path) -> Result<(), BootError> {
    run_with_npc_data_project(config_path, None).await
}

/// Optionally retain a pinned NPC authoring catalogue for the process lifetime. With a
/// `[world_bundle]` World it also decides which of the bundle's NPC placements become NPC
/// actors at Channel start (NPC-LOAD-1, NPC-PLACE-1 §7, [`bundle_npcs`]); NPC services and
/// talk stay inactive.
pub async fn run_with_npc_data_project(
    config_path: &Path,
    npc_data: Option<(&Path, &str)>,
) -> Result<(), BootError> {
    let result = run_node(config_path, npc_data).await;
    boot_report::finish(&result);
    result
}

async fn run_node(config_path: &Path, npc_data: Option<(&Path, &str)>) -> Result<(), BootError> {
    // D3 step 1: everything is read and checked before a socket is bound.
    boot_report::start(Step::Configuration);
    let material = boot_report::complete(Step::Configuration, load(config_path))?;
    let preload = content_preload::start();
    if material.store.is_none() {
        use oteryn_error_codes::{FieldValue, Level, Line};
        emit(
            PROCESS,
            &Line::new(Level::Warn, "node", "platform_store_disabled")
                .field("reason", FieldValue::Token("missing_platform_store")),
        );
    }
    boot_report::start(Step::NpcCatalogue);
    let npc_catalogue = npc_data
        .map(|(root, digest)| crate::content::load_data_only_npc_catalogue(root, digest))
        .transpose()
        .map_err(|_| BootError::Readiness("NPC data import"));
    let npc_catalogue = boot_report::complete(Step::NpcCatalogue, npc_catalogue)?;
    if let Some(catalogue) = &npc_catalogue {
        boot_report::loaded(Step::NpcCatalogue, catalogue.npc_count());
        event(&format!(
            "event=npc_data_imported mode=data_only npcs={} dialogues={} services={} profiles={} source_tree_sha256={} spawned_actors=0 activated_services=0",
            catalogue.npc_count(),
            catalogue.dialogue_count(),
            catalogue.service_count(),
            catalogue.profile_count(),
            catalogue.source_tree_digest(),
        ));
    }
    let config = &material.config;
    event(&format!(
        "event=configuration_accepted world_id={} channel_id={}",
        config.scope.world_id, config.scope.channel_id
    ));
    for channel in &config.channels {
        event(&format!(
            "event=configuration_accepted world_id={} channel_id={}",
            config.scope.world_id, channel.channel_id
        ));
    }
    // MAP-CUTOVER-1a: a bundle World is checked before any durable or fixture step.
    let mut npc_frame = None;
    boot_report::start(Step::Bundle);
    let bundle = world_bundle_gate(config, |path| {
        let data = read_file(
            "world_bundle.path",
            path,
            FileClass::Trusted,
            effective_uid(),
            oteryn_world_bundle::bundle::READ_CAPS.file_bytes,
        )?;
        npc_frame = Some(bundle_npcs::read(&data)?);
        Ok(data)
    });
    let bundle = boot_report::complete(Step::Bundle, bundle)?;
    boot_report::start(Step::NpcBinding);
    let npc_boot = bundle_npcs::prepare(
        npc_frame,
        npc_catalogue
            .as_ref()
            .zip(npc_data.map(|(project_root, _)| project_root)),
        config
            .world_bundle
            .as_ref()
            .is_some_and(|bundle| bundle.production),
    );
    let npc_boot = boot_report::complete_detailed(Step::NpcBinding, npc_boot)?;
    preload.finish()?;
    let signalled = CancellationToken::new();
    let watcher = {
        let signalled = signalled.clone();
        oteryn_task_supervisor::spawn_lifecycle_supervised(
            "termination_watcher",
            None,
            async move {
                termination().await;
                signalled.cancel();
            },
        )
    };
    // D3 step 2.
    boot_report::start(Step::Database);
    let root = boot_report::complete(
        Step::Database,
        connect_root(&config.database, effective_uid())
            .await
            .map_err(BootError::from),
    )?;
    let stop_maintenance = CancellationToken::new();
    let maintenance_root = root.clone();
    let maintenance_stop = stop_maintenance.clone();
    let maintenance = oteryn_task_supervisor::spawn_supervised_with_heartbeat(
        "durability_maintenance",
        None,
        move |heartbeat| maintain(maintenance_root, maintenance_stop, heartbeat),
    );
    let result = boot_and_serve(&root, &material, bundle, npc_boot, &signalled).await;
    stop_maintenance.cancel();
    if maintenance.await.is_err() {
        coded_event(
            "event=boot_maintenance_task_failed",
            BootErrorKind::DatabaseUnavailable,
        );
    }
    crate::durability::report_holder_tag_summary();
    watcher.abort();
    drop(npc_catalogue);
    result
}

/// A signal before readiness was ever published: nothing to withdraw.
fn stopped_before_ready() {
    event("event=shutdown reason=\"signal before ready\"");
    event("event=shutdown state=complete");
}

/// MAP-CUTOVER-1a: without `[world_bundle]` the node serves the fixture entry room. With it,
/// the bundle's pins are checked (`map::boot::check`) before durability, registration or
/// fixture activation; the Channel boots from it once the served item definitions are active
/// ([`boot_bundle_world`], MAP-CUTOVER-1b).
fn world_bundle_gate(
    config: &NodeConfig,
    read: impl FnOnce(&Path) -> Result<Vec<u8>, BootError>,
) -> Result<Option<crate::map::boot::CheckedBundle>, BootError> {
    let Some(bundle) = &config.world_bundle else {
        return Ok(None);
    };
    let pins = crate::map::boot::BootPins {
        bundle: crate::map::BundlePins {
            digest: bundle
                .digest_bytes()
                .ok_or_else(|| invalid("world_bundle.digest"))?,
            project_format_version: bundle.project_format_version.clone(),
            world_schema_version: bundle.world_schema_version.clone(),
            content_revision: bundle.content_revision.clone(),
            production: bundle.production,
        },
        // Readiness carries the bare digest; the bundle check compares the internal `sha256:` form.
        map_revision: crate::map::overlay::internal_map_revision(&config.readiness.map_revision),
        start: crate::map::overlay::TilePos {
            x: bundle.start_x,
            y: bundle.start_y,
            floor: -bundle.start_floor.abs(),
        },
    };
    let data = read(&bundle.path)?;
    crate::map::boot::check(data, pins)
        .map(Some)
        .map_err(BootError::WorldBundle)
}

/// MAP-CUTOVER-1b: boots the checked bundle's World against the active generation's Item
/// definitions (§1.6): a palette Item key's revision and reference are the generation's pinned
/// Item definition index entry for that key (MAP-ITEM-REF-1), and its solidity,
/// `blocks_projectile` and pickup eligibility are the generation's Item profile for that key and
/// revision; a fact the generation does not state blocks and is not pickupable. A generation
/// without an Item key set names no Item, so a bundle with any Item fails closed at boot.
fn boot_bundle_items(
    checked: crate::map::boot::CheckedBundle,
    world: WorldId,
    channel: ChannelId,
    gameplay: Option<&crate::content::native_gameplay::NativeGameplayState>,
) -> Result<crate::map::boot::BundleWorld, BootError> {
    let item = |key: &str| crate::map::boot::native_item_definition(gameplay, key);
    checked
        .boot(world, channel, item)
        .map_err(BootError::WorldBundle)
}

/// MAP-DOOR-1: [`boot_bundle_items`] plus the preprod rule that the World places a usable door.
/// A door is usable only when the generation's Item profile states its open item as walkable
/// (`blocks_movement` false and `blocks_projectile` false); a profile that does not describe
/// the open item leaves the door sealed, so the node refuses readiness instead of serving a
/// doorway that opens in appearance only.
pub(crate) fn boot_bundle_world(
    checked: crate::map::boot::CheckedBundle,
    world: WorldId,
    channel: ChannelId,
    gameplay: Option<&crate::content::native_gameplay::NativeGameplayState>,
) -> Result<crate::map::boot::BundleWorld, BootError> {
    playable_bundle_world(boot_bundle_items(checked, world, channel, gameplay)?)
}

/// The booted World of a further Channel. The first Channel read and checked it for the same
/// item definitions and the same reset day, so only what play changes starts anew.
fn further_bundle_world(
    first: &crate::map::boot::BundleWorld,
    world: WorldId,
    channel: ChannelId,
) -> Result<crate::map::boot::BundleWorld, BootError> {
    playable_bundle_world(
        first
            .for_channel(world, channel)
            .map_err(BootError::WorldBundle)?,
    )
}

fn playable_bundle_world(
    booted: crate::map::boot::BundleWorld,
) -> Result<crate::map::boot::BundleWorld, BootError> {
    // MAP-DOOR-1: a bundle without a usable door is not a playable preprod World.
    let doors = booted.facts().doors();
    if doors.is_empty() {
        return Err(BootError::WorldBundle(
            crate::map::boot::BootRefusal::NoDoors,
        ));
    }
    event(&format!(
        "event=world_bundle state=booted map_revision={} doors={} doors_sealed={}",
        booted.map_revision(),
        doors.len(),
        doors.sealed()
    ));
    Ok(booted)
}

/// MAP-FLOOR-1: activates the floor changes of the booted bundle World, which its movement
/// cells serve to every step (`map::floor`). The boot already refused a floor change whose
/// destinations never end; a served bundle must also place at least one, so a bundle whose
/// stairs, ladders and holes all failed to resolve against the content catalogue refuses
/// readiness instead of silently serving a flat map. Returns the number of floor-change tiles.
fn activate_floor_changes(world: &crate::map::boot::BundleWorld) -> Result<usize, BootError> {
    let count = world.floors().count();
    if count == 0 {
        return Err(BootError::WorldBundle(
            crate::map::boot::BootRefusal::NoFloorChanges,
        ));
    }
    event(&format!(
        "event=world_bundle_floors state=active floor_changes={count}"
    ));
    Ok(count)
}

/// The Channel content pin of a bundle World: the activated generation's pin with the bundle's
/// frame binding and map-revision identities and its start (native floor `-z`) as the
/// first-entry start.
fn bundle_channel_pin(
    pin: &oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    world: &crate::map::boot::BundleWorld,
) -> Result<oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin, BootError> {
    let start = world.start();
    let floor = start
        .floor
        .checked_neg()
        .ok_or(BootError::ContentActivation("world bundle start floor"))?;
    Ok(
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::from_activation(
            pin.world_id(),
            pin.activation_sequence(),
            pin.server_artifact_digest(),
            pin.client_artifact_digest(),
            world.frame_binding_digest(pin.world_id()),
            world.map_revision_digest(),
            (i32::from(start.x), i32::from(start.y), i16::from(floor)),
        ),
    )
}

/// BUNDLE-COMBAT-ENABLE-1: the combat room of a bundle World, the qualified room's bundle view
/// over the Channel's bundle `cells` with the bundle's frame binding, map revision and start,
/// exactly as [`bundle_channel_pin`] puts them on the Channel pin. `None` (combat stays closed,
/// the World still serves) when the view does not bind.
fn bundle_combat_room(
    room: &crate::content::QualifiedNativeEntryRoom,
    world: &crate::map::boot::BundleWorld,
    world_id: WorldId,
    cells: &crate::content::NativeEntryMovementCells,
) -> Option<crate::content::QualifiedNativeEntryRoom> {
    let start = world.start();
    let view = start.floor.checked_neg().and_then(|floor| {
        room.bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: i16::from(floor),
            },
        )
    });
    event(&format!(
        "event=bundle_combat state={}",
        if view.is_some() {
            "enabled"
        } else {
            "disabled"
        }
    ));
    view
}

/// SPAWN-1a (CREATURE-AI-0 §6.2): the fixture World's spawn source is realized at Channel
/// activation, before the listener binds. A bundle World has no fixture spawn source.
fn realize_fixture_spawns(
    runtime: &mut ChannelRuntimeV1,
    spawn_source: Option<crate::content::NativeEntrySpawnSource>,
    bundle_world: bool,
) -> Result<usize, BootError> {
    let sources = spawn_source
        .filter(|_| !bundle_world)
        .map(|source| source.activation_facts())
        .into_iter()
        .collect();
    runtime
        .realize_activation_spawns(sources)
        .map_err(|_| BootError::Readiness("creature spawn realization"))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BootRaids {
    #[serde(rename = "post_save")]
    _post_save: serde::de::IgnoredAny,
    voice: [String; 4],
    #[serde(rename = "tower")]
    _tower: serde::de::IgnoredAny,
    #[serde(rename = "tower_stage")]
    _tower_stage: serde::de::IgnoredAny,
    #[serde(rename = "mage_stage")]
    _mage_stage: serde::de::IgnoredAny,
    #[serde(rename = "servant_stage")]
    _servant_stage: serde::de::IgnoredAny,
    #[serde(rename = "snow_stage")]
    _snow_stage: serde::de::IgnoredAny,
    #[serde(rename = "claim_stage")]
    _claim_stage: serde::de::IgnoredAny,
    #[serde(rename = "destruction_stage")]
    _destruction_stage: serde::de::IgnoredAny,
    #[serde(rename = "path_stage")]
    _path_stage: serde::de::IgnoredAny,
    #[serde(rename = "deepling_boss_stage")]
    _deepling_boss_stage: serde::de::IgnoredAny,
    #[serde(rename = "serpent_stage")]
    _serpent_stage: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static BOOT_RAIDS: std::sync::LazyLock<BootRaids> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/encounters/raids/boot-projection.json"
    ))
    .expect("invalid embedded encounters/raids/boot-projection.json")
});

#[cfg(test)]
#[test]
fn loads_boot_raids() {
    assert!(BOOT_RAIDS.voice.iter().all(|key| !key.is_empty()));
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WorldSpawns {
    #[serde(rename = "voice_prefix")]
    _voice_prefix: String,
    #[serde(rename = "wave_prefix")]
    _wave_prefix: String,
    #[serde(rename = "thornfire_prefix")]
    _thornfire_prefix: String,
    #[serde(rename = "waves")]
    _waves: [u8; 2],
    servant: String,
    mage: String,
    voice_respawn_ms: u64,
    mummy_respawn_ms: u64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static WORLD_SPAWNS: std::sync::LazyLock<WorldSpawns> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/encounters/raids/world-change-spawns.json"
    ))
    .expect("invalid embedded encounters/raids/world-change-spawns.json")
});

#[cfg(test)]
#[test]
fn loads_world_spawns() {
    assert!(WORLD_SPAWNS.voice_respawn_ms > 0 && WORLD_SPAWNS.mummy_respawn_ms > 0);
}

/// The Channel owner window an activation realizes at most one spawn window in
/// (`CREATUREAI0-RL-14`; the carrier's `spawn::OWNER_WINDOW_MICROS`).
const SPAWN_ACTIVATION_WINDOW_MICROS: u64 = 50_000;

/// SPAWN-1b (CREATURE-AI-0 §6.1, §6.2): a bundle World realizes the spawn family of its bundle
/// at Channel activation, before the listener binds, each bundle source as one runtime source.
/// Each creature's initial health is its served definition's maximum health; a creature the
/// active content does not serve refuses readiness. A point is blockable exactly when its
/// served creature profile is `blocked_by_nearby_players` (CREATURE-AI-0 §6.3; source
/// `spawn_monster.cpp:288`).
///
/// The activation is begun once (every registered ceiling checked, nothing admitted) and then
/// realized one `CREATUREAI0-RL-14` window (4,096 points) per 50 ms owner window, in canonical
/// order, on a boot-local monotonic owner clock: the loop waits for the next window boundary
/// between windows. Any refusal refuses readiness with nothing realized. Returns the creatures
/// realized and the windows used, or `None` when shutdown was requested meanwhile.
pub(crate) async fn realize_bundle_spawns(
    runtime: &mut ChannelRuntimeV1,
    world: &crate::map::boot::BundleWorld,
    thornfire_stage: u8,
    signalled: &CancellationToken,
) -> Result<Option<(usize, u64)>, BootError> {
    let refuse = || BootError::Readiness("creature spawn realization");
    let mut sources = world
        .activation_spawns_with_eligibility(
            |key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            },
            |key| runtime.bundle_spawn_eligibility(key),
        )
        .ok_or_else(refuse)?;
    let mut encounter_sources = Vec::new();
    if let Some(epoch) = world.base().layer_epoch() {
        if let Some((encounter, layer)) = world.broken_encounter() {
            use oteryn_error_codes::{FieldValue, Level, Line};
            emit(
                PROCESS,
                &Line::new(Level::Error, "node", "world_encounter_geometry")
                    .field("reset_epoch", FieldValue::U64(epoch))
                    .field("encounter", FieldValue::Token(encounter))
                    .field("layer", FieldValue::Token(layer)),
            );
            return Err(BootError::Readiness("world-change encounter geometry"));
        }
        let layers = world.base().active_layers();
        for encounter in oteryn_gameplay_world_change::owner::encounters::definitions() {
            let open = layers.contains(&encounter.open_layer);
            if !open && !layers.contains(&encounter.sealed_layer) {
                continue;
            }
            let (x, y, z) = encounter.home;
            let home = (i32::from(x), i32::from(y), i16::from(z));
            // Both layers own the home. Only the open layer adds a boss to it.
            for (points, _) in &mut sources {
                points.retain(|point| point.position != home);
            }
            if !open {
                continue;
            }
            let policy = runtime
                .companion_policy(&encounter.creature)
                .map_err(|_| refuse())?;
            encounter_sources.push((
                encounter.key.as_str(),
                epoch,
                (
                    vec![ActivationSpawnPoint::from((
                        home,
                        encounter.respawn_ms,
                        encounter.creature.clone(),
                        u64::try_from(policy.maximum_health).map_err(|_| refuse())?,
                        policy.blocked_by_nearby_players,
                    ))],
                    5_000,
                ),
            ));
        }
    }
    sources.retain(|(points, _)| !points.is_empty());
    let mut encounter_cohorts = Vec::new();
    for (key, epoch, source) in encounter_sources {
        let index = u16::try_from(sources.len()).map_err(|_| refuse())?;
        encounter_cohorts.push((index, key, epoch));
        sources.push(source);
    }
    let bindings =
        crate::durability::world_event::changes::counters::bindings().map_err(|_| refuse())?;
    for source in &bindings.spawn_sources {
        if runtime.world_change_cycles().is_none()
            || !oteryn_gameplay_world_change::owner::counter_admitted(source.kind)
        {
            continue;
        }
        let point = &source.point;
        let policy = runtime
            .companion_policy(&point.creature)
            .map_err(|_| refuse())?;
        sources.push((
            vec![ActivationSpawnPoint::from((
                (
                    i32::from(point.cell.x),
                    i32::from(point.cell.y),
                    i16::from(point.cell.floor),
                ),
                point.respawn_ms,
                point.creature.clone(),
                u64::try_from(policy.maximum_health).map_err(|_| refuse())?,
                policy.blocked_by_nearby_players,
            ))],
            5_000,
        ));
    }
    if thornfire_stage != 0 {
        use oteryn_gameplay_world_change::phase;
        let data = phase::membership().ok_or_else(refuse)?;
        let position = |(x, y, z): phase::Position| (i32::from(x), i32::from(y), i16::from(z));
        for (points, _) in &mut sources {
            points.retain(|point| {
                ![phase::RESTORED, phase::BURNING]
                    .into_iter()
                    .flat_map(|stage| data.homes(stage))
                    .any(|(at, creature, _)| {
                        point.position == position(*at) && &point.creature == creature
                    })
            });
        }
        sources.retain(|(points, _)| !points.is_empty());
    }
    let mut voice_sources = Vec::new();
    if runtime.world_change_cycles().is_some()
        && oteryn_gameplay_world_change::owner::counter_admitted(
            oteryn_gameplay_world_change::counter::CounterKind::TheirMastersVoice,
        )
    {
        use oteryn_gameplay_world::terrain_tools::{VOICE_MAGE_HOMES, VOICE_SERVANT_HOMES};
        for (homes, key, cohort) in [
            (
                VOICE_SERVANT_HOMES.as_slice(),
                BOOT_RAIDS.voice[2].as_str(),
                WORLD_SPAWNS.servant.as_str(),
            ),
            (
                VOICE_MAGE_HOMES.as_slice(),
                BOOT_RAIDS.voice[3].as_str(),
                WORLD_SPAWNS.mage.as_str(),
            ),
        ] {
            let policy = runtime.companion_policy(key).map_err(|_| refuse())?;
            for &(x, y, z) in homes {
                let index = u16::try_from(sources.len()).map_err(|_| refuse())?;
                voice_sources.push((index, cohort));
                sources.push((
                    vec![ActivationSpawnPoint::from((
                        (x, y, z),
                        WORLD_SPAWNS.voice_respawn_ms,
                        key.to_owned(),
                        u64::try_from(policy.maximum_health).map_err(|_| refuse())?,
                        policy.blocked_by_nearby_players,
                    ))],
                    5_000,
                ));
            }
        }
    }
    use oteryn_gameplay_world_change::counter::ordered_use::mummy;
    let mut mummy_sources = Vec::new();
    if runtime.world_change_cycles().is_some() {
        for ((x, y, floor), creature) in mummy::bindings().ok_or_else(refuse)?.homes() {
            let Some(tile) = u16::try_from(x)
                .ok()
                .zip(u16::try_from(y).ok())
                .zip(i8::try_from(-floor).ok())
                .and_then(|((x, y), floor)| world.base().tile(x, y, floor))
            else {
                continue;
            };
            if !tile.walkable() {
                return Err(refuse());
            }
            let policy = runtime.companion_policy(creature).map_err(|_| refuse())?;
            mummy_sources.push(u16::try_from(sources.len()).map_err(|_| refuse())?);
            sources.push((
                vec![ActivationSpawnPoint::from((
                    (x, y, floor),
                    WORLD_SPAWNS.mummy_respawn_ms,
                    creature.to_owned(),
                    u64::try_from(policy.maximum_health).map_err(|_| refuse())?,
                    false,
                ))],
                5_000,
            ));
        }
    }
    let mut thornfire_sources = Vec::new();
    if thornfire_stage != 0 {
        use oteryn_gameplay_world_change::phase;
        let data = phase::membership().ok_or_else(refuse)?;
        let position = |(x, y, z): phase::Position| (i32::from(x), i32::from(y), i16::from(z));
        let mut occupied: std::collections::BTreeSet<_> = sources
            .iter()
            .flat_map(|(points, _)| points.iter().map(|point| point.position))
            .collect();
        for (ordinal, &((x, y, z), ref creature, respawn)) in
            data.homes(thornfire_stage).iter().enumerate()
        {
            // Anchor to the original cell if available, then the nearest walkable
            // retained tile on the same floor. The cohort keeps the original home.
            let anchor = (0..=8_u16).find_map(|radius| {
                (x.saturating_sub(radius)..=x.saturating_add(radius)).find_map(|ax| {
                    (y.saturating_sub(radius)..=y.saturating_add(radius)).find_map(|ay| {
                        let at = position((ax, ay, z));
                        let tile = crate::map::overlay::TilePos {
                            x: ax,
                            y: ay,
                            floor: -z,
                        };
                        (ax.abs_diff(x).max(ay.abs_diff(y)) == radius
                            && world.enterable(tile)
                            && world
                                .base()
                                .tile(ax, ay, -z)
                                .is_some_and(|tile| !tile.protection_zone())
                            && !occupied.contains(&at))
                        .then_some(at)
                    })
                })
            });
            let Some(anchor) = anchor else {
                continue;
            };
            let policy = runtime.companion_policy(creature).map_err(|_| refuse())?;
            occupied.insert(anchor);
            if thornfire_stage == phase::RESTORED {
                thornfire_sources.push((
                    u16::try_from(sources.len()).map_err(|_| refuse())?,
                    format!("thornfire.home.{ordinal}"),
                ));
            }
            sources.push((
                vec![ActivationSpawnPoint::from((
                    anchor,
                    respawn,
                    creature.clone(),
                    u64::try_from(policy.maximum_health).map_err(|_| refuse())?,
                    policy.blocked_by_nearby_players,
                ))],
                5_000,
            ));
        }
    }
    let variants = daily_world_changes::append_variant_spawns(runtime, world, &mut sources)
        .map_err(|_| refuse())?;
    let source_count = sources.len();
    let realized =
        realize_activation_paced_with_guards(runtime, sources, variants.guards, signalled).await?;
    if realized.is_some() {
        if let Some((_, cycles)) = runtime.world_change_cycles()
            && let Some(&generation) = cycles.get("thornfire")
        {
            for (source, cohort) in thornfire_sources {
                runtime
                    .bind_world_spawn_source(source, &cohort, generation)
                    .map_err(|_| refuse())?;
            }
        }
        for (source, key, epoch) in encounter_cohorts {
            runtime
                .bind_world_spawn_source(source, key, epoch)
                .map_err(|_| refuse())?;
        }
        for (source, cohort) in voice_sources {
            runtime
                .bind_world_spawn_source(source, cohort, 1)
                .map_err(|_| refuse())?;
        }
        if !variants.cohorts.is_empty() {
            let epoch = world.base().layer_epoch().ok_or_else(refuse)?;
            for (source, cohort) in variants.cohorts {
                runtime
                    .bind_world_spawn_source(source, cohort, epoch)
                    .map_err(|_| refuse())?;
            }
        }
        boot_report::loaded(Step::Spawns, source_count);
        for source in mummy_sources {
            runtime
                .bind_world_spawn_source(source, mummy::KEY, 1)
                .map_err(|_| refuse())?;
        }
    }
    Ok(realized)
}

/// Realizes `sources` as one activation paced at most one `CREATUREAI0-RL-14` window per
/// 50 ms owner window (see [`realize_bundle_spawns`]).
#[cfg(test)]
async fn realize_activation_paced(
    runtime: &mut ChannelRuntimeV1,
    sources: Vec<crate::map::boot::BundleSpawnFacts>,
    signalled: &CancellationToken,
) -> Result<Option<(usize, u64)>, BootError> {
    realize_activation_paced_with_guards(runtime, sources, Default::default(), signalled).await
}

async fn realize_activation_paced_with_guards(
    runtime: &mut ChannelRuntimeV1,
    sources: Vec<crate::map::boot::BundleSpawnFacts>,
    mut guards: std::collections::BTreeMap<u16, Vec<daily_world_changes::GuardHome>>,
    signalled: &CancellationToken,
) -> Result<Option<(usize, u64)>, BootError> {
    use oteryn_gameplay_entities::carrier::SpawnDefinition;
    let refuse = || BootError::Readiness("creature spawn realization");
    let dormant = guards.len();
    if guards.is_empty() {
        runtime
            .begin_activation_spawn_sources(sources)
            .map_err(|_| refuse())?;
    } else {
        let definitions = sources
            .into_iter()
            .enumerate()
            .map(|(index, source)| {
                let index = u16::try_from(index)
                    .map_err(|_| crate::foundation::CarrierError::CapacityExceeded)?;
                let definition = SpawnDefinition::from_activation_source(source)?;
                match guards.remove(&index) {
                    Some(guard_homes) => definition.with_kill_prerequisites(guard_homes),
                    None => Ok(definition),
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| refuse())?;
        if !guards.is_empty() {
            return Err(refuse());
        }
        runtime
            .begin_spawn_definitions(definitions)
            .map_err(|_| refuse())?;
    }
    let origin = tokio::time::Instant::now();
    let mut windows = 0u64;
    loop {
        let now = u64::try_from(origin.elapsed().as_micros()).unwrap_or(u64::MAX);
        let progress = runtime
            .realize_activation_spawn_window(now)
            .map_err(|_| refuse())?;
        if progress.realized > 0 {
            windows += 1;
        }
        if progress.remaining == 0 {
            return Ok(Some((
                progress.realized_total.saturating_sub(dormant),
                windows,
            )));
        }
        let next = (now / SPAWN_ACTIVATION_WINDOW_MICROS)
            .saturating_add(1)
            .saturating_mul(SPAWN_ACTIVATION_WINDOW_MICROS);
        let wake = origin + Duration::from_micros(next);
        if first(tokio::time::sleep_until(wake), signalled.cancelled())
            .await
            .is_none()
        {
            return Ok(None);
        }
    }
}

fn enforcement_startup(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    other_identities: impl FnOnce() -> Result<Vec<(&'static str, Vec<u8>)>, BootError>,
) -> Result<
    Option<oteryn_gameplay_social::platform_streams::enforcement::transport::Clients>,
    BootError,
> {
    use oteryn_gameplay_social::platform_streams::enforcement::transport::Clients;
    let clients = Clients::from_lookup(lookup)
        .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    if let Some(clients) = &clients {
        clients
            .check_other_identities(&other_identities()?)
            .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    }
    Ok(clients)
}

/// The IP ban clients, when their switch is on.
fn ip_ban_startup(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    other_identities: impl FnOnce() -> Result<Vec<(&'static str, Vec<u8>)>, BootError>,
) -> Result<
    Option<oteryn_gameplay_social::platform_streams::enforcement::transport::Clients>,
    BootError,
> {
    let clients = oteryn_gameplay_social::platform_streams::ip_ban::clients(lookup)
        .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    if let Some(clients) = &clients {
        clients
            .check_other_identities(&other_identities()?)
            .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    }
    Ok(clients)
}

/// The Premium scroll publisher's client, when its switch is on.
fn premium_scroll_startup(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    other_identities: impl FnOnce() -> Result<Vec<(&'static str, Vec<u8>)>, BootError>,
) -> Result<Option<crate::premium::scroll_grants::Client>, BootError> {
    let client = crate::premium::scroll_grants::Client::from_lookup(lookup)
        .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    if let Some(client) = &client {
        client
            .check_other_identities(&other_identities()?)
            .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    }
    Ok(client)
}

fn log_locator_identity_error(config: &NodeConfig, started: tokio::time::Instant) {
    use crate::native_admission_source::recovery_locator::OPERATION;
    event_traced(
        &format!(
            "event={OPERATION} world_id={} channel_id={} result=invalid_identity elapsed_ms={}",
            config.scope.world_id,
            config.scope.channel_id,
            started.elapsed().as_millis(),
        ),
        None,
    );
}

fn load_recovery_locator(
    config: &NodeConfig,
    locator: &super::config::RecoveryLocatorConfig,
    native_leaves: &[CertificateDer<'static>],
    gameplay_chain: &[CertificateDer<'static>],
    roots: &[CertificateDer<'static>],
    owner: u32,
    coin_leaf: Option<&CertificateDer<'static>>,
) -> Result<PreparedRecoveryLocator, BootError> {
    const CERT: &str = "platform.recovery_locator.client_certificate_file";
    const KEY: &str = "platform.recovery_locator.client_key_file";
    let read_chain = |key, path: &Path| {
        certificates(&read_file(
            key,
            path,
            FileClass::Secret,
            owner,
            MAX_PEM_BYTES,
        )?)
        .map_err(|_| invalid(key))
    };
    let chain = read_chain(CERT, &locator.client_certificate_file).and_then(|chain| {
        leaf_spki(&chain).ok_or_else(|| invalid(CERT))?;
        Ok(chain)
    });
    let key = read_file(
        KEY,
        &locator.client_key_file,
        FileClass::Secret,
        owner,
        MAX_GAMEPLAY_KEY_BYTES,
    )
    .map_err(BootError::from)
    .and_then(|pem| private_key(KEY, &pem));
    let others = native_leaves
        .iter()
        .map(std::slice::from_ref)
        .chain(std::iter::once(gameplay_chain))
        .chain(coin_leaf.map(std::slice::from_ref))
        .collect::<Vec<_>>();
    // An unusable certificate can still accompany a readable, reused key.
    let key_conflicts = key
        .as_ref()
        .is_ok_and(|key| private_key_conflicts(key.clone_key(), &others));
    let certificate_conflicts = chain
        .as_ref()
        .is_ok_and(|chain| certificate_key_conflicts(chain, &others));
    if key_conflicts {
        return Err(invalid(KEY));
    }
    if certificate_conflicts {
        return Err(invalid(CERT));
    }
    let platform = &config.platform;
    let chain = chain?;
    let leaf = platform_client_leaf(&chain, CERT)?;
    let descriptor = RecoveryLocatorDescriptor::new(
        (platform.endpoint.ip().to_string(), platform.endpoint.port()),
        platform.peer_name.clone(),
        roots.to_vec(),
        chain,
        key?,
        &others,
    )
    .map_err(|_| invalid("platform.recovery_locator"))?;
    Ok(PreparedRecoveryLocator { descriptor, leaf })
}

fn platform_client_identity_paths(config: &NodeConfig) -> Vec<(&'static str, &Path)> {
    let platform = &config.platform;
    let mut paths: Vec<(&'static str, &Path)> = vec![(
        "platform.client_certificate_file",
        &platform.client_certificate_file,
    )];
    if let Some(v) = &platform.store {
        paths.push((STORE_CLIENT_CERTIFICATE, &v.client_certificate_file));
    }
    if let Some(v) = &platform.prey_store_v2 {
        paths.push((PREY_STORE_CLIENT_CERTIFICATE, &v.client_certificate_file));
    }
    if let Some(v) = &platform.bootstrap_intents {
        paths.push((
            "platform.bootstrap_intents.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = &platform.runtime_status {
        paths.push((
            "platform.runtime_status.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = &platform.account_characters {
        paths.push((
            "platform.account_characters.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = &platform.character_commands {
        paths.push((
            "platform.character_commands.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = platform
        .character_services
        .as_ref()
        .filter(|_| platform.services_v2_enabled)
    {
        paths.push((
            "platform.character_services.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = &platform.bazaar {
        paths.push((
            "platform.bazaar.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = platform.public_projections.as_ref().filter(|v| v.enabled) {
        paths.push((
            "platform.public_projections.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = platform.world_event_outcomes.as_ref().filter(|v| v.enabled) {
        paths.push((
            "platform.world_event_outcomes.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    if let Some(v) = config
        .journal
        .as_ref()
        .filter(|_| config.game_journal_items_export_enabled)
    {
        paths.push((
            "journal.client_certificate_file",
            &v.client_certificate_file,
        ));
    }
    paths
}

fn platform_client_identities(
    config: &NodeConfig,
) -> Result<Vec<(&'static str, Vec<u8>)>, BootError> {
    let identities = platform_client_identity_paths(config)
        .into_iter()
        .map(|(key, path)| {
            read_file(key, path, FileClass::Secret, effective_uid(), MAX_PEM_BYTES)
                .map(|pem| (key, pem))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(identities)
}

pub(crate) fn check_prepared_stream_identities<'leaf>(
    pullers: &[StreamPuller],
    native: impl IntoIterator<Item = &'leaf CertificateDer<'static>>,
) -> Result<(), crate::premium::client::ClientConfigError> {
    use oteryn_gameplay_social::platform_streams::LOYALTY_IDENTITY_VAR;
    let mut loyalty_conflict = None;
    for leaf in native {
        for puller in pullers {
            let (key, prepared) = puller.prepared_identity();
            if leaf == prepared {
                let error = crate::premium::client::ClientConfigError::Invalid(key);
                if key != LOYALTY_IDENTITY_VAR {
                    return Err(error);
                }
                loyalty_conflict = Some(error);
            }
        }
    }
    loyalty_conflict.map_or(Ok(()), Err)
}

pub(crate) fn prepare_platform_stream_clients<'leaf>(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    native: impl IntoIterator<Item = &'leaf CertificateDer<'static>>,
) -> Result<
    (
        Option<crate::premium::client::PremiumSnapshotClient>,
        Vec<StreamPuller>,
    ),
    BootError,
> {
    let prepared_premium = oteryn_gameplay_social::platform_streams::prepare_premium_snapshot(
        &lookup,
    )
    .unwrap_or_else(|error| {
        coded_event(
            &format!("event=premium_snapshot_client_disabled reason={error}"),
            BootErrorKind::ConfigInvalid,
        );
        None
    });
    let premium_leaf = prepared_premium.as_ref().map(|(_, leaf)| leaf.as_str());
    let stream_pullers = security_stream_startup(lookup, premium_leaf, native)?;
    Ok((prepared_premium.map(|(client, _)| client), stream_pullers))
}

pub(crate) fn security_stream_startup<'leaf>(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    premium_leaf: Option<&str>,
    native: impl IntoIterator<Item = &'leaf CertificateDer<'static>>,
) -> Result<Vec<oteryn_gameplay_social::platform_streams::StreamPuller>, BootError> {
    use oteryn_gameplay_social::platform_streams::{
        NAME_LOCKS_ENABLED_VAR, SANCTIONS_ENABLED_VAR, SECURITY_REVOCATIONS_ENABLED_VAR,
        StreamPuller, enabled,
    };
    let sanctions = enabled(SANCTIONS_ENABLED_VAR, lookup(SANCTIONS_ENABLED_VAR))
        .map_err(|_| invalid(SANCTIONS_ENABLED_VAR))?;
    let revocations = enabled(
        SECURITY_REVOCATIONS_ENABLED_VAR,
        lookup(SECURITY_REVOCATIONS_ENABLED_VAR),
    )
    .map_err(|_| invalid(SECURITY_REVOCATIONS_ENABLED_VAR))?;
    let name_locks = enabled(NAME_LOCKS_ENABLED_VAR, lookup(NAME_LOCKS_ENABLED_VAR))
        .map_err(|_| invalid(NAME_LOCKS_ENABLED_VAR))?;
    match StreamPuller::from_startup_lookup_with_native(
        lookup,
        |error| {
            coded_event(
                &format!("event=platform_loyalty_stream_disabled reason={error}"),
                BootErrorKind::ConfigInvalid,
            )
        },
        premium_leaf,
        |pullers| check_prepared_stream_identities(pullers, native),
    ) {
        Ok(pullers) => Ok(pullers),
        Err(crate::premium::client::ClientConfigError::Invalid(key))
            if sanctions || revocations || name_locks =>
        {
            Err(invalid(key))
        }
        Err(error) => {
            coded_event(
                &format!("event=platform_streams_disabled reason={error}"),
                BootErrorKind::ConfigInvalid,
            );
            Ok(Vec::new())
        }
    }
}

fn profile_b_startup(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    others: impl FnOnce() -> Result<Vec<(&'static str, Vec<u8>)>, BootError>,
) -> Result<
    Option<Box<oteryn_gameplay_social::platform_streams::profile_b::transport::Clients>>,
    BootError,
> {
    use oteryn_gameplay_social::platform_streams::profile_b::transport::Clients;
    let clients = Clients::from_lookup(lookup)
        .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    if let Some(clients) = &clients {
        clients
            .check_other_identities(&others()?)
            .map_err(|crate::premium::client::ClientConfigError::Invalid(key)| invalid(key))?;
    }
    Ok(clients.map(Box::new))
}

async fn enforcement_store_startup(
    enabled: bool,
    check: impl Future<
        Output = Result<
            oteryn_gameplay_social::platform_streams::enforcement::worker::Reply,
            DurabilityError,
        >,
    >,
) -> Result<(), BootError> {
    use oteryn_gameplay_social::platform_streams::enforcement::worker::Reply;
    if !enabled {
        return Ok(());
    }
    match check.await {
        Ok(Reply::Cursor(_, _)) => Ok(()),
        _ => Err(invalid("game_platform_enforcement_configuration")),
    }
}

async fn enforcement_owner<T, D, TF, DF>(
    mut receiver: tokio::sync::mpsc::Receiver<
        oteryn_gameplay_social::platform_streams::enforcement::worker::StoreRequest,
    >,
    transact: T,
    decide: D,
) where
    T: Fn(oteryn_gameplay_social::platform_streams::enforcement::worker::Action) -> TF,
    D: Fn(Vec<u8>) -> DF,
    TF: Future<
        Output = Result<oteryn_gameplay_social::platform_streams::enforcement::worker::Reply, ()>,
    >,
    DF: Future<Output = Result<Vec<u8>, ()>>,
{
    use oteryn_gameplay_social::platform_streams::enforcement::worker::StoreRequest;
    while let Some(request) = receiver.recv().await {
        match request {
            StoreRequest::Transact(action, reply) => {
                let pass = pass(Worker::Enforcement, "enforcement_store_pass", None);
                let result = transact(action).await;
                pass.finish(result.is_ok());
                let _ = reply.send(result);
            }
            StoreRequest::Decide(raw, reply) => {
                let pass = pass(Worker::Enforcement, "enforcement_decision_pass", None);
                let result = decide(raw).await;
                pass.finish(result.is_ok());
                let _ = reply.send(result);
            }
        }
    }
    std::future::pending::<()>().await
}

async fn boot_and_serve(
    root: &DurabilityRoot,
    material: &Material,
    bundle: Option<crate::map::boot::CheckedBundle>,
    npc_boot: Option<bundle_npcs::NpcBoot>,
    signalled: &CancellationToken,
) -> Result<(), BootError> {
    let config = &material.config;
    boot_report::start(Step::Platform);
    let journal = journal_worker::prepare(config, &material.gameplay_chain);
    journal_worker::check_further(
        journal.as_ref(),
        material
            .further
            .iter()
            .map(channel_set::FurtherChannel::gameplay_chain),
    )?;
    let (premium_client, stream_pullers) = prepare_platform_stream_clients(
        |key| std::env::var_os(key),
        material
            .platform_client_leaves
            .iter()
            .chain(journal.iter().map(|publication| &publication.leaf)),
    )?;
    let profile_b_clients = profile_b_startup(
        |key| std::env::var_os(key),
        || platform_client_identities(config),
    )?;
    let enforcement_clients = enforcement_startup(
        |key| std::env::var_os(key),
        || platform_client_identities(config),
    )?;
    let ip_ban_clients = ip_ban_startup(
        |key| std::env::var_os(key),
        || platform_client_identities(config),
    )?;
    let premium_scroll_client = premium_scroll_startup(
        |key| std::env::var_os(key),
        || platform_client_identities(config),
    )?;
    let bulletin_source = std::env::var_os("OTERYN_BULLETIN_FILE").and_then(|path| {
        match crate::gameplay_transport::bulletin::BulletinSource::new(path.into()) {
            Ok(source) => Some(std::sync::Arc::new(source)),
            Err(_) => {
                emit(
                    PROCESS,
                    &oteryn_error_codes::Line::new(
                        oteryn_error_codes::Level::Warn,
                        "node",
                        "bulletin_source_unavailable",
                    )
                    .code(BootErrorKind::ConfigInvalid.code()),
                );
                None
            }
        }
    });
    boot_report::ok(Step::Platform);
    let parts = channel_set::parts(material);
    boot_report::start(Step::ResetRecord);
    let Some(epoch) = first(
        world_cutover::check_epoch(root, config, material.world, bundle.as_ref()),
        signalled.cancelled(),
    )
    .await
    else {
        stopped_before_ready();
        return Ok(());
    };
    boot_report::complete(Step::ResetRecord, epoch)?;
    // A check that refuses this server, its database or its World belongs above this line:
    // registration uses up the launch authorization and fences the serving node.
    boot_report::start(Step::Registration);
    let Some(proof) = first(register(root, &material.launch), signalled.cancelled()).await else {
        stopped_before_ready();
        return Ok(());
    };
    let proof = boot_report::complete(Step::Registration, proof)?;
    boot_report::start(Step::ServingConfig);
    // Serving configuration must reject boot before any ready publication.
    let cast = crate::gameplay_transport::cast::CastRuntimeConfig::from_env(
        *proof.fact().node_id().as_bytes(),
    )
    .map_err(|_| BootError::Serve)?;
    let coins = material.coins.lock().map_err(|_| BootError::Serve)?.take();
    let (coins, worker_coins) = coins.map_or((None, None), |[gameplay, worker]| {
        (Some(gameplay), Some(worker))
    });
    let mut channel_coins = vec![coins];
    channel_coins.extend(channel_set::take_coins(material)?);
    let locator_material = material.runtime_status.as_ref().and_then(|reporting| {
        let prepared = reporting.recovery_locator.lock().ok()?.take()?;
        let peers = premium_client
            .iter()
            .map(|client| client.client_leaf())
            .chain(
                stream_pullers
                    .iter()
                    .map(|puller| puller.prepared_identity().1),
            )
            .chain(
                enforcement_clients
                    .iter()
                    .chain(&ip_ban_clients)
                    .flat_map(|clients| clients.serving_leaves()),
            )
            .chain(
                profile_b_clients
                    .iter()
                    .flat_map(|clients| clients.serving_leaves()),
            );
        let started = tokio::time::Instant::now();
        match prepared.for_serving(cast.as_ref(), journal.as_ref(), peers) {
            Ok(descriptor) => Some(descriptor),
            Err(_) => {
                log_locator_identity_error(config, started);
                None
            }
        }
    });
    // One client identity reports the locators of every Channel, one exchange at a time.
    let locator_material =
        locator_material.map(|descriptor| std::sync::Arc::new(tokio::sync::Mutex::new(descriptor)));
    let casts = channel_set::share_cast(cast, parts.len());
    boot_report::ok(Step::ServingConfig);
    with_retries(
        root,
        (Step::Staff, BootErrorKind::ServeConfigRejected),
        config.boot_pass_deadline(),
        boot_step_retryable,
        root_busy,
        || root.configure_staff(config.staff.clone()),
    )
    .await
    .map_err(|_| BootError::Serve)?;
    let evidence = &material.evidence;
    boot_report::start(Step::Custody);
    boot_report::complete(
        Step::Custody,
        establish_custody(root, &proof, material, evidence).await,
    )?;
    // D3 step 5.
    boot_report::start(Step::CharacterFence);
    let store = CharacterRecoveryStore::open(
        &config.character.fence_directory,
        config.character.authority_scope_id.clone(),
        config.character.issuer_identity.clone(),
    )
    .map_err(|_| BootError::CharacterAuthority)?;
    let seal = store
        .seal_current()
        .map_err(|_| BootError::CharacterAuthority)?;
    let seal = &seal;
    boot_report::ok(Step::CharacterFence);
    let authority = with_retries(
        root,
        (
            Step::CharacterAuthority,
            BootErrorKind::CharacterAuthorityUnavailable,
        ),
        config.boot_pass_deadline(),
        character_authority_retryable,
        holder_busy,
        || root.open_character_authority(seal),
    )
    .await
    .map_err(|_| BootError::CharacterAuthority)?;
    event("event=character_authority state=open");
    enforcement_store_startup(enforcement_clients.is_some(), async {
        with_retries(
            root,
            (Step::Enforcement, BootErrorKind::ServeConfigRejected),
            config.boot_pass_deadline(),
            boot_step_retryable,
            root_busy,
            || {
                root.enforcement_transport(
                    &authority,
                    oteryn_gameplay_social::platform_streams::enforcement::worker::Action::Cursor {
                        reconcile: false,
                    },
                )
            },
        )
        .await
    })
    .await?;
    if ip_ban_clients.is_some() {
        // An enabled profile without its reviewed policy row would close admission silently.
        with_retries(
            root,
            (Step::Enforcement, BootErrorKind::ServeConfigRejected),
            config.boot_pass_deadline(),
            boot_step_retryable,
            root_busy,
            || {
                root.platform_ip_ban(
                    &authority,
                    &proof,
                    oteryn_gameplay_social::platform_streams::ip_ban::Action::Cursor {
                        reconcile: false,
                    },
                )
            },
        )
        .await
        .map_err(|_| invalid("game_platform_ip_ban_configuration"))?;
    }

    // Every Channel is assigned before the World reset retires the old epoch, because that
    // step waits for the whole World. They share the one wait.
    let mut assignment_wait = Duration::from_millis(config.scope.assignment_wait_ms);
    let assignments_until = tokio::time::Instant::now() + assignment_wait;
    let mut assignments = Vec::with_capacity(parts.len());
    let name_channel = |channel: ChannelId| {
        if parts.len() > 1 {
            boot_report::channel(Some(uuid_text(channel.as_bytes())));
        }
    };
    for part in &parts {
        name_channel(part.channel);
        boot_report::start(Step::Assignment);
        let Some(assignment) = first(
            await_assignment(
                root,
                &proof,
                RuntimeScopeRefV1::channel(material.world, part.channel),
                assignment_wait,
            ),
            signalled.cancelled(),
        )
        .await
        else {
            stopped_before_ready();
            return Ok(());
        };
        assignments.push(boot_report::complete(Step::Assignment, assignment)?);
        assignment_wait = assignments_until
            .saturating_duration_since(tokio::time::Instant::now())
            .max(ASSIGNMENT_POLL);
    }
    boot_report::channel(None);
    let fact = proof.fact();
    // The controller holds the active generation for the whole serve lifetime; the Channel
    // runtime pins exactly that generation.
    boot_report::start(Step::Reset);
    if let Err(refusal) = world_reset::check_schedules() {
        return boot_report::complete_detailed(Step::Reset, Err(refusal));
    }
    let Some(reset_recovery) = first(
        world_reset::recover_retiring(
            root,
            config,
            material.world,
            &authority,
            &proof,
            bundle.as_ref(),
        ),
        signalled.cancelled(),
    )
    .await
    else {
        stopped_before_ready();
        return Ok(());
    };
    let reset_epoch = boot_report::complete(Step::Reset, reset_recovery)?;
    boot_report::start(Step::Channel);
    let mut channels = Vec::with_capacity(parts.len());
    let mut timed_npcs = Vec::with_capacity(parts.len());
    let mut bundle = bundle;
    for (part, assignment) in parts.iter().zip(&assignments) {
        name_channel(part.channel);
        let channel = channel_boot::prepare_channel(channel_boot::ChannelBoot {
            root,
            material,
            part,
            proof: &proof,
            assignment,
            bundle: bundle.take(),
            first: channels.first(),
            npc_boot: npc_boot.as_ref(),
            reset_epoch,
            signalled,
        })
        .await;
        let Some((channel, timed)) = channel? else {
            return Ok(());
        };
        channels.push(channel);
        timed_npcs.push(timed);
    }
    boot_report::channel(None);
    boot_report::ok(Step::Channel);
    let first_channel = channels.first().ok_or(BootError::Serve)?;
    if signalled.is_cancelled() {
        stopped_before_ready();
        return Ok(());
    }
    // The operator assigns this single-use scope with the ordinary control
    // writer. This node can only publish readiness for its own incarnation.
    let activity_readiness = match std::env::var_os("OTERYN_ACTIVITY_INSTANCE_ID") {
        None => None,
        Some(raw) => {
            let instance = raw
                .to_str()
                .and_then(super::uuid_bytes)
                .and_then(|id| RuntimeScopeRefV1::instance(material.world, id).ok())
                .ok_or(BootError::Readiness("invalid activity instance id"))?;
            if first_channel.soulpit_template.is_none() {
                return Err(BootError::Readiness("Soulpit template unavailable"));
            }
            let Some(allocation) = first(
                await_assignment(
                    root,
                    &proof,
                    instance,
                    Duration::from_millis(config.scope.assignment_wait_ms),
                ),
                signalled.cancelled(),
            )
            .await
            else {
                stopped_before_ready();
                return Ok(());
            };
            Some(Readiness {
                root,
                proof: &proof,
                scope: instance,
                generation: allocation?.ownership_generation,
                activation_sequence: first_channel
                    .active_content
                    .active()
                    .ok_or(BootError::ContentActivation("active generation"))?
                    .activation_sequence(),
                config,
            })
        }
    };
    // D3 step 7: bind configured listeners before publishing readiness.
    boot_report::start(Step::Bind);
    let metrics_listener = match &config.metrics {
        Some(metrics) => Some(
            super::metrics_http::bind(metrics.address)
                .await
                .map_err(|_| BootError::Bind("metrics listener"))?,
        ),
        None => None,
    };
    let mut listeners = Vec::with_capacity(parts.len());
    for part in &parts {
        listeners.push(
            TcpListener::bind(part.config.listener.address)
                .await
                .map_err(|_| BootError::Bind("gameplay listener"))?,
        );
    }
    prepare_control_socket(&config.control.socket_path)?;
    let control = UnixListener::bind(&config.control.socket_path)
        .map_err(|_| BootError::Bind("control socket"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            &config.control.socket_path,
            std::fs::Permissions::from_mode(0o600),
        )
        .map_err(|_| BootError::Bind("control socket mode"))?;
    }
    for listener in &listeners {
        let bound_address = listener
            .local_addr()
            .map_err(|_| BootError::Bind("gameplay listener address"))?;
        event(&format!("event=listener_bound address={bound_address}"));
    }
    boot_report::ok(Step::Bind);
    // The activity instance stands beside the first Channel.
    let mut activity_readiness = activity_readiness;
    let mut readiness = Vec::with_capacity(parts.len());
    for ((part, assignment), channel) in parts.iter().zip(&assignments).zip(&channels) {
        readiness.push(BootReadiness {
            channel: Readiness {
                root,
                proof: &proof,
                scope: RuntimeScopeRefV1::channel(material.world, part.channel),
                generation: assignment.ownership_generation,
                activation_sequence: channel
                    .active_content
                    .active()
                    .ok_or(BootError::ContentActivation("active generation"))?
                    .activation_sequence(),
                config: part.config,
            },
            activity: activity_readiness.take(),
        });
    }
    // A signal while binding: never publish ready after shutdown was requested.
    if signalled.is_cancelled() {
        let _ = std::fs::remove_file(&config.control.socket_path);
        stopped_before_ready();
        return Ok(());
    }
    boot_report::start(Step::Readiness);
    // Every Channel is published or none: `attempted` counts those a withdrawal has to cover.
    let attempted = std::cell::Cell::new(0);
    let committed = match first(
        async {
            let mut publications = Vec::with_capacity(readiness.len());
            for readiness in &readiness {
                attempted.set(attempted.get() + 1);
                publications.push(readiness.publish().await?);
            }
            Ok::<_, BootError>(publications)
        },
        signalled.cancelled(),
    )
    .await
    {
        Some(Ok(publications)) => publications,
        failure => {
            // Cancellation or a lost response can follow a committed ready=true.
            // Withdraw even when the publication's outcome is still unknown.
            let withdrawn = channel_set::withdraw(
                readiness.iter().take(attempted.get()),
                tokio::time::Instant::now() + SHUTDOWN_BUDGET,
            )
            .await;
            let _ = std::fs::remove_file(&config.control.socket_path);
            for (channel, activity) in withdrawn {
                channel?;
                activity?;
            }
            if let Some(Err(error)) = failure {
                return Err(error);
            }
            stopped_before_ready();
            return Ok(());
        }
    };
    boot_report::ok(Step::Readiness);
    // Claim/restore the World occurrence at native boot after the same
    // readiness fence used by live scheduler ticks becomes current.
    for (part, channel) in parts.iter().zip(&channels) {
        if channel.bundle.is_none() {
            continue;
        }
        use oteryn_error_codes::{FieldValue, Level, Line};
        use oteryn_gameplay_world::bank_robbery;
        let scope_generation = channel.runtime.lock().await.binding().scope_generation();
        let projection = match bank_robbery::loaded(&channel.movement_cells) {
            Ok(sites) => {
                root.poll_bank_robbery(
                    &authority,
                    &proof,
                    RuntimeScopeRefV1::channel(material.world, part.channel),
                    scope_generation,
                    reset_epoch,
                    sites,
                )
                .await
            }
            Err(error) => Err(error),
        };
        match projection {
            Ok(robbery) => {
                if let Some(robbery) = robbery {
                    let mut runtime = channel.runtime.lock().await;
                    if let Err(error) =
                        bank_robbery::project(&mut runtime, &channel.movement_cells, robbery)
                    {
                        emit(
                            PROCESS,
                            &Line::new(Level::Warn, "node", "bank_robbery_boot")
                                .code(BootErrorKind::ReadinessFailed.code())
                                .field("state", FieldValue::Token("retry"))
                                .field("error", FieldValue::Owned(format!("{error:?}"))),
                        );
                    }
                }
            }
            Err(error) => emit(
                PROCESS,
                &Line::new(Level::Warn, "node", "bank_robbery_boot")
                    .code(BootErrorKind::ReadinessFailed.code())
                    .field("state", FieldValue::Token("retry"))
                    .field("error", FieldValue::Owned(error.to_string())),
            ),
        }
    }
    // Contract §8.1: report the committed publication; never gates serving.
    let reporters: Vec<_> = parts
        .iter()
        .zip(&assignments)
        .zip(&committed)
        .map(|((part, assignment), committed)| {
            material.runtime_status.as_ref().map(|reporting| {
                super::runtime_status::start_platform(
                    reporting.status.clone(),
                    super::runtime_status::Reported {
                        world_id: part.config.scope.world_id.clone(),
                        channel_id: part.config.scope.channel_id.clone(),
                        node_id: uuid_text(fact.node_id().as_bytes()),
                        epoch: reporting.epoch,
                    },
                    root.clone(),
                    assignment.scope,
                    fact,
                    assignment.ownership_generation,
                    committed,
                    config
                        .platform
                        .runtime_status
                        .as_ref()
                        .filter(|status| status.event_instances_enabled)
                        .map(|_| proof.clone()),
                )
            })
        })
        .collect();
    let mut _recovery_locators = Vec::with_capacity(parts.len());
    for (part, assignment) in parts.iter().zip(&assignments) {
        let locator_started = tokio::time::Instant::now();
        let recovery_locator = material.runtime_status.as_ref().and_then(|reporting| {
            let descriptor = locator_material.clone()?;
            let epoch = i64::try_from(reporting.epoch)
                .ok()
                .filter(|epoch| (1..=MAX_COUNTER).contains(epoch))?;
            recovery_locator::start(
                root,
                assignment.clone(),
                fact,
                epoch,
                config.readiness.source_authority.clone(),
                descriptor,
                signalled.clone(),
            )
        });
        if recovery_locator.is_none() {
            use crate::native_admission_source::recovery_locator::OPERATION;
            event_traced(
                &format!(
                    "event={OPERATION} world_id={} channel_id={} result=delivery_disabled elapsed_ms={}",
                    part.config.scope.world_id,
                    part.config.scope.channel_id,
                    locator_started.elapsed().as_millis(),
                ),
                None,
            );
        }
        _recovery_locators.push(recovery_locator);
    }
    // D3 step 9: three loops under one shutdown token.
    let shutdown = CancellationToken::new();
    crate::gameplay_transport::set_monster_planning(
        config.scope.monster_planning().ok_or(BootError::Serve)?,
    );
    let mut listener_configs = Vec::with_capacity(parts.len());
    for part in &parts {
        listener_configs.push(GameplayListenerConfig {
            bulletin_source: bulletin_source.clone(),
            server_motd: config.server_motd.clone(),
            certificates: part.gameplay_chain.to_vec(),
            private_key: part.gameplay_key.clone_key(),
            max_connections: usize::try_from(config.listener.max_connections)
                .map_err(|_| BootError::Serve)?,
            max_players: part
                .config
                .scope
                .max_players
                .map(usize::try_from)
                .transpose()
                .map_err(|_| BootError::Serve)?,
            max_handshake_units: usize::try_from(config.listener.max_handshake_units)
                .map_err(|_| BootError::Serve)?,
            entry_deadline: Duration::from_millis(config.listener.entry_deadline_ms),
            handshake_deadline: Duration::from_millis(config.listener.handshake_deadline_ms),
        });
    }
    let last_position_flushes: Vec<_> = parts
        .iter()
        .map(|_| crate::gameplay_transport::LastPositionFlush::default())
        .collect();
    // PREM-WIRE-1: the one Premium fence every Premium gate reads, the system trusted clock
    // (PREMIUM-ACTIVATION-0 §1.1), durable latch and optional activation record (§1.2).
    // The serving path pulls into this coordinator's consumer using the existing client gate.
    let premium_reads = production_premium_reads(root, config.premium_activation.as_ref())
        .with_auction_premium_client(premium_client.clone());
    let _profile_b_tasks =
        oteryn_gameplay_social::platform_streams::profile_b::runtime::Tasks::spawn(
            root.clone(),
            profile_b_clients.map(|c| *c),
            premium_reads.consumer(),
        );

    // Local operator mode; the Platform runtime-status payload has a closed contract.
    eprintln!(
        "event=store_configuration store_purchases={}",
        config.store_purchases.as_str()
    );
    let (analytics_spools, analytics_publishers): (Vec<_>, Vec<_>) = parts
        .iter()
        .map(|part| {
            analytics_spool::start(
                root,
                crate::gameplay_transport::analytics_spool::StreamScope {
                    node_id: proof.fact().node_id(),
                    world_id: material.world,
                    channel_id: part.channel,
                },
            )
            .map_or((None, None), |(spool, publisher)| {
                (Some(spool), Some(publisher))
            })
        })
        .unzip();
    let prey_store = || {
        let descriptor = material.prey_store_v2.as_ref()?;
        let prey = config.platform.prey_store_v2.as_ref()?;
        Some(crate::native_admission_source::store::prey_v2::Client::new(
            Box::new(
                crate::native_admission_source::store::MtlsStoreTransport::new(descriptor.clone()),
            ),
            prey.source_authority.clone(),
            prey.world_id.clone(),
            prey.sales_enabled && prey.peer_selected,
        ))
    };
    let npc_talk = bundle_npcs::talk_book(npc_boot.as_ref());
    let mut serving_channels = Vec::with_capacity(parts.len());
    for (
        (((part, channel), assignment), (listener, listener_config)),
        (
            ((last_position_flush, readiness), (reporter, timed_npcs)),
            ((analytics_spool, cast), coins),
        ),
    ) in parts
        .iter()
        .zip(&channels)
        .zip(&assignments)
        .zip(listeners.iter().zip(listener_configs))
        .zip(
            last_position_flushes
                .iter()
                .zip(&readiness)
                .zip(reporters.into_iter().zip(timed_npcs))
                .zip(analytics_spools.into_iter().zip(casts).zip(channel_coins)),
        )
    {
        let (bundle, qualified_room) = (&channel.bundle, &channel.qualified_room);
        // `a_bundle_world_seam_has_no_qualified_room` reads this construction as it is written.
        #[allow(clippy::needless_borrow)]
        let rooms = crate::gameplay_transport::SeamRooms::new(
            bundle.is_none().then_some(&qualified_room),
            channel.combat_room.as_ref(),
        );
        let owners = GameplaySeamOwners {
            analytics_spool,
            platform_enforcement_enabled: enforcement_clients.is_some(),
            chat_relay_keys_file: config
                .chat_relay
                .as_ref()
                .map(|relay| relay.keys_file.as_path()),
            premium_client: premium_client.clone(),
            cast,
            activity_templates: &channel.activity_templates,
            soulpit_template: channel.soulpit_template.as_ref(),
            gameplay_idle_policy: config.gameplay_idle,
            store_purchases: config.store_purchases,
            store: material
                .store
                .as_ref()
                .map(|store| store_client(store).with_prey_v2(prey_store())),
            coins,
            emit,
            root,
            character: &authority,
            holder: &proof,
            evidence,
            world_id: material.world,
            channel_id: part.channel,
            premium_only: part.config.scope.premium_only,
            required_capabilities: channel.required_capabilities.clone(),
            runtime: &channel.runtime,
            revision_sequencer: Default::default(),
            movement_cells: &channel.movement_cells,
            door: &channel.door,
            chest: &channel.chest,
            spells: &channel.spells,
            active_generation: channel.active_content.active(),
            premium_coordinator: Some(&premium_reads),
            rooms,
            achievements: &channel.achievements,
            imported_charms: &channel.imported_charms,
            npc_talk: npc_talk.clone(),
            quest_catalogue: &channel.quest_catalogue,
            quest_log_content: &channel.quest_log_content,
            last_position_flush: Some(last_position_flush),
            background_save: config.database.background_save,
        };
        serving_channels.push(supervision::ServingChannel {
            channel: part.channel,
            listener,
            listener_config,
            owners,
            readiness,
            reporter,
            last_position_flush,
            generation: assignment.ownership_generation,
            timed_npcs,
            spawn_room: channel
                .combat_room
                .as_ref()
                .unwrap_or(&channel.qualified_room),
        });
    }
    // The long-lived supervisor owns its child jobs on the heap. Keep its state out of
    // the boot future too; boxing only the outer node leaves stacked poll temporaries.
    use oteryn_gameplay_social::platform_streams::enforcement::worker::{Tasks, store_channel};
    // Keep the authenticated clients prepared before readiness for this serving lifetime.
    let _platform_streams = crate::gameplay_transport::spawn_platform_streams(root, stream_pullers);
    let (requests, receiver) = store_channel();
    let metrics = metrics_listener.map(|listener| {
        super::metrics_exporter::ExporterTask::start(
            listener,
            root.clone(),
            material.world,
            parts
                .iter()
                .zip(&channels)
                .map(|(part, channel)| (part.channel, std::sync::Arc::clone(&channel.runtime)))
                .collect(),
            requests.queue_depth_probe(),
        )
    });
    boot_report::start(Step::Schedulers);
    boot_report::loaded(Step::Schedulers, 0);
    if enforcement_clients.is_some() {
        workers::started(Worker::Enforcement);
    }
    let _enforcement_tasks = Tasks::spawn(enforcement_clients, requests);
    boot_report::ready();
    let authority = &authority;
    let proof = &proof;
    let enforcement_owner = Box::pin(enforcement_owner(
        receiver,
        |action| async move {
            root.enforcement_transport(authority, action)
                .await
                .map_err(|_| ())
        },
        |raw| async move {
            root.decide_platform_enforcement(authority, proof, &raw)
                .await
                .map_err(|_| ())
        },
    ));
    let serving = Box::pin(supervision::supervise(supervision::Serving {
        control: &control,
        channels: serving_channels,
        material,
        journal,
        worker_coins,
        shutdown: &shutdown,
        reset_epoch,
        signalled,
    }));
    let catalogue = async {
        // One row for the World (`game_public_house_catalogue_state`), so one capture.
        if let Some(assignment) = assignments.first() {
            Box::pin(public_house_catalogue::capture(
                root,
                authority,
                proof,
                material,
                assignment,
                reset_epoch,
                first_channel.house_catalogue.as_ref(),
            ))
            .await;
        }
        // Successful capture is no reason to end serving; keep the original
        // enforcement-owner exit authoritative while this auxiliary worker is idle.
        std::future::pending::<()>().await;
    };
    // Auctions belong to the World (`game_house_auctions` has no Channel); the first Channel
    // only fences their settlement.
    let auctions = async {
        if let Some((houses, assignment)) = first_channel
            .house_catalogue
            .as_ref()
            .zip(assignments.first())
        {
            house_auctions::HouseAuctions {
                root,
                authority,
                node: proof,
                premium: &premium_reads,
                catalogue: crate::durability::house_ownership::HouseAuctionCatalogue {
                    scope: assignment.scope,
                    generation: assignment.ownership_generation,
                    reset_epoch,
                    map_revision: houses.map_revision(),
                    content_digest: first_channel.qualified_room.compiled().server_digest(),
                },
            }
            .run(houses, &shutdown)
            .await;
        }
        std::future::pending::<()>().await;
    };
    let receipts = async {
        if let Some(store) = &material.store {
            crate::gameplay_transport::run_store_receipt_outbox(
                root,
                authority,
                store_client(store).with_prey_v2(prey_store()),
            )
            .await;
        }
        std::future::pending::<()>().await;
    };
    let delivery_status = async {
        if config.store_delivery_status_reconciliation
            && let Some(store) = &material.store
        {
            crate::gameplay_transport::run_store_delivery_status_reconciliation(
                root,
                store_client(store),
            )
            .await;
        }
        std::future::pending::<()>().await;
    };
    let premium_scrolls = async {
        if let Some(client) = premium_scroll_client {
            crate::gameplay_transport::run_premium_scroll_grants(root, authority, client).await;
        }
        std::future::pending::<()>().await;
    };
    let ip_bans = Box::pin(async {
        if let Some(clients) = ip_ban_clients {
            oteryn_gameplay_social::platform_streams::ip_ban::run(root, authority, proof, &clients)
                .await;
        }
        std::future::pending::<()>().await;
    });
    let result = first(
        first(
            first(
                first(serving, enforcement_owner),
                Box::pin(async {
                    first(catalogue, auctions).await;
                }),
            ),
            Box::pin(receipts),
        ),
        Box::pin(async {
            first(first(delivery_status, premium_scrolls), ip_bans).await;
        }),
    )
    .await
    .flatten()
    .flatten()
    .flatten()
    .unwrap_or(Err(BootError::Serve));
    for publisher in analytics_publishers.into_iter().flatten() {
        analytics_spool::finish(publisher).await;
    }
    if let Some(metrics) = metrics {
        metrics.stop().await;
    }
    result
}

#[cfg(test)]
#[path = "serve/future_stack_tests.rs"]
mod future_stack_tests;

#[cfg(test)]
fn fixture_tls_ca() -> Result<rcgen::CertifiedIssuer<'static, rcgen::KeyPair>, rcgen::Error> {
    let mut parameters = rcgen::CertificateParams::new(Vec::<String>::new())?;
    parameters.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    rcgen::CertifiedIssuer::self_signed(parameters, rcgen::KeyPair::generate()?)
}

#[cfg(test)]
fn fixture_tls_leaf(
    ca: &rcgen::CertifiedIssuer<'_, rcgen::KeyPair>,
    dns_name: &str,
    usages: Vec<rcgen::ExtendedKeyUsagePurpose>,
) -> Result<rcgen::CertifiedKey<rcgen::KeyPair>, rcgen::Error> {
    let mut parameters = rcgen::CertificateParams::new(vec![dns_name.into()])?;
    parameters.extended_key_usages = usages;
    let signing_key = rcgen::KeyPair::generate()?;
    let cert = parameters.signed_by(&signing_key, ca)?;
    Ok(rcgen::CertifiedKey { cert, signing_key })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn g1loc_node_refuses_cast_shared_key() -> Result<(), Box<dyn std::error::Error>> {
        locator_serving_peers(LocatorPeer::Cast)
    }

    #[test]
    fn g1loc_node_refuses_rotated_serving_journal_key() -> Result<(), Box<dyn std::error::Error>> {
        locator_serving_peers(LocatorPeer::Journal)
    }

    #[test]
    fn g1loc_node_refuses_rotated_active_stream_key() -> Result<(), Box<dyn std::error::Error>> {
        locator_serving_peers(LocatorPeer::Loyalty)
    }

    #[test]
    fn g1loc_node_allows_missing_credential_for_disabled_stream()
    -> Result<(), Box<dyn std::error::Error>> {
        locator_serving_peers(LocatorPeer::DisabledLoyalty)
    }

    #[derive(PartialEq)]
    enum LocatorPeer {
        Cast,
        Journal,
        Loyalty,
        DisabledLoyalty,
    }

    fn locator_serving_peers(peer: LocatorPeer) -> Result<(), Box<dyn std::error::Error>> {
        use crate::gameplay_transport::cast::CastRuntimeConfig;
        use oteryn_gameplay_social::{
            cast::access::CastAccessClient,
            platform_streams::{
                LOYALTY_ENABLED_VAR, LOYALTY_IDENTITY_VAR, STREAMS_PLATFORM_CA_VAR, STREAMS_URL_VAR,
            },
        };
        use std::{ffi::OsString, os::unix::fs::PermissionsExt, sync::Arc};

        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let write = |name, bytes: &[u8]| -> std::io::Result<_> {
            let path = directory.path().join(name);
            std::fs::write(&path, bytes)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(path)
        };
        let pem = |label, der: &[u8]| {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n")
        };
        let ca = fixture_tls_ca()?;
        let ca_pem = pem("CERTIFICATE", ca.der().as_ref());
        let issue =
            |name| fixture_tls_leaf(&ca, name, vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth]);
        let gameplay = fixture_tls_leaf(
            &ca,
            "game.test",
            vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth],
        )?;
        let gameplay_chain = std::slice::from_ref(gameplay.cert.der());
        let locator = issue("locator.test")?;
        let other = issue("other.test")?;
        let old_peer = issue("old-peer.test")?;
        // Reissue the locator key under a different cert and subject to prove
        // this is a key separation test.
        let mut params = rcgen::CertificateParams::new(vec!["peer.test".into()])?;
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        let shared = params.signed_by(&locator.signing_key, &ca)?;
        assert_ne!(shared.der(), locator.cert.der());

        let ca_path = write("ca.pem", ca_pem.as_bytes())?;
        let other_path = write(
            "other.pem",
            pem("CERTIFICATE", other.cert.der().as_ref()).as_bytes(),
        )?;
        let locator_config = super::super::config::RecoveryLocatorConfig {
            client_certificate_file: write(
                "locator.pem",
                pem("CERTIFICATE", locator.cert.der().as_ref()).as_bytes(),
            )?,
            client_key_file: write(
                "locator.key",
                pem("PRIVATE KEY", &locator.signing_key.serialize_der()).as_bytes(),
            )?,
        };
        let peer_path = directory.path().join("peer.pem");
        let lookup = |key: &str| -> Option<OsString> {
            match key {
                LOYALTY_ENABLED_VAR if peer == LocatorPeer::Loyalty => Some("true".into()),
                LOYALTY_ENABLED_VAR if peer == LocatorPeer::DisabledLoyalty => Some("false".into()),
                LOYALTY_IDENTITY_VAR
                    if matches!(peer, LocatorPeer::Loyalty | LocatorPeer::DisabledLoyalty) =>
                {
                    Some(peer_path.clone().into_os_string())
                }
                STREAMS_PLATFORM_CA_VAR => Some(ca_path.clone().into_os_string()),
                STREAMS_URL_VAR => Some("https://localhost".into()),
                _ => None,
            }
        };
        let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
        config.platform.trust_roots_file = ca_path.clone();
        config.platform.client_certificate_file = other_path;
        if let Some(outcomes) = &mut config.platform.world_event_outcomes {
            outcomes.enabled = false;
        }
        if peer == LocatorPeer::Journal {
            config.game_journal_items_export_enabled = true;
            config.journal = Some(super::super::config::JournalConfig {
                source_authority: "OTERYN_GAME_JOURNAL".into(),
                client_certificate_file: write(
                    "peer.pem",
                    pem("CERTIFICATE", old_peer.cert.der().as_ref()).as_bytes(),
                )?,
                client_key_file: write(
                    "journal.key",
                    pem("PRIVATE KEY", &old_peer.signing_key.serialize_der()).as_bytes(),
                )?,
            });
        }
        if peer == LocatorPeer::Loyalty {
            write(
                "peer.pem",
                format!(
                    "{}{}",
                    pem("CERTIFICATE", old_peer.cert.der().as_ref()),
                    pem("PRIVATE KEY", &old_peer.signing_key.serialize_der())
                )
                .as_bytes(),
            )?;
        }
        let prepared = load_recovery_locator(
            &config,
            &locator_config,
            std::slice::from_ref(other.cert.der()),
            gameplay_chain,
            std::slice::from_ref(ca.der()),
            effective_uid(),
            None,
        );
        // Rotate after the node's initial credential load.
        let shared_pem = format!(
            "{}{}",
            pem("CERTIFICATE", shared.der().as_ref()),
            pem("PRIVATE KEY", &locator.signing_key.serialize_der())
        );
        if peer == LocatorPeer::Journal {
            write(
                "peer.pem",
                pem("CERTIFICATE", shared.der().as_ref()).as_bytes(),
            )?;
            write(
                "journal.key",
                pem("PRIVATE KEY", &locator.signing_key.serialize_der()).as_bytes(),
            )?;
        }
        if peer == LocatorPeer::Loyalty {
            write("peer.pem", shared_pem.as_bytes())?;
        }
        let journal = journal_worker::prepare(&config, gameplay_chain);
        assert_eq!(journal.is_some(), peer == LocatorPeer::Journal);
        let (_, streams) = prepare_platform_stream_clients(lookup, [other.cert.der()])
            .map_err(|error| error.to_string())?;
        assert_eq!(streams.len(), usize::from(peer == LocatorPeer::Loyalty));
        let cast = if peer == LocatorPeer::Cast {
            Some(CastRuntimeConfig {
                access: Arc::new(
                    CastAccessClient::new(
                        "https://localhost",
                        [1; 16],
                        shared_pem.as_bytes(),
                        ca_pem.as_bytes(),
                    )
                    .map_err(|error| format!("{error:?}"))?,
                ),
                node_capacity: 1,
            })
        } else {
            None
        };
        let result = prepared.and_then(|prepared| {
            prepared.for_serving(
                cast.as_ref(),
                journal.as_ref(),
                streams.iter().map(|stream| stream.prepared_identity().1),
            )
        });
        if peer == LocatorPeer::DisabledLoyalty {
            assert!(
                result.is_ok(),
                "disabled peer blocked locator: {:?}",
                result.err()
            );
        } else {
            assert!(
                matches!(
                    result,
                    Err(BootError::Startup(StartupError::Invalid {
                        key: "platform.recovery_locator.client_certificate_file",
                    }))
                ),
                "serving peer shared the locator key: {:?}",
                result.err()
            );
        }
        Ok(())
    }

    #[test]
    fn recovery_locator_loads_trusted_coin_config_and_public_der()
    -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Absolute, CoinPath::Absolute, false)
    }

    #[test]
    fn recovery_locator_accepts_relative_coin_config() -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Relative, CoinPath::Absolute, false)
    }

    #[test]
    fn recovery_locator_accepts_relative_coin_der() -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Absolute, CoinPath::Relative, false)
    }

    #[test]
    fn recovery_locator_accepts_symlinked_coin_config() -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Symlink, CoinPath::Absolute, false)
    }

    #[test]
    fn recovery_locator_accepts_symlinked_coin_der() -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Absolute, CoinPath::Symlink, false)
    }

    #[test]
    fn recovery_locator_with_broken_cert_refuses_runtime_status_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        recovery_locator_refuses_runtime_status_key_reuse(LocatorCertificate::InvalidPem)
    }

    #[test]
    fn recovery_locator_with_stale_cert_refuses_runtime_status_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        recovery_locator_refuses_runtime_status_key_reuse(LocatorCertificate::Stale)
    }

    #[test]
    fn recovery_locator_with_malformed_spki_refuses_runtime_status_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        recovery_locator_refuses_runtime_status_key_reuse(LocatorCertificate::MalformedSpki)
    }

    enum LocatorCertificate {
        InvalidPem,
        Stale,
        MalformedSpki,
    }

    fn recovery_locator_refuses_runtime_status_key_reuse(
        certificate: LocatorCertificate,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let write = |name, bytes: &[u8]| -> std::io::Result<_> {
            let path = directory.path().join(name);
            std::fs::write(&path, bytes)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(path)
        };
        let ca = fixture_tls_ca()?;
        let status = fixture_tls_leaf(
            &ca,
            "status.test",
            vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth],
        )?;
        use base64::Engine as _;
        let key =
            base64::engine::general_purpose::STANDARD.encode(status.signing_key.serialize_der());
        let key_pem = format!("-----BEGIN PRIVATE KEY-----\n{key}\n-----END PRIVATE KEY-----\n");
        let status_key_file = write("status.key", key_pem.as_bytes())?;
        let locator_pem = match certificate {
            LocatorCertificate::InvalidPem => "invalid PEM".into(),
            LocatorCertificate::Stale | LocatorCertificate::MalformedSpki => {
                let mut params = rcgen::CertificateParams::new(vec!["locator.test".into()])?;
                params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
                let der = if matches!(certificate, LocatorCertificate::Stale) {
                    params
                        .signed_by(&rcgen::KeyPair::generate()?, &ca)?
                        .der()
                        .to_vec()
                } else {
                    let leaf = params.signed_by(&status.signing_key, &ca)?;
                    let mut der = leaf.der().to_vec();
                    let spki = rustls::server::ParsedCertificate::try_from(leaf.der())?
                        .subject_public_key_info();
                    let offset = der
                        .windows(spki.as_ref().len())
                        .position(|bytes| bytes == spki.as_ref())
                        .ok_or("missing SPKI in fixture")?;
                    // Change the P-256 SPKI's AlgorithmIdentifier SEQUENCE tag.
                    assert_eq!(der[offset + 2], 0x30);
                    der[offset + 2] = 0x04;
                    der
                };
                let leaf = CertificateDer::from(der.as_slice());
                rustls::server::ParsedCertificate::try_from(&leaf)?;
                let encoded = base64::engine::general_purpose::STANDARD.encode(der);
                format!("-----BEGIN CERTIFICATE-----\n{encoded}\n-----END CERTIFICATE-----\n")
            }
        };
        let locator = super::super::config::RecoveryLocatorConfig {
            client_certificate_file: write("locator.pem", locator_pem.as_bytes())?,
            client_key_file: write("locator.key", key_pem.as_bytes())?,
        };
        let status_chain = [status.cert.der().clone()];
        let roots = [ca.der().clone()];
        let config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
        let owner = effective_uid();
        RuntimeStatusDescriptor::new(
            ("127.0.0.1".into(), 443),
            "localhost".into(),
            roots.to_vec(),
            status_chain.to_vec(),
            PrivateKeyDer::from_pem_slice(&std::fs::read(status_key_file)?)?,
            &[],
        )?;
        let result =
            load_recovery_locator(&config, &locator, &status_chain, &[], &roots, owner, None);
        assert!(
            matches!(
                result,
                Err(BootError::Startup(StartupError::Invalid {
                    key: "platform.recovery_locator.client_key_file"
                }))
            ),
            "expected the reused locator key to be refused: {:?}",
            result.err()
        );
        Ok(())
    }

    #[test]
    fn g1loc_node_both_coin_clients_keep_the_validated_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        locator_with_coin_paths(CoinPath::Absolute, CoinPath::Absolute, true)
    }

    #[derive(Clone, Copy)]
    enum CoinPath {
        Absolute,
        Relative,
        Symlink,
    }

    fn locator_with_coin_paths(
        config_path: CoinPath,
        der_path: CoinPath,
        rotate: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::Builder::new()
            .prefix("locator-coin-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let dir = directory.path();
        let pem = |label, der: &[u8]| {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n")
        };
        let ca = fixture_tls_ca()?;
        let locator = fixture_tls_leaf(
            &ca,
            "locator.test",
            vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth],
        )?;
        let coin = fixture_tls_leaf(
            &ca,
            "coin.test",
            vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth],
        )?;
        let write = |name, bytes: &[u8], mode| -> std::io::Result<_> {
            let path = dir.join(name);
            std::fs::write(&path, bytes)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))?;
            Ok(path)
        };
        let locator_leaf = locator.cert.der().clone();
        let locator_key = locator.signing_key.serialize_der();
        let locator = super::super::config::RecoveryLocatorConfig {
            client_certificate_file: write(
                "locator.pem",
                pem("CERTIFICATE", locator.cert.der().as_ref()).as_bytes(),
                0o600,
            )?,
            client_key_file: write(
                "locator.key",
                pem("PRIVATE KEY", &locator.signing_key.serialize_der()).as_bytes(),
                0o600,
            )?,
        };
        let coin_path = |path: std::path::PathBuf, kind: CoinPath| -> std::io::Result<_> {
            match kind {
                CoinPath::Absolute => Ok(path),
                CoinPath::Relative => path
                    .strip_prefix(std::env::current_dir()?)
                    .map(Path::to_path_buf)
                    .map_err(std::io::Error::other),
                CoinPath::Symlink => {
                    let mut link = path.clone();
                    link.as_mut_os_string().push(".link");
                    std::os::unix::fs::symlink(&path, &link)?;
                    Ok(link)
                }
            }
        };
        let cert = coin_path(
            write("coin.der", coin.cert.der().as_ref(), 0o644)?,
            der_path,
        )?;
        let key = coin_path(
            write("coin.key", &coin.signing_key.serialize_der(), 0o600)?,
            der_path,
        )?;
        let root = coin_path(write("coin-root.der", ca.der().as_ref(), 0o644)?, der_path)?;
        let coin_config = coin_path(
            write(
                "coin.json",
                &serde_json::to_vec(&serde_json::json!({
                    "source_authority": "coin-fixture",
                    "endpoint": "127.0.0.1:8443",
                    "peer_name": "coin.test",
                    "trust_roots_der": [root],
                    "client_certificate_der": cert,
                    "client_key_der": key,
                }))?,
                0o644,
            )?,
            config_path,
        )?;
        use crate::native_admission_source::coins::CoinClient;
        let [coins, worker] = CoinClient::pair_from_config(&coin_config)?;
        assert_eq!(worker.client_leaf(), coins.client_leaf());
        let config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
        let result = load_recovery_locator(
            &config,
            &locator,
            &[],
            &[fixture_tls_leaf(
                &ca,
                "game.test",
                vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth],
            )?
            .cert
            .der()
            .clone()],
            &[ca.der().clone()],
            effective_uid(),
            coins.client_leaf(),
        );
        assert!(
            result.is_ok(),
            "valid public Coin material must not disable the locator: {:?}",
            result.err(),
        );
        if rotate {
            write("coin.der", locator_leaf.as_ref(), 0o644)?;
            write("coin.key", &locator_key, 0o600)?;
            let reloaded = CoinClient::from_config(&coin_config)?;
            assert_eq!(reloaded.client_leaf(), Some(&locator_leaf));
            assert_eq!(worker.client_leaf(), coins.client_leaf());
        }
        Ok(())
    }

    #[test]
    fn enabled_security_streams_must_validate_before_readiness() {
        use oteryn_gameplay_social::platform_streams::{
            LOYALTY_ENABLED_VAR, NAME_LOCKS_ENABLED_VAR, SANCTIONS_ENABLED_VAR,
            SECURITY_REVOCATIONS_ENABLED_VAR,
        };
        assert!(security_stream_startup(|_| None, None, []).is_ok());
        assert!(
            security_stream_startup(
                |key| { (key == LOYALTY_ENABLED_VAR).then(|| std::ffi::OsString::from("true")) },
                None,
                []
            )
            .is_ok()
        );
        for enabled in [
            SANCTIONS_ENABLED_VAR,
            SECURITY_REVOCATIONS_ENABLED_VAR,
            NAME_LOCKS_ENABLED_VAR,
        ] {
            for value in ["true", "yes"] {
                assert!(
                    security_stream_startup(
                        |key| { (key == enabled).then(|| std::ffi::OsString::from(value)) },
                        None,
                        []
                    )
                    .is_err()
                );
            }
        }
    }

    #[test]
    fn prepared_security_streams_refuse_native_evidence_and_bootstrap_leaf_reuse() {
        use crate::durability::platform_streams::PlatformStream;
        use crate::premium::client::PremiumClientConfig;
        use base64::Engine as _;
        use oteryn_gameplay_social::platform_streams::{
            LOYALTY_IDENTITY_VAR, SANCTION_IDENTITY_VAR, SECURITY_REVOCATION_IDENTITY_VAR,
        };

        let ca_issuer = fixture_tls_ca().expect("fixture CA");
        let issue = |name| {
            fixture_tls_leaf(
                &ca_issuer,
                name,
                vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth],
            )
            .expect("fixture leaf")
        };
        let evidence = issue("evidence.test");
        let bootstrap = issue("bootstrap.test");
        let distinct = issue("stream.test");
        let pem = |label: &str, der: &[u8]| {
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n").into_bytes()
        };
        let ca = pem("CERTIFICATE", ca_issuer.der().as_ref());
        let native = [evidence.cert.der().clone(), bootstrap.cert.der().clone()];
        let prepare = |stream, var, identity: &rcgen::CertifiedKey<rcgen::KeyPair>| {
            let mut identity_pem = pem("CERTIFICATE", identity.cert.der().as_ref());
            identity_pem.extend(pem("PRIVATE KEY", &identity.signing_key.serialize_der()));
            StreamPuller::new(
                &PremiumClientConfig {
                    origin: "https://localhost".into(),
                    identity_pem,
                    platform_ca_pem: ca.clone(),
                },
                stream,
                var,
            )
            .expect("prepare local stream client")
        };
        for (stream, var) in [
            (PlatformStream::Sanctions, SANCTION_IDENTITY_VAR),
            (
                PlatformStream::SecurityRevocations,
                SECURITY_REVOCATION_IDENTITY_VAR,
            ),
            (PlatformStream::Loyalty, LOYALTY_IDENTITY_VAR),
        ] {
            for identity in [&evidence, &bootstrap] {
                let prepared = prepare(stream, var, identity);
                assert!(matches!(
                    check_prepared_stream_identities(&[prepared], &native),
                    Err(crate::premium::client::ClientConfigError::Invalid(key)) if key == var
                ));
            }
            let prepared = prepare(stream, var, &distinct);
            assert!(check_prepared_stream_identities(&[prepared], &native).is_ok());
        }
        assert!(check_prepared_stream_identities(&[], &native).is_ok());

        let directory = std::fs::canonicalize(std::env::temp_dir())
            .expect("fixture parent")
            .join(format!(
                "oteryn-prepared-native-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .expect("fixture directory");
        let path = directory.join("runtime-status.pem");
        std::fs::write(&path, pem("CERTIFICATE", evidence.cert.der().as_ref()))
            .expect("original certificate");
        let chain = certificates(&std::fs::read(&path).expect("read original certificate"))
            .expect("parse original certificate");
        let leaf = platform_client_leaf(&chain, "runtime-status").expect("runtime status leaf");
        let _status = RuntimeStatusDescriptor::new(
            ("127.0.0.1".into(), 443),
            "localhost".into(),
            vec![ca_issuer.der().clone()],
            chain,
            private_key(
                "fixture",
                &pem("PRIVATE KEY", &evidence.signing_key.serialize_der()),
            )
            .expect("runtime status private key"),
            &[],
        )
        .expect("prepare runtime status descriptor");
        std::fs::write(&path, pem("CERTIFICATE", distinct.cert.der().as_ref()))
            .expect("rotate the file after descriptor construction");
        let later_leaf = platform_client_leaf(
            &certificates(&std::fs::read(&path).expect("read rotated certificate"))
                .expect("parse rotated certificate"),
            "runtime-status",
        )
        .expect("rotated runtime status leaf");
        use oteryn_gameplay_social::platform_streams::{
            LOYALTY_ENABLED_VAR, SANCTIONS_ENABLED_VAR, STREAMS_PLATFORM_CA_VAR, STREAMS_URL_VAR,
        };
        use std::{collections::HashMap, ffi::OsString, os::unix::fs::PermissionsExt};
        let write_identity = |name, pair: &rcgen::CertifiedKey<rcgen::KeyPair>| {
            let path = directory.join(name);
            let mut identity = pem("CERTIFICATE", pair.cert.der().as_ref());
            identity.extend(pem("PRIVATE KEY", &pair.signing_key.serialize_der()));
            std::fs::write(&path, identity).expect("write fixture identity");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .expect("fixture identity permissions");
            path.into_os_string()
        };
        let sanctions_file = write_identity("sanctions.pem", &evidence);
        let loyalty_file = write_identity("loyalty.pem", &bootstrap);
        let ca_file = directory.join("ca.pem");
        std::fs::write(&ca_file, &ca).expect("write fixture CA");
        std::fs::set_permissions(&ca_file, std::fs::Permissions::from_mode(0o600))
            .expect("fixture CA permissions");
        let mut env = HashMap::from([
            (SANCTIONS_ENABLED_VAR, OsString::from("true")),
            (SANCTION_IDENTITY_VAR, sanctions_file),
            (LOYALTY_ENABLED_VAR, OsString::from("true")),
            (LOYALTY_IDENTITY_VAR, loyalty_file),
            (STREAMS_URL_VAR, OsString::from("https://localhost")),
            (STREAMS_PLATFORM_CA_VAR, ca_file.into_os_string()),
        ]);
        let premium_leaf = base64::engine::general_purpose::STANDARD.encode(bootstrap.cert.der());
        assert!(matches!(
            security_stream_startup(|key| env.get(key).cloned(), Some(&premium_leaf), []),
            Err(BootError::Startup(StartupError::Invalid {
                key: LOYALTY_IDENTITY_VAR
            }))
        ));
        assert!(matches!(
            security_stream_startup(|key| env.get(key).cloned(), Some(&premium_leaf), [&leaf]),
            Err(BootError::Startup(StartupError::Invalid {
                key: SANCTION_IDENTITY_VAR
            }))
        ));

        env.insert(
            LOYALTY_IDENTITY_VAR,
            directory.join("missing.pem").into_os_string(),
        );
        assert_eq!(
            security_stream_startup(|key| env.get(key).cloned(), None, [])
                .expect("malformed optional client leaves the required puller intact")
                .len(),
            1
        );
        std::fs::remove_dir_all(&directory).expect("remove fixture files");

        let loyalty = prepare(PlatformStream::Loyalty, LOYALTY_IDENTITY_VAR, &evidence);
        assert!(
            check_prepared_stream_identities(std::slice::from_ref(&loyalty), [&later_leaf]).is_ok()
        );
        assert!(matches!(
            check_prepared_stream_identities(&[loyalty], [&leaf]),
            Err(crate::premium::client::ClientConfigError::Invalid(
                LOYALTY_IDENTITY_VAR
            ))
        ));
    }

    #[test]
    fn unprivileged_qualification_control_peer_requires_feature_and_setting() {
        use crate::node::qualification_operator_uid_for_setting;
        use std::ffi::OsStr;

        let current = 1000;
        for setting in [None, Some(OsStr::new("0")), Some(OsStr::new("1"))] {
            let enabled =
                cfg!(feature = "qualification-unprivileged") && setting == Some(OsStr::new("1"));
            let operator = qualification_operator_uid_for_setting(current, setting).unwrap_or(0);
            assert_eq!(operator, if enabled { current } else { 0 });
            assert_eq!(control_peer_allowed(0, operator), !enabled);
            assert_eq!(control_peer_allowed(current, operator), enabled);
            assert!(!control_peer_allowed(current + 1, operator));
        }
    }

    #[test]
    fn identity_checks_skip_disabled_optional_transports() {
        use super::super::config::{NodeConfig, tests::NODE};
        use std::os::unix::fs::OpenOptionsExt;
        let directory = std::env::temp_dir().join(format!(
            "oteryn-identities-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir(&directory).expect("fixture directory");
        let path = directory.join("identity.pem");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .expect("fixture file");
        std::io::Write::write_all(&mut file, b"active identity").expect("write");
        let document = format!(
            r#"{NODE}
[platform.account_characters]
client_certificate_file = "/missing/accounts.crt"
client_key_file = "/missing/accounts.key"
source_authority = "accounts"
epoch_fence_file = "/missing/services.fence"
[platform.character_services]
client_certificate_file = "/missing/services.crt"
client_key_file = "/missing/services.key"
source_authority = "services"
epoch_fence_file = "/missing/services.fence"
[platform.public_projections]
enabled = false
client_certificate_file = "/missing/public.crt"
client_key_file = "/missing/public.key"
source_authority = "public"
epoch_fence_file = "/missing/public.fence"
[journal]
client_certificate_file = "/missing/journal.crt"
client_key_file = "/missing/journal.key"
source_authority = "OTERYN_GAME_JOURNAL"
"#
        );
        let mut config = NodeConfig::parse(document.as_bytes()).expect("fixture config");
        config.platform.client_certificate_file = path.clone();
        config
            .platform
            .account_characters
            .as_mut()
            .expect("accounts")
            .client_certificate_file = path.clone();
        config.platform.world_event_outcomes = None;
        let identities = platform_client_identities(&config);
        for active in 0..3 {
            let mut enabled = config.clone();
            match active {
                0 => enabled.platform.services_v2_enabled = true,
                1 => {
                    enabled
                        .platform
                        .public_projections
                        .as_mut()
                        .expect("public")
                        .enabled = true
                }
                _ => enabled.game_journal_items_export_enabled = true,
            }
            assert!(
                platform_client_identities(&enabled).is_err(),
                "active credentials remain required"
            );
        }
        std::fs::remove_dir_all(directory).expect("cleanup");
        assert_eq!(
            identities.expect("disabled credentials are not read"),
            vec![
                (
                    "platform.client_certificate_file",
                    b"active identity".to_vec()
                ),
                (
                    "platform.account_characters.client_certificate_file",
                    b"active identity".to_vec()
                )
            ]
        );
    }

    #[test]
    fn readiness_publication_retries_only_uncertain_or_unsubmitted_outcomes() {
        for error in [
            AssignmentError::Ambiguous,
            AssignmentError::ReconcileRequired,
            AssignmentError::Unavailable(DurabilityError::RootNotReady),
            AssignmentError::Unavailable(DurabilityError::RootPassDeadlineExceeded),
            AssignmentError::Unavailable(DurabilityError::CommitOutcomeUnknown),
        ] {
            assert!(readiness_publication_retryable(&error), "{error:?}");
        }
        for error in [
            AssignmentError::NotCurrentHolder,
            AssignmentError::InvalidInput,
            AssignmentError::Unsupported,
            AssignmentError::QueueFull,
            AssignmentError::QueueTimeout,
            AssignmentError::Unavailable(DurabilityError::Database(
                crate::durability::SqlxFailureClass::Database(None),
            )),
            AssignmentError::Unavailable(DurabilityError::CommitRejected),
            AssignmentError::Unavailable(DurabilityError::InvalidStoredState),
        ] {
            assert!(!readiness_publication_retryable(&error), "{error:?}");
        }
    }

    #[test]
    fn readiness_publication_returns_a_definite_database_rejection()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{
            Harness, TestResult, configured_admin, debug, runtime, scope,
        };
        use sqlx::Executor;
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, "readiness_rejection", false).await?;
                let result: TestResult = async {
                    let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
                    config.readiness.source_authority = "game-runtime-publisher".into();
                    let readiness = Readiness {root: &h.root, proof: &h.node, scope: scope()?, generation: 1, activation_sequence: 1, config: &config};
                    readiness_postgres_tests::seed_readiness_issuance(&h, readiness.scope).await?;
                    h.pool.execute("REVOKE EXECUTE ON FUNCTION game_runtime_attest_readiness(BYTEA,UUID,NUMERIC,BYTEA) FROM oteryn_game_runtime").await?;
                    h.root.await_ready().await?;
                    let allowed = (match h.root.checkout_semantic_pass().checkout_outcome() { oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => Ok(value), oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => Err(oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy)), oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => Err(error), })?.run(|holder, _| Box::pin(async move {
                        sqlx::query("SET ROLE oteryn_game_runtime").execute(&mut **holder).await?;
                        let allowed: bool = sqlx::query_scalar("SELECT has_function_privilege(current_user,'game_runtime_attest_readiness(bytea,uuid,numeric,bytea)','EXECUTE')").fetch_one(&mut **holder).await?;
                        Ok(allowed)
                    })).await?;
                    assert!(!allowed, "the runtime role must reach the real permission rejection");
                    let prepared = readiness.prepare(true, None).await.map_err(debug)?;
                    let rejected = h.root.publish_runtime_readiness(&h.node, &prepared).await;
                    assert!(matches!(rejected, Err(AssignmentError::Unavailable(DurabilityError::Database(_)))), "{rejected:?}");
                    let result = tokio::time::timeout(Duration::from_secs(2), readiness.publish(true, None)).await;
                    assert!(matches!(result, Ok(Err(BootError::Readiness("publication")))), "a definite rejection must return instead of retrying: {result:?}");
                    Ok(())
                }.await;
                h.cleanup().await?;
                result
            }).map_err(debug)
        })?.join().map_err(|_| "readiness rejection thread failed")?.map_err(Into::into)
    }

    #[test]
    fn profile_b_flags_off_spawn_nothing_and_skip_identity_reads() {
        let config =
            profile_b_startup(|_| None, || Err(invalid("unexpected identity read"))).expect("off");
        assert!(config.is_none());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")
                .expect("lazy root");
            let tasks = oteryn_gameplay_social::platform_streams::profile_b::runtime::Tasks::spawn(
                root,
                None,
                std::sync::Arc::default(),
            );
            assert!(tasks.is_empty());
        });
    }
    #[test]
    fn profile_b_missing_identity_fails_startup_with_its_key() {
        use oteryn_gameplay_social::platform_streams::profile_b::transport::*;
        for (flag, identity) in [
            (AUTHORITY_ENABLED_VAR, AUTHORITY_IDENTITY_VAR),
            (CHANGES_ENABLED_VAR, CHANGES_IDENTITY_VAR),
        ] {
            assert!(
                matches!(profile_b_startup(|key|(key==flag).then(||"true".into()),||Err(invalid("unexpected identity read"))),Err(BootError::Startup(StartupError::Invalid{key})) if key==identity)
            );
        }
    }

    #[test]
    fn enforcement_owner_routes_requests_and_preserves_errors() {
        use oteryn_gameplay_social::platform_streams::enforcement::worker::{
            Action, Reply, Store, store_channel,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let (store, receiver) = store_channel();
            let calls = std::cell::Cell::new(0);
            let owner = enforcement_owner(
                receiver,
                |action| {
                    calls.set(calls.get() + 1);
                    std::future::ready(match action {
                        Action::Next => Ok(Reply::Publication(None)),
                        _ => Err(()),
                    })
                },
                |raw| std::future::ready(Ok(raw)),
            );
            let client = async {
                assert!(matches!(
                    store.transact(Action::Next).await,
                    Ok(Reply::Publication(None))
                ));
                assert!(
                    store
                        .transact(Action::Stop { reconcile: false })
                        .await
                        .is_err()
                );
                let raw = b"original command bytes".to_vec();
                assert_eq!(store.decide(raw.clone()).await, Ok(raw));
            };
            assert_eq!(first(client, owner).await, Some(()));
            assert_eq!(calls.get(), 2);
        });
    }

    #[test]
    fn enforcement_startup_checks_durable_configuration_only_when_enabled() {
        use oteryn_gameplay_social::platform_streams::enforcement::worker::Reply;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let polled = std::cell::Cell::new(false);
            assert!(
                enforcement_store_startup(false, async {
                    polled.set(true);
                    Err(DurabilityError::Unavailable)
                })
                .await
                .is_ok()
            );
            assert!(!polled.get(), "OFF must not poll storage");
            assert!(matches!(
                enforcement_store_startup(true, async { Err(DurabilityError::Unavailable) }).await,
                Err(BootError::Startup(StartupError::Invalid {
                    key: "game_platform_enforcement_configuration"
                }))
            ));
            assert!(
                enforcement_store_startup(true, async { Ok(Reply::Cursor(None, false)) })
                    .await
                    .is_ok()
            );
        });
    }

    #[test]
    fn enforcement_flag_off_spawns_nothing() {
        let clients = enforcement_startup(|_| None, || Err(invalid("unexpected identity read")))
            .expect("off");
        let (store, mut receiver) =
            oteryn_gameplay_social::platform_streams::enforcement::worker::store_channel();
        let tasks = oteryn_gameplay_social::platform_streams::enforcement::worker::Tasks::spawn(
            clients, store,
        );
        assert!(tasks.is_empty());
        assert!(receiver.try_recv().is_err());
    }
    #[test]
    fn enforcement_flag_on_missing_identity_fails_startup() {
        use oteryn_gameplay_social::platform_streams::enforcement::{
            ENABLED_VAR, transport::READER_IDENTITY_VAR,
        };
        assert!(matches!(
            enforcement_startup(
                |key| (key == ENABLED_VAR).then(|| "true".into()),
                || Err(invalid("unexpected identity read"))
            ),
            Err(BootError::Startup(StartupError::Invalid {
                key: READER_IDENTITY_VAR
            }))
        ));
    }

    #[test]
    fn a_busy_holder_delays_the_privilege_answer_without_refusing() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            // No idle holder at startup: no answer, which is not a privilege refusal.
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")
                .expect("lazy root");
            assert!(matches!(
                store_readable(&root).await,
                CheckoutOutcome::Busy(_)
            ));
            let busy = || CheckoutOutcome::Busy(crate::durability::HolderBusy::for_test());
            let mut answers = [
                busy(),
                CheckoutOutcome::Failed(DurabilityError::RootTaskFailed),
                CheckoutOutcome::Acquired(true),
            ]
            .into_iter();
            let mut calls = 0;
            let readable = await_answer(async || {
                calls += 1;
                answers
                    .next()
                    .expect("probe must stop on a definite answer")
            })
            .await;
            assert!(readable);
            assert_eq!(calls, 3);
            let mut refused = [busy(), CheckoutOutcome::Acquired(false)].into_iter();
            assert!(
                !await_answer(async || refused.next().expect("probe must stop on a refusal")).await
            );
        });
    }

    #[test]
    fn production_premium_reads_configure_no_activation_and_read_the_latch() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")
                .expect("lazy root");
            let reads = production_premium_reads(&root, None);
            // PREMIUM-ACTIVATION-0 §1.2: without an activation record, every account
            // reads Free, without a latch write.
            assert!(reads.activation().is_none());
            assert!(reads.reads_latch());
            assert!(reads.has_clock());
            assert_eq!(
                reads.premium_gate([1; 16]).await,
                crate::domain::premium::PremiumGate::CLOSED
            );
        });
    }

    #[test]
    fn production_premium_reads_start_the_configured_coordinator() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")
                .expect("lazy root");
            let activation = super::super::config::PremiumActivationConfig {
                activation_id: "fixture-activation".to_owned(),
                switch_over_us: 1_790_769_600_000_000,
            };
            let reads = production_premium_reads(&root, Some(&activation));
            let configured = reads.activation().expect("configured activation");
            assert_eq!(configured.activation_id, activation.activation_id);
            assert_eq!(configured.switch_over_us, activation.switch_over_us);
            assert!(reads.reads_latch());
            assert!(reads.has_clock());
            // Configuration alone never proves an entitlement.
            assert!(!reads.consumer().premium_current([1; 16], None));
        });
    }

    #[test]
    fn operation_ids_must_be_single_canonical_uuid_v7_lines() {
        assert!(parse_operation_id(b"01890f4c-3b2a-7c01-8d11-9a321b7c0004\n").is_some());
        assert!(parse_operation_id(b"01890f4c-3b2a-4c01-8d11-9a321b7c0004").is_none());
        assert!(parse_operation_id(b"bootstrap everything").is_none());
        assert!(parse_operation_id(b"01890F4C-3B2A-7C01-8D11-9A321B7C0004").is_none());
        let version = |request: &[u8]| parse_bootstrap(request).map(|(_, version)| version);
        assert_eq!(
            version(b"01890f4c-3b2a-7c01-8d11-9a321b7c0004\n"),
            Some(BootstrapVersion::WithVocation)
        );
        assert_eq!(
            version(b"vocationless 01890f4c-3b2a-7c01-8d11-9a321b7c0004\n"),
            Some(BootstrapVersion::WithoutVocation)
        );
        assert_eq!(version(b"vocationless everything"), None);
    }

    #[test]
    fn gameplay_tls_requires_a_matching_chain_and_key() {
        let issue = || {
            rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("certificate")
        };
        let (first, second) = (issue(), issue());
        let chain = vec![first.cert.der().clone()];
        let key = |pair: &rcgen::CertifiedKey<rcgen::KeyPair>| {
            PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
                pair.signing_key.serialize_der(),
            ))
        };
        let (own, foreign) = (key(&first), key(&second));
        assert!(crate::gameplay_transport::validate_gameplay_tls(&chain, &own).is_ok());
        assert!(crate::gameplay_transport::validate_gameplay_tls(&chain, &foreign).is_err());
    }

    fn issue_client_certificate() -> rcgen::CertifiedKey<rcgen::KeyPair> {
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("leaf")
    }

    fn store_certificate(key: &rcgen::KeyPair) -> rcgen::Certificate {
        let mut params = rcgen::CertificateParams::new(vec!["store.localhost".to_owned()])
            .expect("Store certificate parameters");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fixture Store");
        params.self_signed(key).expect("Store certificate")
    }

    #[test]
    fn account_characters_boots_without_a_runtime_status_section() {
        let issue = || {
            let pair = issue_client_certificate();
            let key = PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
                pair.signing_key.serialize_der(),
            ));
            (vec![pair.cert.der().clone()], key)
        };
        let (projection, evidence, status) = (issue(), issue(), issue());
        let roots = evidence.0.clone();
        let build = |identity: &(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>),
                     status: Option<&[CertificateDer<'static>]>| {
            projection_descriptor(
                ("127.0.0.1".to_owned(), 8443),
                "localhost".to_owned(),
                roots.clone(),
                (identity.0.clone(), identity.1.clone_key()),
                &evidence.0,
                status,
            )
        };
        // `[platform.account_characters]` without `[platform.runtime_status]` boots.
        assert!(build(&projection, None).is_ok());
        assert!(build(&projection, Some(&status.0)).is_ok());
        // A shared identity is still refused, whichever purpose it is shared with.
        assert!(matches!(
            build(&evidence, None),
            Err(BootError::Startup(StartupError::Invalid {
                key: "platform.account_characters"
            }))
        ));
        assert!(build(&status, Some(&status.0)).is_err());
    }

    #[test]
    fn g1loc_node_boot_gates_peer_credentials() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_social::platform_streams::{
            LOYALTY_ENABLED_VAR, LOYALTY_IDENTITY_VAR, STREAMS_PLATFORM_CA_VAR, STREAMS_URL_VAR,
            enforcement::{
                ENABLED_VAR,
                transport::{READER_IDENTITY_VAR, RESULTS_IDENTITY_VAR},
            },
            profile_b::transport::{
                AUTHORITY_ENABLED_VAR, AUTHORITY_IDENTITY_VAR, CHANGES_IDENTITY_VAR,
            },
        };
        use std::os::unix::fs::PermissionsExt;

        const PROBE: &str = "OTERYN_TEST_LOCATOR_NODE_CONFIG";
        if let Some(path) = std::env::var_os(PROBE) {
            let path = Path::new(&path);
            if std::env::var_os(LOYALTY_ENABLED_VAR).as_deref() == Some("true".as_ref()) {
                assert!(matches!(
                    load(path),
                    Err(BootError::Startup(StartupError::File {
                        key: LOYALTY_IDENTITY_VAR,
                        ..
                    }))
                ));
                return Ok(());
            }
            let material = load(path).map_err(|error| error.to_string())?;
            let locator = material
                .runtime_status
                .as_ref()
                .and_then(|status| status.recovery_locator.lock().ok())
                .is_some_and(|locator| locator.is_some());
            assert!(locator, "disabled Journal suppressed locator loading");
            // Without `[[channels]]` the node serves its one Channel on its one address.
            let parts = channel_set::parts(&material);
            assert_eq!(parts.len(), 1);
            assert_eq!(parts[0].channel, material.channel);
            assert_eq!(parts[0].config, &material.config);

            // Cancel at registration after the real Platform startup checks.
            let stop = CancellationToken::new();
            stop.cancel();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            return runtime.block_on(async {
                let root =
                    DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?;
                boot_and_serve(&root, &material, None, None, &stop)
                    .await
                    .map_err(|error| error.to_string().into())
            });
        }

        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let write = |name: &str, bytes: &str| -> std::io::Result<_> {
            let path = directory.path().join(name);
            std::fs::write(&path, bytes)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(path)
        };
        let pem = |label, der: &[u8]| {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n")
        };
        let ca = fixture_tls_ca()?;
        let ca_path = write("platform-roots.pem", &pem("CERTIFICATE", ca.der().as_ref()))?;
        let issue = |name: &str, usage| -> Result<_, Box<dyn std::error::Error>> {
            let mut params = rcgen::CertificateParams::new(vec![format!("{name}.test")])?;
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, name);
            params.extended_key_usages = vec![usage];
            let key = rcgen::KeyPair::generate()?;
            let cert = params.signed_by(&key, &ca)?;
            let key_pem = pem("PRIVATE KEY", &key.serialize_der());
            write(&format!("{name}.key"), &key_pem)?;
            write(
                &format!("{name}.crt"),
                &format!("{}{key_pem}", pem("CERTIFICATE", cert.der().as_ref())),
            )
            .map_err(Into::into)
        };
        use rcgen::ExtendedKeyUsagePurpose::{ClientAuth, ServerAuth};
        issue("gameplay", ServerAuth)?;
        for name in ["platform-client", "store", "status", "locator"] {
            issue(name, ClientAuth)?;
        }
        let authority = issue("profile-authority", ClientAuth)?;
        let reader = issue("enforcement-reader", ClientAuth)?;
        let results = issue("enforcement-results", ClientAuth)?;
        write(
            "launch.json",
            &format!(
                r#"{{"version":1,"secret":"{}","launch_binding":"locator-test","supersedes":null}}"#,
                "11".repeat(32)
            ),
        )?;
        let document = format!(
            r#"{}
{STORE_SECTION}
[platform.runtime_status]
client_certificate_file = "/etc/oteryn/node/status.crt"
client_key_file = "/etc/oteryn/node/status.key"
assignment_epoch = 1

[platform.recovery_locator]
client_certificate_file = "/etc/oteryn/node/locator.crt"
client_key_file = "/etc/oteryn/node/locator.key"

[journal]
source_authority = "OTERYN_GAME_JOURNAL"
client_certificate_file = "/etc/oteryn/node/missing-journal.crt"
client_key_file = "/etc/oteryn/node/locator.key"
"#,
            super::super::config::tests::NODE
                .replace(
                    "/var/lib/oteryn-ops/launch-node-a.json",
                    "/etc/oteryn/node/launch.json"
                )
                .replace(
                    "s2_authorization_file = \"/var/lib/oteryn-ops/s2-fresh-store.json\"",
                    ""
                )
        )
        .replace("/etc/oteryn/node", &directory.path().to_string_lossy());
        let config = write("node.toml", &document)?;

        for enabled in ["false", "true"] {
            let output = std::process::Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "node::serve::tests::g1loc_node_boot_gates_peer_credentials",
                    "--nocapture",
                ])
                .env_clear()
                .env("RUST_MIN_STACK", (64 << 20).to_string())
                .env(PROBE, &config)
                .env(LOYALTY_ENABLED_VAR, enabled)
                .env(
                    LOYALTY_IDENTITY_VAR,
                    directory.path().join("missing-loyalty.pem"),
                )
                .env(AUTHORITY_ENABLED_VAR, "true")
                .env(AUTHORITY_IDENTITY_VAR, &authority)
                .env(
                    CHANGES_IDENTITY_VAR,
                    directory.path().join("missing-changes.pem"),
                )
                .env(ENABLED_VAR, "true")
                .env(READER_IDENTITY_VAR, &reader)
                .env(RESULTS_IDENTITY_VAR, &results)
                .env(STREAMS_URL_VAR, "https://localhost")
                .env(STREAMS_PLATFORM_CA_VAR, &ca_path)
                .output()?;
            assert!(
                output.status.success(),
                "Loyalty enabled={enabled}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
        Ok(())
    }

    const STORE_SECTION: &str = r#"
[platform.world_event_outcomes]
enabled = false

[platform.store]
client_certificate_file = "/etc/oteryn/node/store.crt"
client_key_file = "/etc/oteryn/node/store.key"
"#;

    fn select_store_descriptor(
        section: &str,
        evidence: &rcgen::CertifiedKey<rcgen::KeyPair>,
        store: &rcgen::Certificate,
        key: &rcgen::KeyPair,
        status: Option<&rcgen::Certificate>,
        remote: Option<(u16, &rcgen::Certificate)>,
    ) -> Result<Option<ProducerDescriptor>, BootError> {
        use super::super::config::tests::NODE;
        use base64::Engine as _;
        let pem = |label: &str, der: &[u8]| {
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n").into_bytes()
        };
        let certificate = |cert: &rcgen::Certificate| pem("CERTIFICATE", cert.der().as_ref());
        let status_section = if status.is_some() {
            r#"
[platform.runtime_status]
client_certificate_file = "/etc/oteryn/node/status.crt"
client_key_file = "/etc/oteryn/node/status.key"
assignment_epoch = 1
"#
        } else {
            ""
        };
        let config = NodeConfig::parse(format!("{NODE}{section}{status_section}").as_bytes())
            .expect("Store node config");
        let (port, root) = remote.unwrap_or((8443, &evidence.cert));
        let endpoint = ("127.0.0.1".to_owned(), port);
        let roots = [root.der().clone()];
        let gameplay_chain = [evidence.cert.der().clone()];
        store_descriptor(
            &config,
            &endpoint,
            &roots,
            &gameplay_chain,
            |config_key, _, _| {
                match config_key {
                    "platform.client_certificate_file" => Some(certificate(&evidence.cert)),
                    "platform.store.client_certificate_file" => Some(certificate(store)),
                    "platform.store.client_key_file" => {
                        Some(pem("PRIVATE KEY", &key.serialize_der()))
                    }
                    "platform.runtime_status.client_certificate_file" => status.map(certificate),
                    _ => None,
                }
                .ok_or(StartupError::Invalid { key: config_key })
            },
        )
        .map(|(descriptor, _)| descriptor)
    }

    #[test]
    fn store_section_absent_disables_the_store_descriptor() {
        let evidence = issue_client_certificate();
        assert!(
            select_store_descriptor(
                "",
                &evidence,
                &evidence.cert,
                &evidence.signing_key,
                None,
                None
            )
            .expect("unconfigured Store")
            .is_none()
        );
    }

    #[test]
    fn store_section_present_uses_dedicated_identity() {
        let evidence = issue_client_certificate();
        let key = rcgen::KeyPair::generate().expect("Store key");
        let store = store_certificate(&key);
        let descriptor =
            select_store_descriptor(STORE_SECTION, &evidence, &store, &key, None, None)
                .expect("valid Store configuration")
                .expect("distinct Store identity");
        assert_eq!(
            descriptor.source_authority(),
            "urn:oteryn:platform:game-auth"
        );
        assert!(matches!(
            select_store_descriptor(
                STORE_SECTION,
                &evidence,
                &store,
                &evidence.signing_key,
                None,
                None,
            ),
            Err(BootError::Startup(StartupError::Invalid {
                key: "platform.store"
            }))
        ));
    }

    #[tokio::test]
    async fn store_catalogue_balance_presents_the_configured_store_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::native_admission_source::store::BALANCE_PATH;
        use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
        use std::sync::Arc;
        use tokio::io::{AsyncBufReadExt, BufReader};

        let balance = include_str!(
            "../../../../crates/gameplay/native-admission-source/tests/fixtures/store-wire-v1/balance-response.valid.json"
        );
        let expected: serde_json::Value = serde_json::from_str(balance)?;
        let account = expected["account_id"].as_str().ok_or("fixture account")?;
        // This fixture has no whitespace inside strings. Keep its contract member order.
        let balance: String = balance.split_ascii_whitespace().collect();
        let mut ca_params = CertificateParams::new(Vec::<String>::new())?;
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate()?)?;
        let server_key = KeyPair::generate()?;
        let server = CertificateParams::new(vec!["game-auth.internal".to_owned()])?
            .signed_by(&server_key, &ca)?;
        let store_key = KeyPair::generate()?;
        let mut params = CertificateParams::new(Vec::<String>::new())?;
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fixture Store");
        let store = params.signed_by(&store_key, &ca)?;
        let evidence = issue_client_certificate();

        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca.der().clone())?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
            Arc::new(roots),
            provider.clone(),
        )
        .build()?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(
            rustls::ServerConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13])?
                .with_client_cert_verifier(verifier)
                .with_single_cert(
                    vec![server.der().clone()],
                    PrivateKeyDer::Pkcs8(server_key.serialize_der().into()),
                )?,
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let descriptor = select_store_descriptor(
            STORE_SECTION,
            &evidence,
            &store,
            &store_key,
            None,
            Some((listener.local_addr()?.port(), ca.as_ref())),
        )
        .expect("configured Store descriptor")
        .expect("Store enabled");
        let mut client = store_client(&descriptor);
        let peer = async {
            let (socket, _) = listener.accept().await?;
            let tls = acceptor.accept(socket).await?;
            let peer = tls
                .get_ref()
                .1
                .peer_certificates()
                .ok_or("missing Store peer")?;
            assert_eq!(peer.first(), Some(store.der()));
            let mut stream = BufReader::new(tls);
            let mut line = String::new();
            stream.read_line(&mut line).await?;
            assert_eq!(line, format!("POST {BALANCE_PATH} HTTP/1.1\r\n"));
            let mut length = None;
            loop {
                line.clear();
                if stream.read_line(&mut line).await? == 0 {
                    return Err("Store request ended before its headers".into());
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = Some(value.trim().parse::<usize>()?);
                }
            }
            let mut body = vec![0; length.ok_or("missing Store request content length")?];
            stream.read_exact(&mut body).await?;
            let request: serde_json::Value = serde_json::from_slice(&body)?;
            assert_eq!(request["account_id"], account);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{balance}",
                balance.len()
            );
            stream.write_all(reply.as_bytes()).await?;
            stream.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (page, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::try_join!(
                async {
                    client
                        .balance(account)
                        .await
                        .map_err(|error| format!("{error:?}").into())
                },
                peer
            )
        })
        .await??;
        assert_eq!(page.account_id, account);
        assert_eq!(page.balances.len(), 1);
        assert_eq!(
            page.balances[0].available,
            expected["balances"][0]["available"]
        );
        Ok(())
    }

    #[test]
    fn store_identity_equal_to_evidence_is_refused() {
        let evidence = issue_client_certificate();
        let reissued = store_certificate(&evidence.signing_key);
        assert!(matches!(
            select_store_descriptor(
                STORE_SECTION,
                &evidence,
                &reissued,
                &evidence.signing_key,
                None,
                None,
            ),
            Err(BootError::Startup(StartupError::Invalid {
                key: "platform.store"
            }))
        ));
    }

    #[test]
    fn store_subject_cannot_be_reused_with_a_different_key() {
        let (evidence, store) = (issue_client_certificate(), issue_client_certificate());
        assert!(matches!(
            select_store_descriptor(
                STORE_SECTION,
                &evidence,
                &store.cert,
                &store.signing_key,
                None,
                None,
            ),
            Err(BootError::Startup(StartupError::Invalid {
                key: "platform.store"
            }))
        ));
    }

    #[test]
    fn store_identity_equal_to_other_purpose_is_refused() {
        let (evidence, status) = (issue_client_certificate(), issue_client_certificate());
        assert!(matches!(
            select_store_descriptor(
                STORE_SECTION,
                &evidence,
                &status.cert,
                &status.signing_key,
                Some(&status.cert),
                None,
            ),
            Err(BootError::Startup(StartupError::Invalid {
                key: "platform.store"
            }))
        ));
    }

    #[test]
    fn retry_delay_never_exceeds_the_remaining_budget() {
        // Unbudgeted retries grow exponentially up to the cap.
        assert_eq!(retry_delay(0, None), Duration::from_millis(200));
        assert_eq!(retry_delay(3, None), Duration::from_millis(1600));
        assert_eq!(retry_delay(9, None), RETRY_BACKOFF_MAX);
        // A budgeted retry sleeps at most the time left before the deadline.
        assert_eq!(
            retry_delay(9, Some(Duration::from_millis(700))),
            Duration::from_millis(700)
        );
        assert_eq!(retry_delay(9, Some(Duration::ZERO)), Duration::ZERO);
        assert_eq!(
            retry_delay(0, Some(Duration::from_secs(3))),
            Duration::from_millis(200)
        );
    }

    #[test]
    fn boot_steps_retry_only_root_contention_and_deadline_outcomes() {
        use crate::durability::{
            DurabilityError, MigrationFailureClass, SchemaCompatibility, SqlxFailureClass,
        };
        // The single connection was busy or retired, or the pass ran out of time: the
        // wrapped steps are idempotent re-reads, so the next run confirms the stored state.
        for retryable in [
            DurabilityError::RootNotReady,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::CommitOutcomeUnknown,
        ] {
            assert!(boot_step_retryable(&retryable), "{retryable:?}");
        }
        // Every other class is a stored-state, schema or configuration verdict: fail closed.
        for terminal in [
            DurabilityError::AdmissionGameSessionLedgerExhausted,
            DurabilityError::Unavailable,
            DurabilityError::Database(SqlxFailureClass::Database(None)),
            DurabilityError::Database(SqlxFailureClass::Transport),
            DurabilityError::Database(SqlxFailureClass::Pool),
            DurabilityError::Migration(MigrationFailureClass::Dirty),
            DurabilityError::SchemaIncompatible(SchemaCompatibility::Incompatible),
            DurabilityError::InvalidConfiguration,
            DurabilityError::CommitRejected,
            DurabilityError::RootTaskFailed,
            DurabilityError::InvalidStoredState,
        ] {
            assert!(!boot_step_retryable(&terminal), "{terminal:?}");
        }
    }

    #[test]
    fn character_authority_open_retries_only_a_retryable_root_cause() {
        use crate::durability::DurabilityError;
        use crate::durability::character_authority::CharacterAuthorityError;
        assert!(character_authority_retryable(
            &CharacterAuthorityError::Unavailable(DurabilityError::RootPassDeadlineExceeded)
        ));
        assert!(character_authority_retryable(
            &CharacterAuthorityError::Unavailable(DurabilityError::RootNotReady)
        ));
        for terminal in [
            CharacterAuthorityError::Rejected,
            CharacterAuthorityError::Conflict,
            CharacterAuthorityError::NameUnavailable,
            CharacterAuthorityError::Unavailable(DurabilityError::Unavailable),
            CharacterAuthorityError::Unavailable(DurabilityError::InvalidStoredState),
        ] {
            assert!(!character_authority_retryable(&terminal), "{terminal:?}");
        }
    }

    #[test]
    fn a_busy_holder_is_retried_within_one_bootstrap_window() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let busy = || CharacterAuthorityError::Unavailable(DurabilityError::RootNotReady);
            assert!(holder_busy(&busy()));
            assert!(!holder_busy(&CharacterAuthorityError::Unavailable(
                DurabilityError::CommitOutcomeUnknown
            )));
            assert!(!holder_busy(&CharacterAuthorityError::Rejected));

            // A holder busy for two tries is retried and the step then succeeds.
            let budget = tokio::time::Instant::now() + Duration::from_secs(5);
            let mut outcomes = [Err(busy()), Err(busy()), Ok(7)].into_iter();
            let mut calls = 0;
            let result = retry_busy(None, budget, holder_busy, async || {
                calls += 1;
                outcomes.next().expect("outcome")
            })
            .await;
            assert!(matches!(result, Ok(7)));
            assert_eq!(calls, 3);

            // Any other outcome is final after one try.
            let mut calls = 0;
            let result: Result<(), _> = retry_busy(None, budget, holder_busy, async || {
                calls += 1;
                Err(CharacterAuthorityError::Rejected)
            })
            .await;
            assert!(matches!(result, Err(CharacterAuthorityError::Rejected)));
            assert_eq!(calls, 1);

            // A holder busy past the window fails by the budget, not later.
            let budget = tokio::time::Instant::now() + Duration::from_millis(500);
            let result: Result<(), _> =
                retry_busy(None, budget, holder_busy, async || Err(busy())).await;
            assert!(holder_busy(&result.expect_err("busy past the window")));
            assert!(tokio::time::Instant::now() < budget + Duration::from_millis(100));
        });
    }

    /// Staging node boot (PvP bootstrap): a busy step of an owner that may not wait for the
    /// holder failed only when its window ran out, after retrying without ever yielding.
    #[test]
    fn a_busy_holder_fails_at_once_where_holder_waits_are_forbidden() {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::foundation::{ChannelId, WorldId};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")
                .expect("lazy root");
            let identity = |seed| {
                [
                    seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
                ]
            };
            let lane = SpellLane::new(
                WorldId::decode(&identity(1)).expect("world"),
                ChannelId::decode(&identity(2)).expect("channel"),
            );
            let _permit = lane.try_acquire_unparked().expect("idle test lane");
            assert!(crate::durability::holder_wait_forbidden());
            let busy = || CharacterAuthorityError::Unavailable(DurabilityError::RootNotReady);
            let budget = tokio::time::Instant::now() + Duration::from_millis(300);
            let mut calls = 0_u64;
            let result: Result<(), _> = retry_busy(Some(&root), budget, holder_busy, async || {
                calls += 1;
                Err(busy())
            })
            .await;
            assert!(holder_busy(&result.expect_err("busy holder")));
            assert_eq!(calls, 1);
        });
    }

    #[test]
    fn boot_step_lines_name_the_step_and_only_the_error_class() {
        use crate::durability::{DurabilityError, SqlxFailureClass};
        assert_eq!(
            boot_step_detail("descriptor", &DurabilityError::RootPassDeadlineExceeded),
            "step=\"descriptor\" error=RootPassDeadlineExceeded"
        );
        assert_eq!(
            boot_step_detail(
                "custody claim",
                &DurabilityError::Database(SqlxFailureClass::Database(None))
            ),
            "step=\"custody claim\" error=Database(Database(None))"
        );
        assert_eq!(
            boot_step_retry_detail("descriptor", 2, &DurabilityError::RootNotReady),
            "run=2 step=\"descriptor\" error=RootNotReady"
        );
    }

    #[test]
    fn budgeted_backoff_returns_by_the_deadline() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            // Unclamped, attempt 9 would sleep the full 5 s cap.
            let started = tokio::time::Instant::now();
            let deadline = started + Duration::from_millis(300);
            let mut attempt = 9;
            backoff_within(&mut attempt, Some(deadline)).await;
            let elapsed = started.elapsed();
            assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
            assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
            assert_eq!(attempt, 10);
            // Past the deadline it does not sleep at all.
            let late = tokio::time::Instant::now();
            backoff_within(&mut attempt, Some(deadline)).await;
            assert!(late.elapsed() < Duration::from_millis(100));
        });
    }

    #[test]
    fn map_cutover_a_fixture_config_skips_and_a_bundle_config_is_checked_before_durability() {
        use super::super::config::tests::{NODE, WORLD_BUNDLE};
        let gate = |document: &str, bytes: &[u8]| {
            let config = NodeConfig::parse(document.as_bytes()).expect("config");
            world_bundle_gate(&config, |_| Ok(bytes.to_vec()))
        };

        // No `[world_bundle]`: the fixture entry room goes on to serve; nothing is read.
        let config = NodeConfig::parse(NODE.as_bytes()).expect("fixture config");
        let fixture = world_bundle_gate(&config, |_| Err(invalid("world_bundle.path")));
        assert!(matches!(fixture, Ok(None)));

        let (bytes, pins) = crate::map::boot::tests::bundle();
        let digest: String = pins.digest.iter().map(|b| format!("{b:02x}")).collect();
        let configured = format!("{NODE}{WORLD_BUNDLE}")
            .replace(
                "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
                &digest,
            )
            .replace("start_x = 100", "start_x = 2")
            .replace("start_y = 200", "start_y = 0");
        let bundle = configured.replace(
            "map_revision = \"map-1\"",
            &format!("map_revision = \"{digest}\""),
        );
        assert!(matches!(gate(&bundle, &bytes), Ok(Some(_))));
        // Each check that needs no item definition refuses before any durable step.
        assert!(matches!(
            gate(&configured, &bytes),
            Err(BootError::WorldBundle(
                crate::map::boot::BootRefusal::MapRevision
            ))
        ));
        assert!(matches!(
            gate(&bundle.replace("start_x = 2", "start_x = 4"), &bytes),
            Err(BootError::WorldBundle(
                crate::map::boot::BootRefusal::StartNotEnterable
            ))
        ));
        assert!(matches!(
            gate(&bundle.replace("\"rev-1\"", "\"rev-2\""), &bytes),
            Err(BootError::WorldBundle(crate::map::boot::BootRefusal::Load(
                crate::map::LoadError::ContentRevision
            )))
        ));
        let config = NodeConfig::parse(bundle.as_bytes()).expect("bundle config");
        let unreadable = world_bundle_gate(&config, |_| Err(invalid("world_bundle.path")));
        assert!(matches!(
            unreadable,
            Err(BootError::Startup(StartupError::Invalid {
                key: "world_bundle.path"
            }))
        ));
    }

    /// #1916: a bundle whose palette names Items boots on the real path, from the active
    /// generation's Item key set and profiles, not from the entry room's content, and its
    /// Channel pin carries the bundle's identities.
    #[test]
    fn boot_realizes_both_d116_rats_on_the_den_cells_before_readiness() {
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let runtime = || {
            ChannelRuntimeV1::from_committed_assignment(
                world,
                channel,
                node,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                8,
                oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(
                    world,
                ),
            )
            .expect("runtime")
        };
        let mut booted = runtime();
        assert_eq!(
            realize_fixture_spawns(&mut booted, room.spawn_source().cloned(), false).ok(),
            Some(2)
        );
        let rats = booted
            .spawn_point_creatures()
            .into_iter()
            .map(|(_, cell, live)| ((cell.x, cell.y, cell.floor), live.is_some()))
            .collect::<Vec<_>>();
        assert_eq!(rats, vec![((2, 0, 0), true), ((2, -1, 0), true)]);
        // A bundle World realizes no fixture spawn.
        let mut bundle = runtime();
        assert_eq!(
            realize_fixture_spawns(&mut bundle, room.spawn_source().cloned(), true).ok(),
            Some(0)
        );
        assert!(bundle.spawn_point_creatures().is_empty());
    }

    /// SPAWN-1b (Codex P1 on #1981, `CREATUREAI0-RL-14`): an activation above one window is
    /// realized one window of at most 4,096 points per 50 ms owner window, not in one turn; a
    /// shutdown requested meanwhile stops it before readiness.
    #[test]
    fn spawn1b_activation_is_paced_one_window_per_owner_window() {
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        let runtime = || {
            ChannelRuntimeV1::from_committed_assignment(
                world,
                channel,
                node,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                9_000,
                oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(
                    world,
                ),
            )
            .expect("runtime")
        };
        // 131 sources of 63 points: 8,253 points in windows of 4,096, 4,096 and 61.
        let sources = || -> Vec<crate::map::boot::BundleSpawnFacts> {
            (0..131)
                .map(|_| {
                    let points = (0..63)
                        .map(|x| {
                            ActivationSpawnPoint::from((
                                (x, 0, 7),
                                60_000,
                                "oteryn:creature/rat".to_string(),
                                20,
                                false,
                            ))
                        })
                        .collect::<Vec<_>>();
                    (points, 5_000)
                })
                .collect::<Vec<_>>()
        };
        let executor = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        executor.block_on(async {
            let mut paced = runtime();
            let started = std::time::Instant::now();
            let realized =
                realize_activation_paced(&mut paced, sources(), &CancellationToken::new()).await;
            assert_eq!(realized.ok(), Some(Some((8_253, 3))));
            assert!(started.elapsed() >= Duration::from_millis(100));
            assert_eq!(paced.spawn_point_creatures().len(), 8_253);

            let stopped = CancellationToken::new();
            stopped.cancel();
            let mut cancelled = runtime();
            assert_eq!(
                realize_activation_paced(&mut cancelled, sources(), &stopped)
                    .await
                    .ok(),
                Some(None)
            );
        });
    }

    /// SPAWN-1b (Codex P1 4243711197 on #1981): a family of the pinned pre-production bundle's
    /// shape, 51,078 sources with 82,673 active points of which 31,595 sources mix two
    /// creatures and delays, is 51,078 runtime sources: within `CREATUREAI0-RL-02` (65,536),
    /// where one runtime source per creature/delay run would be 82,673 and refuse. It realizes
    /// paced, in 21 owner windows.
    #[test]
    fn spawn1b_bundle_scale_family_stays_one_runtime_source_per_bundle_source() {
        use oteryn_world_bundle::spawn::{Creature, Direction, Period, Point, Source, Table};
        const SOURCES: usize = 51_078;
        const POINTS: usize = 82_673;
        let point = |creature, x, respawn_ms| Point {
            weight: None,
            creature,
            x,
            y: 5,
            direction: Direction::South,
            respawn_ms,
            boss_policy: None,
        };
        let creature = |key: &str| Creature {
            key: key.into(),
            period: Period::All,
        };
        let table = Table {
            creatures: vec![
                creature("oteryn:creature/bat"),
                creature("oteryn:creature/rat"),
            ],
            sources: (0..SOURCES)
                .map(|index| {
                    let x = u16::try_from(index % 1_024).expect("small");
                    let mut points = vec![point(1, x, 60_000)];
                    if index < POINTS - SOURCES {
                        points.push(point(0, x, 30_000));
                    }
                    Source {
                        key: format!("oteryn:spawn/{index:05}"),
                        floor: -7,
                        x,
                        y: 5,
                        points,
                    }
                })
                .collect(),
        };
        assert_eq!(table.point_count(), POINTS);
        let sources = crate::map::boot::table_activation_spawns(&table, |key| {
            Some((if key.ends_with("rat") { 20 } else { 35 }, false))
        })
        .expect("served creatures");
        drop(table);
        assert_eq!(sources.len(), SOURCES);
        assert_eq!(
            sources.iter().map(|source| source.0.len()).sum::<usize>(),
            POINTS
        );

        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            POINTS + 1_000,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )
        .expect("runtime");
        let executor = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        let realized = executor.block_on(realize_activation_paced(
            &mut runtime,
            sources,
            &CancellationToken::new(),
        ));
        assert_eq!(realized.ok(), Some(Some((POINTS, 21))));
        assert_eq!(runtime.spawn_point_creatures().len(), POINTS);
    }

    #[test]
    fn map_cutover_b_a_bundle_with_items_boots_from_the_active_generation() {
        const KEYS: &[u8] =
            include_bytes!("../../../../tools/content-schema/native-gameplay/item-keys.json");
        // MAP-DOOR-1: the solid entry is the closed door appearance 1629, whose open item 1630
        // the generation also serves.
        let (boxed, coin) = ("oteryn:item.tibia.i1629", "oteryn:item.tibia.i1000");
        let probe =
            crate::content::native_gameplay::test_support::activated_with_item_keys(Some(KEYS));
        let probe_index = probe
            .active()
            .expect("active")
            .native_gameplay()
            .and_then(|state| state.item_index())
            .expect("index");
        let compact_id = |key: &str| {
            let revision = probe_index.revision(key).expect("revision");
            probe_index
                .definition_ref("Item", key, revision)
                .expect("reference")
                .get()
                - 1
        };
        let (boxed_id, coin_id) = (compact_id(boxed), compact_id(coin));
        let (bytes, pins) =
            crate::map::boot::tests::bundle_with_item_ids((boxed, boxed_id), (coin, coin_id));
        let mut revision = String::from("sha256:");
        for byte in pins.digest {
            revision.push_str(&format!("{byte:02x}"));
        }
        let boot_pins = crate::map::boot::BootPins {
            bundle: pins,
            map_revision: revision,
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        };
        let checked = || crate::map::boot::check(bytes.clone(), boot_pins.clone()).expect("check");
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let with =
            crate::content::native_gameplay::test_support::activated_with_item_keys(Some(KEYS));
        let gameplay = with.active().expect("active").native_gameplay();
        let index = gameplay
            .and_then(|state| state.item_index())
            .expect("index");
        let booted = boot_bundle_items(checked(), world, channel, gameplay).expect("booted");
        // The active profile does not classify 1629 as a Door (`item_type`), so no door is
        // placed whatever its appearance id, and a preprod node refuses to serve this bundle
        // rather than open a doorway in name only.
        assert_eq!(booted.facts().doors().len(), 0);
        assert_eq!(booted.facts().doors().sealed(), 0);
        assert!(matches!(
            boot_bundle_world(checked(), world, channel, gameplay),
            Err(BootError::WorldBundle(
                crate::map::boot::BootRefusal::NoDoors
            ))
        ));
        for (key, x, compact) in [(boxed, 6, boxed_id), (coin, 7, coin_id)] {
            use crate::map::view::MapFacts;
            let reference = index
                .definition_ref("Item", key, index.revision(key).expect("revision"))
                .expect("reference");
            let at = crate::map::overlay::TilePos { x, y: 0, floor: -7 };
            let entry = booted
                .facts()
                .base_entry(at, 1, compact)
                .expect("item facts");
            assert_eq!(
                entry.definition,
                oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference)
            );
        }
        // #1916: the Channel pin of the booted World carries the bundle's map-revision and frame
        // identities, never the entry room's, and starts at the bundle start (legacy `z` 7).
        let entry =
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world);
        let pin = bundle_channel_pin(&entry, &booted).expect("pin");
        let map_revision: [u8; 32] =
            <sha2::Sha256 as sha2::Digest>::digest(boot_pins.map_revision.as_bytes()).into();
        assert_eq!(booted.map_revision_digest(), map_revision);
        assert_eq!(
            pin,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::from_activation(
                world,
                entry.activation_sequence(),
                entry.server_artifact_digest(),
                entry.client_artifact_digest(),
                booted.frame_binding_digest(world),
                map_revision,
                (2, 0, 7),
            )
        );
        assert_ne!(pin.map_revision_digest(), entry.map_revision_digest());
        assert_ne!(pin.frame_binding_digest(), entry.frame_binding_digest());
        let other = WorldId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3])
            .expect("other world");
        assert_ne!(
            booted.frame_binding_digest(other),
            booted.frame_binding_digest(world)
        );
        // MAP-DOOR-1: the same bundle with a plain solid box in place of the door places no door,
        // and a preprod node refuses to serve it.
        let (plain, plain_pins) = crate::map::boot::tests::bundle_with_items(
            "oteryn:item.tibia.i100",
            "oteryn:item.tibia.i1000",
        );
        let plain_revision: String = plain_pins
            .digest
            .iter()
            .fold(String::from("sha256:"), |text, byte| {
                format!("{text}{byte:02x}")
            });
        let plain_checked = crate::map::boot::check(
            plain,
            crate::map::boot::BootPins {
                bundle: plain_pins,
                map_revision: plain_revision,
                start: boot_pins.start,
            },
        )
        .expect("check");
        assert!(matches!(
            boot_bundle_world(plain_checked, world, channel, gameplay),
            Err(BootError::WorldBundle(
                crate::map::boot::BootRefusal::NoDoors
            ))
        ));
        // A generation without an Item key set names no Item: the same bundle fails closed.
        let without = crate::content::native_gameplay::test_support::activated_with_item_keys(None);
        let gameplay = without.active().expect("active").native_gameplay();
        assert!(matches!(
            boot_bundle_world(checked(), world, channel, gameplay),
            Err(BootError::WorldBundle(_))
        ));
    }

    #[test]
    fn map_floor_activation_counts_floor_changes_and_refuses_a_flat_bundle() {
        use crate::map::boot::tests::{bundle, floor_bundle, floor_items, floor_pins, items};
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let (bytes, pins) = floor_bundle();
        let floors = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .expect("floor bundle");
        assert_eq!(activate_floor_changes(&floors).expect("activated"), 2);

        // A bundle none of whose entries is a catalogue floor change refuses readiness.
        let (bytes, pins) = bundle();
        let mut revision = String::from("sha256:");
        for byte in pins.digest {
            revision.push_str(&format!("{byte:02x}"));
        }
        let flat = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                bundle: pins,
                map_revision: revision,
                start: crate::map::overlay::TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            items,
        )
        .expect("flat bundle");
        assert!(matches!(
            activate_floor_changes(&flat),
            Err(BootError::WorldBundle(
                crate::map::boot::BootRefusal::NoFloorChanges
            ))
        ));
        // Bad floor-change data refuses the boot before it can be activated.
        let (bytes, pins) = crate::map::boot::tests::floor_bundle_with(true);
        assert!(matches!(
            crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items),
            Err(crate::map::boot::BootRefusal::FloorChain(_))
        ));
    }

    #[test]
    fn boot_error_codes_match_the_registry() {
        use crate::native_admission_source::runtime_status::NotDeliveredKind;
        let mut codes: Vec<_> = BootErrorKind::ALL.iter().map(|kind| kind.code()).collect();
        codes.extend(LogKind::ALL.iter().map(|kind| kind.code()));
        codes.extend(NotDeliveredKind::ALL.iter().map(|kind| kind.code()));
        crate::durability::sqlstate_codes::test_support::assert_in_registry(&codes);
    }

    #[test]
    fn not_delivered_classes_map_to_5001_through_5007() {
        use crate::native_admission_source::runtime_status::NotDelivered as N;
        let classes = [
            N::InvalidReport,
            N::Malformed,
            N::Unauthenticated,
            N::Conflict,
            N::RateLimited,
            N::InvalidResponse,
            N::Unavailable,
        ];
        let numbers: Vec<u32> = classes.iter().map(|class| class.code().number).collect();
        assert_eq!(numbers, (5001..=5007).collect::<Vec<_>>());
    }

    #[test]
    fn boot_failed_parses_in_order_keeps_its_exit_status_and_has_no_player_fields() {
        let cases = [
            (
                BootError::Startup(StartupError::Invalid { key: "x" }),
                10,
                2001,
            ),
            (BootError::Startup(StartupError::Database("x")), 11, 2002),
            (BootError::Registration, 12, 2003),
            (BootError::SourceCustody("x"), 13, 2004),
            (BootError::CharacterAuthority, 14, 2005),
            (BootError::AssignmentWait, 15, 2006),
            (BootError::Bind("x"), 16, 2007),
            (BootError::Readiness("x"), 17, 2008),
            (BootError::ClockSkew, 17, 2009),
            (BootError::Serve, 18, 2010),
            (BootError::ContentActivation("x"), 19, 2011),
            (
                BootError::WorldBundle(crate::map::boot::BootRefusal::MapRevision),
                20,
                2012,
            ),
            (
                BootError::Startup(StartupError::Schema(
                    crate::durability::SchemaCompatibility::Newer {
                        applied: 12,
                        expected: 11,
                    },
                )),
                22,
                2016,
            ),
            (
                BootError::NpcCatalogueMismatch {
                    bundle: "a".into(),
                    loaded: "b".into(),
                },
                23,
                2017,
            ),
            (
                BootError::WorldEpochMismatch {
                    epoch: 3,
                    phase: "active",
                    field: "world_bundle",
                    expected: "a".into(),
                    configured: "b".into(),
                },
                24,
                2018,
            ),
        ];
        for (error, exit, number) in cases {
            assert_eq!(error.exit_code(), exit);
            let text = boot_failed_line(
                PROCESS,
                &error,
                Some("0192e0a8-0000-7000-8000-000000000001"),
                9,
            );
            let parsed = oteryn_error_codes::parse_line(&text).expect("parses in field order");
            assert_eq!(parsed.event, "boot_failed");
            assert_eq!(parsed.code, Some(number));
            assert_eq!(parsed.detail.as_deref(), Some(error.to_string().as_str()));
            assert!(!text.contains("character="));
        }
        // A reason that forges fields stays inside `detail`.
        let hostile = BootError::SourceCustody("x\" code=E9999 name=FAKE\nsecond");
        let text = boot_failed_line(PROCESS, &hostile, None, 1);
        assert_eq!(text.lines().count(), 1);
        assert_eq!(
            oteryn_error_codes::parse_line(&text).expect("parses").code,
            Some(2004)
        );
    }

    #[test]
    fn a_connection_scoped_line_has_the_trace_and_no_character_field() {
        let (level, module, event, detail) =
            split_event("event=character_bootstrap result=rejected");
        let trace = "0192e0a8-0000-7000-8000-000000000002";
        let text = oteryn_error_codes::Line::new(level, module, event)
            .trace(trace)
            .detail(detail)
            .render(PROCESS, 3);
        let parsed = oteryn_error_codes::parse_line(&text).expect("parses");
        assert_eq!(parsed.trace.as_deref(), Some(trace));
        assert!(!text.contains("character="));
        assert!(!text.contains("character_id"));
    }

    #[tokio::test]
    async fn boot_report_is_returned_by_local_control_health()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?;
        let (mut client, mut server) = UnixStream::pair()?;
        client.write_all(b"health\n").await?;
        client.shutdown().await?;
        let request = handle_control(&mut server).await.ok_or("health request")?;
        let reply = control_health_reply(&request, &root).ok_or("health response")?;
        server.write_all(reply.as_bytes()).await?;
        server.shutdown().await?;
        let mut response = Vec::new();
        client.read_to_end(&mut response).await?;
        let response: serde_json::Value = serde_json::from_slice(&response)?;
        assert!(response["boot_report"]["build_id"].is_string());
        assert!(response["boot_report"]["steps"].is_array());
        assert_eq!(response["workers"].as_array().map(Vec::len), Some(8));
        Ok(())
    }

    #[test]
    fn diagnose_filter_accepts_only_a_registered_code_shape() {
        assert!(control_diagnose(b"diagnose\n").is_some());
        assert!(control_diagnose(b"diagnose E4001\n").is_some());
        assert!(control_diagnose(b"diagnose E40\n").is_none());
        assert!(control_diagnose(b"diagnose player-id\n").is_none());
    }

    #[test]
    fn scheduler_failures_reach_health_and_diagnose() {
        {
            let mut span = super::super::scheduler_diagnostics::job(
                oteryn_error_codes::Level::Info,
                "test_pass",
            );
            span.set_outcome("failed");
            span.set_code(
                super::super::scheduler_diagnostics::SchedulerErrorKind::JobFailed.code(),
            );
        }

        let diagnose = control_diagnose(b"diagnose E2015\n").expect("valid diagnose command");
        assert!(diagnose.contains("\"code\":\"E2015\""));
        assert!(diagnose.contains("\"module\":\"scheduler\""));
        assert!(diagnose.contains("\"event\":\"job_end\""));
    }

    #[test]
    fn tool_failures_carry_their_own_code_and_a_sqlstate_code_wins() {
        use crate::durability::sqlstate_codes::ToolKind;
        let plain = std::io::Error::other("db url missing");
        let text = tool_failure_line(
            "oteryn-game-migrate",
            ToolKind::MigrationFailed.code(),
            &plain,
            None,
            4,
        );
        let parsed = oteryn_error_codes::parse_line(&text).expect("parses");
        assert_eq!(parsed.code, Some(3010));
        assert_eq!(parsed.detail.as_deref(), Some("db url missing"));
        let text = tool_failure_line(
            "oteryn-game-import-proficiencies",
            ToolKind::ProficiencyImportFailed.code(),
            &plain,
            None,
            4,
        );
        assert_eq!(
            oteryn_error_codes::parse_line(&text).expect("parses").code,
            Some(3011)
        );
    }

    #[test]
    fn exit_codes_are_distinct_per_class() {
        let codes = [
            BootError::Startup(StartupError::Invalid { key: "x" }).exit_code(),
            BootError::Startup(StartupError::Database("x")).exit_code(),
            BootError::Registration.exit_code(),
            BootError::SourceCustody("x").exit_code(),
            BootError::CharacterAuthority.exit_code(),
            BootError::AssignmentWait.exit_code(),
            BootError::Bind("x").exit_code(),
            BootError::Readiness("x").exit_code(),
            BootError::Serve.exit_code(),
            BootError::ContentActivation("x").exit_code(),
            BootError::WorldBundle(crate::map::boot::BootRefusal::MapRevision).exit_code(),
            BootError::Startup(StartupError::Schema(
                crate::durability::SchemaCompatibility::Incompatible,
            ))
            .exit_code(),
            BootError::NpcCatalogueMismatch {
                bundle: "a".into(),
                loaded: "b".into(),
            }
            .exit_code(),
            BootError::WorldEpochMismatch {
                epoch: 0,
                phase: "active",
                field: "world_bundle",
                expected: "a".into(),
                configured: "b".into(),
            }
            .exit_code(),
        ];
        let unique: std::collections::BTreeSet<_> = codes.iter().collect();
        assert_eq!(unique.len(), codes.len());
    }

    /// NODEBOOT-1: a boot step retried by [`with_retries`] gets the holder although a
    /// background pass takes it back within a millisecond of each return, as the boot-time
    /// highscore, guild and market passes did before the custody claim.
    #[test]
    fn a_boot_step_gets_a_holder_that_background_passes_keep_busy()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{self as fixture, Harness};
        let Some(admin) = fixture::configured_admin() else {
            return Ok(());
        };
        fixture::runtime()?.block_on(async {
            let harness = Harness::create(admin, "boot_step_busy_holder", true).await?;
            let root = harness.root.clone();
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let background = tokio::spawn({
                let root = root.clone();
                let stop = std::sync::Arc::clone(&stop);
                async move {
                    while !stop.load(std::sync::atomic::Ordering::Acquire) {
                        if let CheckoutOutcome::Acquired(pass) =
                            root.checkout_semantic_pass().checkout_outcome()
                        {
                            let _ = pass
                                .run(|_holder, _deadline| {
                                    Box::pin(async {
                                        tokio::time::sleep(Duration::from_millis(300)).await;
                                        Ok(())
                                    })
                                })
                                .await;
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                }
            });
            tokio::time::sleep(Duration::from_millis(20)).await;
            let result = with_retries(
                &root,
                (Step::CustodyClaim, BootErrorKind::SourceCustodyFailed),
                Duration::from_secs(2),
                boot_step_retryable,
                root_busy,
                || async {
                    (match root.checkout_semantic_pass().checkout_outcome() {
                        oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(
                            value,
                        ) => Ok(value),
                        oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => Err(
                            oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(
                                busy,
                            ),
                        ),
                        oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => {
                            Err(error)
                        }
                    })?
                    .run(|_holder, _deadline| Box::pin(async { Ok(()) }))
                    .await
                },
            )
            .await;
            stop.store(true, std::sync::atomic::Ordering::Release);
            background.await?;
            harness.cleanup().await?;
            assert!(result.is_ok(), "{result:?}");
            Ok(())
        })
    }

    /// A boot step whose holder recovers only after the first readiness window still gets
    /// a full window and a real wait on every later attempt; a window computed once before
    /// the retry loop let the remaining attempts fail at once.
    #[test]
    fn a_boot_step_waits_for_the_holder_on_every_attempt() -> Result<(), Box<dyn std::error::Error>>
    {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let root = DurabilityRoot::connect_test_runtime("postgres://node@127.0.0.1:1/game")?;
            let recovered_at = tokio::time::Instant::now() + Duration::from_millis(2_500);
            let calls = std::cell::Cell::new(0_u32);
            let result = with_retries(
                &root,
                (Step::CustodyClaim, BootErrorKind::SourceCustodyFailed),
                Duration::from_secs(2),
                boot_step_retryable,
                root_busy,
                || {
                    calls.set(calls.get() + 1);
                    async move {
                        if tokio::time::Instant::now() < recovered_at {
                            Err(crate::durability::DurabilityError::RootNotReady)
                        } else {
                            Ok(())
                        }
                    }
                },
            )
            .await;
            assert!(result.is_ok(), "{result:?} after {} calls", calls.get());
            Ok(())
        })
    }

    #[test]
    fn serving_configuration_is_validated_before_readiness() {
        // Guard the composition boundary: each fallible environment loader must
        // finish before publishing a ready node, including on early boot errors.
        let source = include_str!("serve.rs");
        let boot = source
            .split_once("async fn boot_and_serve(")
            .expect("boot entry")
            .1;
        let boot = boot.split_once("#[cfg(test)]").expect("test boundary").0;
        let publication = boot.find("readiness.publish()").expect("ready publication");
        let stream_preflight = boot
            .find("prepare_platform_stream_clients(")
            .expect("preflight prepares Premium and stream clients");
        let journal_preflight = boot
            .find("journal_worker::prepare(config, &material.gameplay_chain)")
            .expect("preflight prepares Journal with the serving chain");
        assert!(boot.contains(".chain(journal.iter().map(|publication| &publication.leaf))"));
        let stream_spawn = boot
            .find("spawn_platform_streams(root, stream_pullers)")
            .expect("node starts the prepared clients");
        let supervisor = boot
            .find("supervision::supervise(")
            .expect("serving owns the spawned tasks");
        assert!(
            journal_preflight < stream_preflight
                && stream_preflight < publication
                && publication < stream_spawn
                && stream_spawn < supervisor
        );
        let load = source
            .split_once("fn load(config_path:")
            .expect("node material loader")
            .1;
        let load = load
            .split_once("Ok(Material {")
            .expect("material construction")
            .0;
        assert!(load.contains("CoinClient::configured_pair()"));
        assert!(source.contains("boot_report::complete(Step::Configuration, load(config_path))?"));
        for loader in [
            "prepare_platform_stream_clients(",
            "CastRuntimeConfig::from_env(",
            "material.coins.lock()",
            "OTERYN_ACTIVITY_INSTANCE_ID",
        ] {
            assert!(
                boot.find(loader).expect("serving configuration loader") < publication,
                "{loader} can reject boot after ready=true was committed"
            );
        }
    }
}
