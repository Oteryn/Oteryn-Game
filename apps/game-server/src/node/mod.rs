//! Startable GameNode composition (OPS-NODE-BOOT-01): the closed
//! configuration, descriptor-based file checks and the operator file formats
//! shared by `oteryn-game-server serve` and `oteryn-game-ops`.

pub mod admin_outfit_correction;
mod admin_socket;
#[cfg(test)]
pub(crate) use admin_socket::messages::dispatch_messages_fixture;
#[cfg(test)]
pub(crate) use admin_socket::raid::{dispatch_fixture, tick_schedule_fixture};
#[cfg(test)]
pub(crate) use admin_socket::save::dispatch_save_fixture;
#[cfg(test)]
pub(crate) use admin_socket::spawn::{
    dispatch_spawn_fixture, reconcile_spawn_fixture, reserve_pending_spawn_fixture,
};
mod boot_report;
pub mod broadcast;
mod character_relocation;
#[cfg(test)]
pub(crate) use admin_socket::execute_adm_g12_case;
pub mod config;
pub mod descriptor_facts;
mod log_file;
pub(crate) mod maintenance_stages;
mod metrics_exporter;
mod metrics_http;
pub mod offline_admin;
mod quest_log_content;
mod runtime_status;
mod scheduler_diagnostics;
pub mod serve;
pub(crate) mod world_admission;

#[cfg(feature = "test-support")]
pub use admin_socket::adm_g10::AdmG10Route;
#[cfg(test)]
pub(crate) use admin_socket::conformance_socket;
pub use admin_socket::gpo_3::execute_character_session_disconnect;
pub use admin_socket::staff_rename::StaffRenameRoute;
pub use admin_socket::{OfflineCharacterAdminReply, execute_offline_character_admin};
pub use admin_socket::{RescuePlacementMap, execute_character_rescue};

pub use oteryn_gameplay_node_files::{operator_files, secure_file};

use crate::durability::{
    DurabilityError, DurabilityRoot, DurabilityRootConfig, SchemaCompatibility, WriteSettings,
};
use config::DatabaseConfig;
use secure_file::{FileClass, FileError};

/// Upper bounds on the database credential files.
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MAX_ROOT_CA_BYTES: usize = 64 * 1024;

/// Use one OS identity for operator and service in explicitly opted-in qualification builds.
#[cfg(feature = "qualification-unprivileged")]
pub fn qualification_operator_uid() -> Option<u32> {
    qualification_operator_uid_for_setting(
        secure_file::effective_uid(),
        std::env::var_os("NODE_BOOT_UNPRIVILEGED").as_deref(),
    )
}

/// Builds without unprivileged qualification keep the deployment identity checks.
#[cfg(not(feature = "qualification-unprivileged"))]
pub const fn qualification_operator_uid() -> Option<u32> {
    None
}

/// Resolve the qualification UID from an explicit setting and the compiled feature.
pub fn qualification_operator_uid_for_setting(
    invoking: u32,
    setting: Option<&std::ffi::OsStr>,
) -> Option<u32> {
    #[cfg(feature = "qualification-unprivileged")]
    {
        (setting == Some(std::ffi::OsStr::new("1"))).then_some(invoking)
    }
    #[cfg(not(feature = "qualification-unprivileged"))]
    {
        let _ = (invoking, setting);
        None
    }
}

/// A startup input failure. `key` names the configuration key whose value or
/// file failed; neither value nor content is ever carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupError {
    File {
        key: &'static str,
        error: FileError,
    },
    Invalid {
        key: &'static str,
    },
    Database(&'static str),
    /// The database answered, but its migrations are not exactly the ones of this binary.
    Schema(SchemaCompatibility),
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File { key, error } => write!(formatter, "file for `{key}` rejected: {error:?}"),
            Self::Invalid { key } => write!(formatter, "invalid value for `{key}`"),
            Self::Database(stage) => write!(formatter, "durability root unavailable at {stage}"),
            Self::Schema(SchemaCompatibility::Older { applied, expected }) => write!(
                formatter,
                "database schema is older than this server: newest applied migration {applied}, \
                 this server needs {expected}; run oteryn-game-migrate of this release"
            ),
            Self::Schema(SchemaCompatibility::Newer { applied, expected }) => write!(
                formatter,
                "database schema is newer than this server: newest applied migration {applied}, \
                 this server knows {expected}; start the release that applied it"
            ),
            Self::Schema(SchemaCompatibility::MissingMigrationLedger) => formatter.write_str(
                "database has no migration ledger; run oteryn-game-migrate of this release",
            ),
            Self::Schema(state) => write!(
                formatter,
                "database migrations are not the ones of this server: {state:?}"
            ),
        }
    }
}

impl std::error::Error for StartupError {}

/// Read one checked file for configuration key `key`.
pub fn read_file(
    key: &'static str,
    path: &std::path::Path,
    class: FileClass,
    owner: u32,
    max: usize,
) -> Result<Vec<u8>, StartupError> {
    secure_file::read_checked(path, class, owner, max)
        .map_err(|error| StartupError::File { key, error })
}

/// Connect the explicit, TLS-verified durability root from the D1 fields and
/// require it to report ready. The password and CA files are secret files of
/// `owner`.
pub async fn connect_root(
    database: &DatabaseConfig,
    owner: u32,
) -> Result<DurabilityRoot, StartupError> {
    let password = read_file(
        "database.password_file",
        &database.password_file,
        FileClass::Secret,
        owner,
        MAX_PASSWORD_BYTES,
    )?;
    let password = std::str::from_utf8(&password)
        .map_err(|_| StartupError::Invalid {
            key: "database.password_file",
        })?
        .trim_end_matches(['\n', '\r']);
    let root_ca = read_file(
        "database.root_ca_file",
        &database.root_ca_file,
        FileClass::Secret,
        owner,
        MAX_ROOT_CA_BYTES,
    )?;
    if let Some(cores) = database
        .cores
        .filter(|cores| *cores < database.write_connections)
    {
        // Allowed, for tests of the database server.
        let number = |number: u32| oteryn_error_codes::FieldValue::U64(u64::from(number));
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Warn,
                "node",
                "database_connections_above_cores",
            )
            .field("write_connections", number(database.write_connections))
            .field("cores", number(cores)),
        );
    }
    let config = DurabilityRootConfig::new(
        database.transport_ip,
        database.port,
        &database.tls_server_name,
        &database.database,
        &database.username,
        password,
        &root_ca,
    )
    .map_err(|_: DurabilityError| StartupError::Invalid { key: "database" })?
    .with_holder_slot(database.holder_slot)
    .with_read_connections(database.read_connections)
    .with_writes(WriteSettings {
        connections: database.write_connections,
        member_lock: database.slot_member_lock,
        background_synchronous_commit: database.background_synchronous_commit,
        group: database
            .save_group()
            .ok_or(StartupError::Database("save_group"))?,
        runtime_threads: database.runtime_threads,
    });
    let root = DurabilityRoot::new(config).map_err(|_| StartupError::Database("root"))?;
    require_ready(&root).await?;
    Ok(root)
}

/// Wait for the first usable holder. Only the exact migrations of this binary are served, in both
/// directions: an older server cannot know what a newer migration requires of its writes.
pub(crate) async fn require_ready(root: &DurabilityRoot) -> Result<(), StartupError> {
    match root.maintain_ready_once().await {
        Ok(true) => Ok(()),
        Err(DurabilityError::SchemaIncompatible(state)) => Err(StartupError::Schema(state)),
        _ => Err(StartupError::Database(root.holder_step())),
    }
}

/// Parse canonical lowercase UUID text into its 16 bytes.
pub fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 || [8, 13, 18, 23].iter().any(|index| bytes[*index] != b'-') {
        return None;
    }
    let digits: String = text.chars().filter(|character| *character != '-').collect();
    operator_files::hex_bytes::<16>(&digits).ok()
}

/// Canonical lowercase UUID text of 16 bytes.
#[must_use]
pub fn uuid_text(bytes: &[u8; 16]) -> String {
    let hex = operator_files::hex(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

mod cancellation;
pub mod guild_jobs;
mod guild_scheduler;
mod house_rent_scheduler;
pub(crate) mod market_scheduler;
pub(crate) mod raid_scheduler;
