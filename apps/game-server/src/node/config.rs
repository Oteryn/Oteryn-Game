//! Closed TOML configuration for `oteryn-game-server serve` and
//! `oteryn-game-ops` (OPS-NODE-BOOT-01 D1/D2).
//!
//! Unknown or duplicate keys reject, every value is required, no production
//! default exists, and secrets are given only as file references. Errors name
//! the failing key, never its value. The exceptions are the optional `[boot]`
//! table, without which the boot steps keep the ordinary semantic-pass deadline,
//! and `listener.handshake_deadline_ms`, which is 5000 when it is absent.

use crate::durability::channel_batch::GroupLimits;
use serde::Deserialize;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use super::metrics_exporter::MetricsConfig;

/// Registered maxima (`NTRANS-CONNECTIONS`, `NTRANS-HANDSHAKE`).
pub const MAX_CONNECTIONS: u32 = 256;
pub const MAX_HANDSHAKE_UNITS: u32 = 64;
/// Upper bound on the configuration document itself.
pub const MAX_CONFIG_BYTES: usize = 64 * 1024;
/// Bounded operator-assignment wait (D3 step 6).
pub const MAX_ASSIGNMENT_WAIT_MS: u64 = 24 * 60 * 60 * 1000;
pub const MAX_ENTRY_DEADLINE_MS: u64 = 60_000;
/// Bounds of `boot.pass_deadline_ms` (NODE-BOOT-DEADLINE-1): never shorter than the
/// ordinary `DB_PASS_DEADLINE`, never longer than `DurabilityRoot::MAX_BOOT_PASS_DEADLINE`.
pub const MIN_BOOT_PASS_DEADLINE_MS: u64 = 2_000;
pub const MAX_BOOT_PASS_DEADLINE_MS: u64 = 60_000;
/// Owner-accepted finite bound for the explicitly non-production first slice.
/// This is a required config value, never a production default or registry value.
pub const PREPRODUCTION_FIRST_SLICE_ACTOR_CAPACITY: u32 = 131_072;

/// A rejected configuration. `key` names the offending key; the value is never
/// echoed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub key: &'static str,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "invalid configuration key `{}`", self.key)
    }
}

impl std::error::Error for ConfigError {}

/// Whether the Channel can keep `players`, and every one of them may hold a connection.
fn players_fit(players: u32, max_connections: u32) -> bool {
    let (Ok(players), Ok(connections)) =
        (usize::try_from(players), usize::try_from(max_connections))
    else {
        return false;
    };
    crate::gameplay_transport::ChannelPlayerLimit::new(players)
        .is_some_and(|limit| limit.fits_listener(connections))
}

const fn reject<T>(key: &'static str) -> Result<T, ConfigError> {
    Err(ConfigError { key })
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    pub transport_ip: IpAddr,
    pub port: u16,
    pub tls_server_name: String,
    pub database: String,
    pub username: String,
    pub password_file: PathBuf,
    pub root_ca_file: PathBuf,
    /// Stable logical slot in the database's durability holder namespace. Required: every
    /// root sharing one database (node, ops, projection ops) needs its own slot.
    pub holder_slot: i32,
    /// Connections for reads beside the write holder; zero keeps every read on the holder.
    #[serde(default = "default_read_connections")]
    pub read_connections: u32,
    /// Connections that write at the same time. One, the default, sends every write through the
    /// holder; 64 are the most. More than one need `slot_member_lock`. A connection is opened when
    /// it is needed and closed after ten minutes without use. PostgreSQL has to allow the
    /// connections of every process together (`max_connections`).
    #[serde(default = "default_write_connections")]
    pub write_connections: u32,
    /// The cores of the database server. More write connections than these mostly wait for each
    /// other there, so the node says so in one line when it starts.
    #[serde(default)]
    pub cores: Option<u32>,
    /// The worker threads for the database tasks of this process. 0 takes one for each core, at
    /// most four; 64 are the most.
    #[serde(default)]
    pub runtime_threads: u32,
    /// Every connection holds a shared lock of the slot, so a new owner of the slot starts only
    /// after all of them have ended. A node without this setting waits for them as well when it
    /// starts, and gives up with `recovering_slot_members`.
    #[serde(default)]
    pub slot_member_lock: bool,
    /// Whether a background save waits until its commit is on disk.
    #[serde(default = "default_background_synchronous_commit")]
    pub background_synchronous_commit: bool,
    /// Whether item actions and positions are answered from memory and saved in the background,
    /// some seconds later at most. `false` writes every action before its answer, as it always was.
    #[serde(default = "default_background_save")]
    pub background_save: bool,
    /// The most item actions that one background save writes. One saves each action alone.
    #[serde(default = "default_save_group_items")]
    pub save_group_items: u32,
    /// So long after a background save has its locks it starts no other item action.
    #[serde(default = "default_save_group_time_ms")]
    pub save_group_time_ms: u32,
    /// Whether the audit events of finished items are deleted when their 90 days are over. They
    /// do not come back.
    #[serde(default)]
    pub item_audit_cleanup: bool,
}

impl DatabaseConfig {
    /// How much one background save takes, when both settings are within their bounds.
    pub(crate) fn save_group(&self) -> Option<GroupLimits> {
        let limits = GroupLimits {
            items: usize::try_from(self.save_group_items).ok()?,
            time: Duration::from_millis(u64::from(self.save_group_time_ms)),
        };
        limits.valid().then_some(limits)
    }
}

const fn default_save_group_items() -> u32 {
    64
}

const fn default_save_group_time_ms() -> u32 {
    50
}

const fn default_background_save() -> bool {
    true
}

const fn default_read_connections() -> u32 {
    6
}

const fn default_write_connections() -> u32 {
    1
}

const fn default_background_synchronous_commit() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterFenceConfig {
    pub fence_directory: PathBuf,
    pub authority_scope_id: String,
    pub issuer_identity: String,
}

const fn default_handshake_deadline_ms() -> u64 {
    5_000
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListenerConfig {
    pub address: SocketAddr,
    pub entry_deadline_ms: u64,
    /// Longest time a connection keeps one of the `max_handshake_units` for its TLS handshake, or
    /// for the body of a large entry frame. `entry_deadline_ms` covers the whole entry.
    #[serde(default = "default_handshake_deadline_ms")]
    pub handshake_deadline_ms: u64,
    pub max_connections: u32,
    pub max_handshake_units: u32,
    pub certificate_chain_file: PathBuf,
    pub private_key_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeConfig {
    pub world_id: String,
    pub channel_id: String,
    /// PREMCHAN: static eligibility of this Game Channel; existing configurations stay public.
    #[serde(default)]
    pub premium_only: bool,
    pub assignment_wait_ms: u64,
    /// Required explicit non-production first-slice actor bound. No fallback exists.
    pub preproduction_actor_capacity: u32,
    /// How many players may play on this Channel at once, up to
    /// [`crate::gameplay_transport::ChannelPlayerLimit::MAX`]. Twice
    /// `listener.max_connections` must cover it. Without the key the Channel keeps 256.
    #[serde(default)]
    pub max_players: Option<u32>,
    /// Creatures one task plans before it lets others run, 1 to
    /// [`crate::gameplay_transport::MonsterPlanning::MOST_BATCH`]. Without the key 16.
    #[serde(default)]
    pub monster_batch: Option<u32>,
    /// Tasks of this Channel that plan creatures at once, 1 to
    /// [`crate::gameplay_transport::MonsterPlanning::MOST_TASKS`]. Without the key half the cores.
    #[serde(default)]
    pub monster_tasks: Option<u32>,
}

/// Channels one process may run, the one in `[scope]` included.
pub const MAX_CHANNELS: usize = 8;

/// One further Channel (`[[channels]]`). What it does not name it shares with the first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurtherChannelConfig {
    pub channel_id: String,
    pub address: SocketAddr,
    /// The Channel has its own route, so its own revision.
    pub route_revision: String,
    pub preproduction_actor_capacity: u32,
    #[serde(default)]
    pub max_players: Option<u32>,
    #[serde(default)]
    pub premium_only: bool,
    /// Both files or neither; without them the Channel serves with the listener's identity.
    #[serde(default)]
    pub certificate_chain_file: Option<PathBuf>,
    #[serde(default)]
    pub private_key_file: Option<PathBuf>,
}

impl ScopeConfig {
    /// How the Channel plans its creatures; `None` for a value outside its bounds.
    pub fn monster_planning(&self) -> Option<crate::gameplay_transport::MonsterPlanning> {
        use crate::gameplay_transport::MonsterPlanning;
        let within = |value: Option<u32>, fallback: usize, most: usize| match value {
            Some(value) => usize::try_from(value)
                .ok()
                .filter(|value| (1..=most).contains(value)),
            None => Some(fallback),
        };
        let fallback = MonsterPlanning::default();
        Some(MonsterPlanning {
            batch: within(
                self.monster_batch,
                fallback.batch,
                MonsterPlanning::MOST_BATCH,
            )?,
            tasks: within(
                self.monster_tasks,
                fallback.tasks,
                MonsterPlanning::MOST_TASKS,
            )?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlConfig {
    pub socket_path: PathBuf,
}

/// D5 declared revisions plus the Runtime readiness source authority.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadinessConfig {
    pub source_authority: String,
    pub route_revision: String,
    pub runtime_observation_revision: String,
    pub ruleset_revision: String,
    pub content_revision: String,
    pub map_revision: String,
    pub world_policy_revision: String,
    /// ADMIT0: explicit registered IDs, fixed with this policy and ownership generation.
    pub required_gameplay_capabilities: Vec<u32>,
    pub offer_revision: String,
}

/// The one Platform producer (D1). The operation paths are compiled into the
/// binary and not configurable.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformConfig {
    pub source_authority: String,
    pub endpoint: SocketAddr,
    pub peer_name: String,
    pub trust_roots_file: PathBuf,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub descriptor_revision: u64,
    pub installed_at: i64,
    /// `oteryn-game-native-runtime-status-v1` §3. Absent: reporting is off
    /// (§15 rollback).
    pub runtime_status: Option<RuntimeStatusConfig>,
    #[serde(
        default,
        rename = "recovery_locator",
        deserialize_with = "optional_recovery_locator"
    )]
    recovery_locator_input: Option<RecoveryLocatorInput>,
    #[serde(skip)]
    pub recovery_locator: Option<RecoveryLocatorConfig>,
    /// Optional purpose-separated credentials for the existing Character intent read.
    pub bootstrap_intents: Option<BootstrapIntentsConfig>,
    /// Dedicated client identity shared by Store purchase and delivery. Omitting this disables Store.
    pub store: Option<StoreConfig>,
    pub prey_store_v2: Option<PreyStoreConfig>,
    /// `oteryn-game-list-characters-for-account-v1` §3. Absent: the
    /// projection publisher does not run. Endpoint, peer name and trust roots
    /// are those above.
    pub account_characters: Option<AccountCharactersConfig>,
    /// `OTERYN_GAME_CHARACTER_AUTHORITY_COMMANDS_V1` §3, §14. Absent (the default): the
    /// character command consumer does not run. Endpoint, peer name and trust roots are
    /// those above.
    pub character_commands: Option<CharacterCommandsConfig>,
    /// New G-3 surface only. Missing configuration and environment both leave it off.
    #[serde(default)]
    pub services_v2_enabled: bool,
    pub character_services: Option<AccountCharactersConfig>,
    /// Reconcile historical World transfer receipts through the v2 command consumer.
    #[serde(default)]
    pub world_transfer_receipts_enabled: bool,
    /// Execute fresh standard World transfers. Off until Platform sells them.
    #[serde(default)]
    pub world_transfer_enabled: bool,
    /// Publish successor recovery evidence and fence expired lost World moves.
    #[serde(default)]
    pub world_transfer_recovery_enabled: bool,
    /// Publish each World's vocation-at-creation policy. Off until Platform serves the route.
    #[serde(default)]
    pub world_creation_policy_enabled: bool,
    /// Dedicated Bazaar transport credentials. An omitted table is an
    /// unconfigured deployment dependency, not a feature-off decision.
    /// A configured producer defaults enabled; explicit false pauses new work.
    pub bazaar: Option<BazaarConfig>,
    /// `OTERYN_GAME_PUBLIC_PROJECTIONS_V1` §3. Absent, or `enabled = false`
    /// (the default): the public-projection publisher does not run. Endpoint,
    /// peer name and trust roots are those above.
    pub public_projections: Option<PublicProjectionsConfig>,
    /// Owner 2026-11-06: T94 runs by default; explicit enabled=false disables it.
    #[serde(default = "default_t94_section")]
    pub world_event_outcomes: Option<WorldEventOutcomesConfig>,
}

/// Purpose-separated T94 client. Paths identify deployment credentials, never embedded keys.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldEventOutcomesConfig {
    pub enabled: bool,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub source_authority: String,
    pub epoch_fence_file: PathBuf,
    pub defaults: crate::native_admission_source::world_event_outcomes::ProducerDefaults,
    pub resync_request_id: Option<String>,
}
impl Default for WorldEventOutcomesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            client_certificate_file: "/etc/oteryn/credentials/t94-client.crt".into(),
            client_key_file: "/etc/oteryn/credentials/t94-client.key".into(),
            source_authority: "oteryn:game:primary".into(),
            epoch_fence_file: "/var/lib/oteryn-fences/t94.epoch".into(),
            defaults: Default::default(),
            resync_request_id: None,
        }
    }
}
fn default_t94_section() -> Option<WorldEventOutcomesConfig> {
    Some(WorldEventOutcomesConfig::default())
}

/// The node host's own runtime-status identity (never the evidence one).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeStatusConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    /// Declared ownership-authority epoch until its Game storage exists (U-RS5).
    pub assignment_epoch: u64,
    /// GPO-11 event-instance observations are independently opt-in.
    #[serde(default)]
    pub event_instances_enabled: bool,
}

/// Dedicated credentials for the recovery locator publisher.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryLocatorConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecoveryLocatorInput {
    certificate: Option<PathBuf>,
    key: Option<PathBuf>,
    delivery: Option<RecoveryLocatorConfig>,
}

fn optional_recovery_locator<'de, D>(
    deserializer: D,
) -> Result<Option<RecoveryLocatorInput>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = toml::Value::deserialize(deserializer)?;
    let path = |field| value.get(field)?.as_str().map(PathBuf::from);
    Ok(Some(RecoveryLocatorInput {
        certificate: path("client_certificate_file"),
        key: path("client_key_file"),
        delivery: value.try_into().ok(),
    }))
}

impl PlatformConfig {
    /// Independently checkable references, even if delivery configuration failed.
    pub fn recovery_locator_credential_files(&self) -> (Option<&Path>, Option<&Path>) {
        self.recovery_locator_input
            .as_ref()
            .map_or((None, None), |input| {
                (
                    input.certificate.as_deref().filter(|path| absolute(path)),
                    input.key.as_deref().filter(|path| absolute(path)),
                )
            })
    }
}

fn log_locator_config_error(key: &'static str) {
    use crate::native_admission_source::recovery_locator::OPERATION;
    super::serve::event(&format!(
        "event={OPERATION} result=invalid_config field={key}"
    ));
}

/// The existing intent issuer channel, using its own deployment credential.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapIntentsConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreyStoreConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub capability: String,
    pub contract_version: u8,
    pub source_authority: String,
    pub world_id: String,
    /// Explicit selection installed by the Game and Platform operators.
    #[serde(default)]
    pub peer_selected: bool,
    #[serde(default)]
    pub sales_enabled: bool,
}

/// The Character Authority host's own projection identity (never the evidence
/// or runtime-status one) and the contract §5 epoch fence.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountCharactersConfig {
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub source_authority: String,
    /// Persisted high-water fence F, outside the Character store and its
    /// backups.
    pub epoch_fence_file: PathBuf,
}

/// The Character Authority host's own character-command identity (never the evidence,
/// runtime-status or projection one).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCommandsConfig {
    #[serde(default)]
    pub account_deletion: crate::durability::character_command::account_deletion::Config,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub source_authority: String,
}

/// Dedicated Bazaar mTLS identity. Character receipts retain their separately
/// configured Character command identity and source namespace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BazaarConfig {
    #[serde(default = "bazaar_enabled")]
    pub enabled: bool,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub source_authority: String,
}

const fn bazaar_enabled() -> bool {
    true
}

/// The Game host's own public-projection identity (never the evidence,
/// runtime-status, projection or command one) and its own epoch fence
/// `F_pub` (contract §5), never the `ListCharactersForAccount` fence.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicProjectionsConfig {
    #[serde(default)]
    pub character_skills_enabled: bool,
    #[serde(default)]
    pub character_achievements_enabled: bool,
    #[serde(default)]
    pub character_equipment_enabled: bool,
    #[serde(default)]
    pub character_outfit_enabled: bool,

    #[serde(default)]
    pub character_online_sessions_enabled: bool,
    #[serde(default)]
    pub world_daily_kills_enabled: bool,
    #[serde(default)]
    pub world_daily_enabled: bool,
    /// Off unless set: the section may be installed before Platform accepts.
    #[serde(default)]
    pub enabled: bool,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
    pub source_authority: String,
    /// Persisted high-water fence `F_pub`, outside the Game store and its
    /// backups.
    pub epoch_fence_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchConfig {
    pub authorization_file: PathBuf,
    /// Required only while the S2 store is uninitialized.
    pub s2_authorization_file: Option<PathBuf>,
}

/// MAP-CUTOVER-1a: the world bundle a World's Channel boots from, by its pins. Without it the
/// node serves the fixture entry room.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldBundleConfig {
    pub path: PathBuf,
    /// The pinned bundle digest, 64 lowercase hex digits.
    pub digest: String,
    pub project_format_version: String,
    pub world_schema_version: String,
    pub content_revision: String,
    /// A production World; refused until production Worlds are accepted.
    pub production: bool,
    pub start_x: u16,
    pub start_y: u16,
    /// Native floor, `-15..=0`.
    pub start_floor: i8,
}

impl WorldBundleConfig {
    /// The pinned digest's bytes; `None` unless it is 64 lowercase hex digits.
    pub fn digest_bytes(&self) -> Option<[u8; 32]> {
        let hex = self.digest.as_bytes();
        if hex.len() != 64 {
            return None;
        }
        let nibble = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        let mut digest = [0; 32];
        for (index, pair) in hex.as_chunks::<2>().0.iter().enumerate() {
            digest[index] = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        Some(digest)
    }
}

/// NODE-BOOT-DEADLINE-1: the semantic-pass deadline of the boot durability steps (S2 custody
/// read, initialization, claim and descriptor registration, Character authority open) on a
/// loaded host. Gameplay passes keep `DB_PASS_DEADLINE`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootConfig {
    pub pass_deadline_ms: u64,
}

/// The operator-selected activation record (PREMIUM-ACTIVATION-0 §1.2).
/// The snapshot source remains independently gated by its existing environment configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PremiumActivationConfig {
    pub activation_id: String,
    /// Switch-over instant in Unix microseconds; never inferred from startup time.
    pub switch_over_us: i64,
}

/// Node-local durable ANL journal custody. Rotation bounds disk usage per source.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuditCollectorConfig {
    pub enabled: bool,
    pub directory: PathBuf,
    pub batch_size: u16,
    pub interval_ms: u64,
    pub rotation_bytes: u64,
    /// Total files per source, including the active journal.
    pub rotation_count: u16,
}
impl Default for AuditCollectorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            directory: "/var/lib/oteryn/audit".into(),
            batch_size: 32,
            interval_ms: 1_000,
            rotation_bytes: 16 * 1024 * 1024,
            rotation_count: 4,
        }
    }
}

/// Private journal identity, separate from every other internal client.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalConfig {
    pub source_authority: String,
    pub client_certificate_file: PathBuf,
    pub client_key_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRelayConfig {
    pub keys_file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminConfig {
    #[serde(default)]
    pub outfit_correction_enabled: bool,
    pub socket_path: PathBuf,
    pub agent_uid: u32,
    #[serde(default)]
    pub raid_allowlist: Vec<String>,
    /// Run the authorized stages of admitted World maintenance jobs.
    #[serde(default)]
    pub maintenance_stages_enabled: bool,
    #[serde(default)]
    pub raid_schedule_enabled: bool,
    #[serde(default)]
    pub creature_spawn_allowlist: Vec<String>,
    pub(crate) value_changes: Option<super::admin_socket::adm_g10::Config>,
}

/// `oteryn-game-server serve --config <path>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConfig {
    #[serde(default)]
    pub game_journal_items_export_enabled: bool,
    pub journal: Option<JournalConfig>,
    pub chat_relay: Option<ChatRelayConfig>,
    #[serde(default)]
    pub audit_collector: AuditCollectorConfig,
    /// Explicit disposable node-boot fixture opt-in; never enabled by default.
    #[serde(default)]
    pub qualification_fixture: bool,
    /// Dedicated node-boot account allowed to request one forced taming draw.
    pub qualification_taming_account: Option<String>,
    /// Optional message shown once after login in this configured World (NOLOGOUT-RL-01).
    #[serde(default)]
    pub server_motd: String,
    /// Opt in to periodic reconciliation of retained Store delivery evidence.
    #[serde(default)]
    pub store_delivery_status_reconciliation: bool,
    /// Set before booting a stack restored from backup; reconciliation remains enabled.
    #[serde(default)]
    pub store_purchases: crate::gameplay_transport::StorePurchaseMode,
    #[serde(default)]
    pub gameplay_idle: crate::gameplay_transport::GameplayIdlePolicy,
    /// Absent by default: Premium is not activated, even with a snapshot source.
    pub premium_activation: Option<PremiumActivationConfig>,
    pub staff: Option<crate::durability::staff::StaffConfig>,
    pub listener: ListenerConfig,
    pub scope: ScopeConfig,
    /// Further Channels of the same World in this process; `scope` names the first one.
    #[serde(default)]
    pub channels: Vec<FurtherChannelConfig>,
    pub database: DatabaseConfig,
    pub character: CharacterFenceConfig,
    pub control: ControlConfig,
    pub admin: Option<AdminConfig>,
    /// Off unless a loopback scrape address is configured.
    pub metrics: Option<MetricsConfig>,
    /// Optional absolute path for the local ADM diagnostic file (1 MiB plus one backup).
    pub diagnostic_log_file: Option<std::path::PathBuf>,
    pub readiness: ReadinessConfig,
    pub platform: PlatformConfig,
    pub launch: LaunchConfig,
    pub world_bundle: Option<WorldBundleConfig>,
    /// Absent: the boot steps run under `DB_PASS_DEADLINE`.
    pub boot: Option<BootConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorConfig {
    /// Durable request and authorization files are created only here.
    pub state_directory: PathBuf,
    /// The node's service user; node-read files are handed to it.
    pub service_uid: u32,
}

/// `oteryn-game-ops --config <path>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpsConfig {
    pub operator: OperatorConfig,
    pub database: DatabaseConfig,
    pub character: CharacterFenceConfig,
    /// Required for offline commands. Must match the database deployment.
    pub offline_deployment: Option<String>,
    /// Local activation socket used by offline commands.
    pub offline_socket: Option<PathBuf>,
    /// Trusted node configuration files available to the offline worker.
    #[serde(default)]
    pub offline_node_configs: Vec<PathBuf>,
    /// `projection resync`: absent, the command refuses.
    pub projection: Option<ProjectionOpsConfig>,
    /// `public-projection resync`: absent, the command refuses.
    pub public_projection: Option<ProjectionOpsConfig>,
    /// `character restore-services`: absent, the command refuses, and so does
    /// `character restore` of a store that holds Store service decisions.
    pub store_services: Option<StoreServicesOpsConfig>,
}

/// Settling the Store services that Platform reopened after a restore. Its
/// database login is the node's runtime login: only that role may write a service
/// decision with its effect, never the operator login of `[database]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreServicesOpsConfig {
    pub database: DatabaseConfig,
}

/// The operator-only projection resync (`oteryn-game-list-characters-for-account-v1`
/// §5). Its database login is the one allowed to call
/// `game_character_account_projection_resync`, never the node's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionOpsConfig {
    pub epoch_fence_file: PathBuf,
    pub database: DatabaseConfig,
}

fn token(value: &str, maximum: usize, extra: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= maximum
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"._:-".contains(&byte) || extra.contains(&byte)
        })
}

fn absolute(path: &std::path::Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|component| !matches!(component, std::path::Component::ParentDir))
}

/// Whether both cannot be bound at once: an unspecified IP takes its port on every address.
fn overlap(one: SocketAddr, other: SocketAddr) -> bool {
    one.port() == other.port()
        && (one.ip() == other.ip() || one.ip().is_unspecified() || other.ip().is_unspecified())
}

fn v7_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(byte),
        })
        && bytes[14] == b'7'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
}

fn check_database(database: &DatabaseConfig) -> Result<(), ConfigError> {
    if database.port == 0 {
        return reject("database.port");
    }
    if !token(&database.tls_server_name, 253, b"") {
        return reject("database.tls_server_name");
    }
    if !token(&database.database, 63, b"") {
        return reject("database.database");
    }
    if !token(&database.username, 63, b"") {
        return reject("database.username");
    }
    if !absolute(&database.password_file) {
        return reject("database.password_file");
    }
    if !absolute(&database.root_ca_file) {
        return reject("database.root_ca_file");
    }
    if database.read_connections > crate::durability::MAX_READ_CONNECTIONS {
        return reject("database.read_connections");
    }
    let writes = database.write_connections;
    if !(1..=crate::durability::MAX_WRITE_CONNECTIONS).contains(&writes) {
        return reject("database.write_connections");
    }
    if writes > 1 && !database.slot_member_lock {
        return reject("database.slot_member_lock");
    }
    if database.runtime_threads > crate::durability::MAX_RUNTIME_THREADS {
        return reject("database.runtime_threads");
    }
    if !(1..=64).contains(&database.save_group_items) {
        return reject("database.save_group_items");
    }
    if database.save_group().is_none() {
        return reject("database.save_group_time_ms");
    }
    Ok(())
}

fn check_character(character: &CharacterFenceConfig) -> Result<(), ConfigError> {
    if !absolute(&character.fence_directory) {
        return reject("character.fence_directory");
    }
    if !token(&character.authority_scope_id, 128, b"") {
        return reject("character.authority_scope_id");
    }
    if !token(&character.issuer_identity, 128, b"") {
        return reject("character.issuer_identity");
    }
    Ok(())
}

/// An absolute file path outside the Character store's fence directory.
fn outside(path: &std::path::Path, character: &CharacterFenceConfig) -> bool {
    absolute(path) && path.file_name().is_some() && !path.starts_with(&character.fence_directory)
}

fn parse<T: serde::de::DeserializeOwned>(document: &[u8]) -> Result<T, ConfigError> {
    if document.len() > MAX_CONFIG_BYTES {
        return reject("<document>");
    }
    let text = std::str::from_utf8(document).map_err(|_| ConfigError { key: "<document>" })?;
    // Duplicate keys, unknown keys and missing values are all parse errors.
    toml::from_str(text).map_err(|error: toml::de::Error| ConfigError {
        key: if error.to_string().contains("store_purchases") {
            "store_purchases (expected enabled or disabled_restored_backup)"
        } else {
            "<document>"
        },
    })
}

/// ADMIT0: a node document whose `[readiness]` omits the explicit capability declaration
/// (an older template) fails closed naming that key, not the whole document. There is no
/// default; the operator declares the set, possibly `[]`.
fn missing_required_capabilities(document: &[u8]) -> Option<ConfigError> {
    if document.len() > MAX_CONFIG_BYTES {
        return None;
    }
    let table: toml::Table = toml::from_str(std::str::from_utf8(document).ok()?).ok()?;
    let readiness = table.get("readiness")?.as_table()?;
    (!readiness.contains_key("required_gameplay_capabilities")).then_some(ConfigError {
        key: "readiness.required_gameplay_capabilities",
    })
}

impl NodeConfig {
    /// Parse and validate one node configuration document.
    pub fn parse(document: &[u8]) -> Result<Self, ConfigError> {
        let flag = std::env::var_os("OTERYN_CHARACTER_COMMANDS_V2_ENABLED");
        let flag = flag
            .as_deref()
            .map(|v| {
                v.to_str().ok_or(ConfigError {
                    key: "OTERYN_CHARACTER_COMMANDS_V2_ENABLED",
                })
            })
            .transpose()?;
        Self::parse_with_services_flag(document, flag)
    }
    fn parse_with_services_flag(document: &[u8], flag: Option<&str>) -> Result<Self, ConfigError> {
        let mut config: Self = parse(document)
            .map_err(|error| missing_required_capabilities(document).unwrap_or(error))?;
        if let Some(flag) = flag {
            config.platform.services_v2_enabled = match flag {
                "true" => true,
                "false" => false,
                _ => return reject("OTERYN_CHARACTER_COMMANDS_V2_ENABLED"),
            };
        }
        if config.platform.services_v2_enabled && config.platform.character_commands.is_none() {
            return reject("platform.character_commands");
        }
        if config.platform.services_v2_enabled
            && (config.platform.character_services.is_none()
                || config.platform.account_characters.is_none())
        {
            return reject("platform.character_services");
        }
        if config.platform.world_transfer_receipts_enabled && !config.platform.services_v2_enabled {
            return reject("platform.world_transfer_receipts_enabled");
        }
        if config.platform.world_transfer_enabled
            && !config.platform.world_transfer_receipts_enabled
        {
            return reject("platform.world_transfer_enabled");
        }
        if config.platform.world_transfer_recovery_enabled
            && !config.platform.world_transfer_receipts_enabled
        {
            return reject("platform.world_transfer_recovery_enabled");
        }
        if config.platform.world_creation_policy_enabled
            && config.platform.character_commands.is_none()
        {
            return reject("platform.world_creation_policy_enabled");
        }
        config.validate()?;
        if let Some(input) = &config.platform.recovery_locator_input {
            match &input.delivery {
                Some(locator) => match config.check_recovery_locator(locator) {
                    Ok(()) => config.platform.recovery_locator = Some(locator.clone()),
                    Err(error) => log_locator_config_error(error.key),
                },
                None => log_locator_config_error("platform.recovery_locator"),
            }
        }
        Ok(config)
    }

    /// The semantic-pass deadline of the boot durability steps: `boot.pass_deadline_ms`, or
    /// `DB_PASS_DEADLINE` without `[boot]`.
    #[must_use]
    pub fn boot_pass_deadline(&self) -> std::time::Duration {
        self.boot
            .as_ref()
            .map_or(crate::durability::DB_PASS_DEADLINE, |boot| {
                std::time::Duration::from_millis(boot.pass_deadline_ms)
            })
    }

    /// This configuration as the further Channel `channel` runs under it.
    #[must_use]
    pub fn for_channel(&self, channel: &FurtherChannelConfig) -> Self {
        let mut config = self.clone();
        config.channels.clear();
        config.scope.channel_id.clone_from(&channel.channel_id);
        config.scope.premium_only = channel.premium_only;
        config.scope.max_players = channel.max_players;
        config.scope.preproduction_actor_capacity = channel.preproduction_actor_capacity;
        config.listener.address = channel.address;
        if let (Some(chain), Some(key)) =
            (&channel.certificate_chain_file, &channel.private_key_file)
        {
            config.listener.certificate_chain_file.clone_from(chain);
            config.listener.private_key_file.clone_from(key);
        }
        config
            .readiness
            .route_revision
            .clone_from(&channel.route_revision);
        config
    }

    fn check_channels(&self) -> Result<(), ConfigError> {
        if self.channels.len() >= MAX_CHANNELS {
            return reject("channels");
        }
        let mut ids = vec![self.scope.channel_id.to_ascii_lowercase()];
        let mut addresses = vec![self.listener.address];
        addresses.extend(self.metrics.iter().map(|metrics| metrics.address));
        let mut routes = vec![self.readiness.route_revision.as_str()];
        for channel in &self.channels {
            let id = channel.channel_id.to_ascii_lowercase();
            if !v7_uuid(&channel.channel_id) || ids.contains(&id) {
                return reject("channels.channel_id");
            }
            if channel.address.port() == 0
                || addresses
                    .iter()
                    .any(|taken| overlap(*taken, channel.address))
            {
                return reject("channels.address");
            }
            if !token(&channel.route_revision, 128, b"")
                || routes.contains(&channel.route_revision.as_str())
            {
                return reject("channels.route_revision");
            }
            if channel.preproduction_actor_capacity != PREPRODUCTION_FIRST_SLICE_ACTOR_CAPACITY {
                return reject("channels.preproduction_actor_capacity");
            }
            if channel
                .max_players
                .is_some_and(|players| !players_fit(players, self.listener.max_connections))
            {
                return reject("channels.max_players");
            }
            match (&channel.certificate_chain_file, &channel.private_key_file) {
                (None, None) => {}
                (Some(chain), Some(key)) if absolute(chain) && absolute(key) && chain != key => {}
                _ => return reject("channels.certificate_chain_file"),
            }
            ids.push(id);
            addresses.push(channel.address);
            routes.push(&channel.route_revision);
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self
            .chat_relay
            .as_ref()
            .is_some_and(|relay| !outside(&relay.keys_file, &self.character))
        {
            return reject("chat_relay.keys_file");
        }
        if self
            .diagnostic_log_file
            .as_ref()
            .is_some_and(|path| !absolute(path) || path.file_name().is_none())
        {
            return reject("diagnostic_log_file");
        }
        if self.game_journal_items_export_enabled {
            let Some(journal) = &self.journal else {
                return reject("journal");
            };
            if journal.source_authority.is_empty()
                || journal.source_authority.len() > 128
                || !journal
                    .source_authority
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
                || !absolute(&journal.client_certificate_file)
                || !absolute(&journal.client_key_file)
                || journal.client_certificate_file == journal.client_key_file
            {
                return reject("journal");
            }
        }
        #[cfg(feature = "qualification-clock")]
        if std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_some()
            && !self.qualification_fixture
        {
            return reject("qualification_fixture");
        }
        let audit = &self.audit_collector;
        if audit.directory == std::path::Path::new("/")
            || !outside(&audit.directory, &self.character)
        {
            return reject("audit_collector.directory");
        }
        if !(1..=64).contains(&audit.batch_size) {
            return reject("audit_collector.batch_size");
        }
        if !(10..=60_000).contains(&audit.interval_ms) {
            return reject("audit_collector.interval_ms");
        }
        // The largest inherited binary envelope is 256 KiB, before base64 and metadata.
        if !(512 * 1024..=1024 * 1024 * 1024).contains(&audit.rotation_bytes) {
            return reject("audit_collector.rotation_bytes");
        }
        if !(1..=32).contains(&audit.rotation_count) {
            return reject("audit_collector.rotation_count");
        }

        if let Some(activation) = &self.premium_activation {
            if activation.activation_id.trim().is_empty() {
                return reject("premium_activation.activation_id");
            }
            if activation.switch_over_us < 0 {
                return reject("premium_activation.switch_over_us");
            }
        }
        if self.qualification_fixture
            // The disposable node-boot store, and the second (Open PvP) World's store.
            && (!matches!(
                self.database.database.as_str(),
                "oteryn_node_boot" | "oteryn_node_boot_pvp"
            )
                || self.readiness.source_authority != "oteryn:runtime:node-boot")
        {
            return reject("qualification_fixture");
        }
        if self
            .qualification_taming_account
            .as_ref()
            .is_some_and(|account| {
                !self.qualification_fixture || super::uuid_bytes(account).is_none()
            })
        {
            return reject("qualification_taming_account");
        }
        if self.server_motd.len() > oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES {
            return reject("server_motd");
        }
        if self.gameplay_idle.warning_after_ms == 0
            || self.gameplay_idle.warning_after_ms >= self.gameplay_idle.removal_after_ms
        {
            return reject("gameplay_idle");
        }
        let listener = &self.listener;
        if !(1..=MAX_ENTRY_DEADLINE_MS).contains(&listener.entry_deadline_ms) {
            return reject("listener.entry_deadline_ms");
        }
        if !(1..=MAX_ENTRY_DEADLINE_MS).contains(&listener.handshake_deadline_ms) {
            return reject("listener.handshake_deadline_ms");
        }
        if !(1..=MAX_CONNECTIONS).contains(&listener.max_connections) {
            return reject("listener.max_connections");
        }
        if !(1..=MAX_HANDSHAKE_UNITS).contains(&listener.max_handshake_units) {
            return reject("listener.max_handshake_units");
        }
        if !absolute(&listener.certificate_chain_file) {
            return reject("listener.certificate_chain_file");
        }
        if !absolute(&listener.private_key_file) {
            return reject("listener.private_key_file");
        }
        if !v7_uuid(&self.scope.world_id) {
            return reject("scope.world_id");
        }
        if !v7_uuid(&self.scope.channel_id) {
            return reject("scope.channel_id");
        }
        if !(1..=MAX_ASSIGNMENT_WAIT_MS).contains(&self.scope.assignment_wait_ms) {
            return reject("scope.assignment_wait_ms");
        }
        if self.scope.preproduction_actor_capacity != PREPRODUCTION_FIRST_SLICE_ACTOR_CAPACITY {
            return reject("scope.preproduction_actor_capacity");
        }
        if let Some(players) = self.scope.max_players
            && !players_fit(players, listener.max_connections)
        {
            return reject("scope.max_players");
        }
        if self.scope.monster_planning().is_none() {
            return reject("scope.monster_planning");
        }
        check_database(&self.database)?;
        check_character(&self.character)?;
        if !absolute(&self.control.socket_path) {
            return reject("control.socket_path");
        }
        if let Some(admin) = &self.admin
            && (!absolute(&admin.socket_path)
                || admin.socket_path == self.control.socket_path
                || admin.agent_uid == 0)
        {
            return reject("admin");
        }
        if self
            .metrics
            .as_ref()
            .is_some_and(|metrics| !metrics.address.ip().is_loopback())
        {
            return reject("metrics.address");
        }
        self.check_channels()?;
        let readiness = &self.readiness;
        crate::gameplay_transport::world_required_capabilities::validate_declared(
            &readiness.required_gameplay_capabilities,
        )
        .map_err(|_| ConfigError {
            key: "readiness.required_gameplay_capabilities",
        })?;
        if !token(&readiness.source_authority, 128, b"/") {
            return reject("readiness.source_authority");
        }
        for (key, value) in [
            ("readiness.route_revision", &readiness.route_revision),
            (
                "readiness.runtime_observation_revision",
                &readiness.runtime_observation_revision,
            ),
            ("readiness.ruleset_revision", &readiness.ruleset_revision),
            ("readiness.content_revision", &readiness.content_revision),
            ("readiness.map_revision", &readiness.map_revision),
            (
                "readiness.world_policy_revision",
                &readiness.world_policy_revision,
            ),
            ("readiness.offer_revision", &readiness.offer_revision),
        ] {
            if !token(value, 128, b"") {
                return reject(key);
            }
        }
        let platform = &self.platform;
        if !token(&platform.source_authority, 128, b"/") {
            return reject("platform.source_authority");
        }
        // The Runtime readiness namespace is never a Platform source authority.
        if platform.source_authority == readiness.source_authority
            || platform.source_authority == crate::character_bootstrap_intent::ISSUER_AUTHORITY
            || readiness.source_authority == crate::character_bootstrap_intent::ISSUER_AUTHORITY
        {
            return reject("readiness.source_authority");
        }
        if platform.endpoint.port() == 0 {
            return reject("platform.endpoint");
        }
        if !token(&platform.peer_name, 128, b"") {
            return reject("platform.peer_name");
        }
        for (key, path) in [
            ("platform.trust_roots_file", &platform.trust_roots_file),
            (
                "platform.client_certificate_file",
                &platform.client_certificate_file,
            ),
            ("platform.client_key_file", &platform.client_key_file),
        ] {
            if !absolute(path) {
                return reject(key);
            }
        }
        if let Some(store) = &platform.store {
            if self
                .world_bundle
                .as_ref()
                .is_some_and(|bundle| bundle.production)
            {
                return reject("platform.store");
            }
            for (key, path) in [
                (
                    "platform.store.client_certificate_file",
                    &store.client_certificate_file,
                ),
                ("platform.store.client_key_file", &store.client_key_file),
            ] {
                if !absolute(path) {
                    return reject(key);
                }
            }
        }
        if let Some(prey) = &platform.prey_store_v2 {
            let (_, capability, revision) =
                crate::native_admission_source::store::prey_v2::CAPABILITY;
            if prey.capability != capability
                || prey.contract_version != revision
                || prey.source_authority != platform.source_authority
                || prey.world_id != self.scope.world_id
                || !absolute(&prey.client_certificate_file)
                || !absolute(&prey.client_key_file)
                || (prey.sales_enabled && !prey.peer_selected)
            {
                return reject("platform.prey_store_v2");
            }
        }
        if let Some(intents) = &platform.bootstrap_intents {
            for (key, path) in [
                (
                    "platform.bootstrap_intents.client_certificate_file",
                    &intents.client_certificate_file,
                ),
                (
                    "platform.bootstrap_intents.client_key_file",
                    &intents.client_key_file,
                ),
            ] {
                if !absolute(path)
                    || path == &platform.client_certificate_file
                    || path == &platform.client_key_file
                {
                    return reject(key);
                }
            }
        }
        if let Some(status) = &platform.runtime_status {
            for (key, path) in [
                (
                    "platform.runtime_status.client_certificate_file",
                    &status.client_certificate_file,
                ),
                (
                    "platform.runtime_status.client_key_file",
                    &status.client_key_file,
                ),
            ] {
                if !absolute(path)
                    || path == &platform.client_certificate_file
                    || path == &platform.client_key_file
                {
                    return reject(key);
                }
            }
            if status.assignment_epoch == 0 {
                return reject("platform.runtime_status.assignment_epoch");
            }
        }
        if let Some(projection) = &platform.account_characters {
            let status = platform.runtime_status.as_ref();
            for (key, path) in [
                (
                    "platform.account_characters.client_certificate_file",
                    &projection.client_certificate_file,
                ),
                (
                    "platform.account_characters.client_key_file",
                    &projection.client_key_file,
                ),
            ] {
                if !absolute(path)
                    || path == &platform.client_certificate_file
                    || path == &platform.client_key_file
                    || status.is_some_and(|status| {
                        path == &status.client_certificate_file || path == &status.client_key_file
                    })
                {
                    return reject(key);
                }
            }
            let authority = projection.source_authority.as_str();
            if !token(authority, 128, b"/")
                || authority == platform.source_authority
                || authority == readiness.source_authority
                || authority == crate::character_bootstrap_intent::ISSUER_AUTHORITY
                || authority == crate::native_admission_source::account_characters::PURPOSE
            {
                return reject("platform.account_characters.source_authority");
            }
            if !outside(&projection.epoch_fence_file, &self.character) {
                return reject("platform.account_characters.epoch_fence_file");
            }
        }
        if let Some(services) = &platform.character_services {
            let Some(accounts) = &platform.account_characters else {
                return reject("platform.character_services.epoch_fence_file");
            };
            if services.epoch_fence_file != accounts.epoch_fence_file {
                return reject("platform.character_services.epoch_fence_file");
            }
            let mut taken = vec![
                &platform.client_certificate_file,
                &platform.client_key_file,
                &self.listener.certificate_chain_file,
                &self.listener.private_key_file,
            ];
            for channel in &self.channels {
                taken.extend(
                    channel
                        .certificate_chain_file
                        .iter()
                        .chain(&channel.private_key_file),
                );
            }
            let mut authorities = vec![
                platform.source_authority.as_str(),
                readiness.source_authority.as_str(),
            ];
            if let Some(v) = &platform.bootstrap_intents {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
            }
            if let Some(v) = &platform.runtime_status {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
            }
            taken.extend([&accounts.client_certificate_file, &accounts.client_key_file]);
            authorities.push(accounts.source_authority.as_str());
            if let Some(v) = &platform.character_commands {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
                authorities.push(v.source_authority.as_str());
            }
            if let Some(v) = &platform.bazaar {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
                authorities.push(v.source_authority.as_str());
            }
            if let Some(v) = &platform.public_projections {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
                authorities.push(v.source_authority.as_str());
            }
            if let Some(v) = &platform.world_event_outcomes {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
                authorities.push(v.source_authority.as_str());
            }
            if let Some(v) = &self.journal {
                taken.extend([&v.client_certificate_file, &v.client_key_file]);
                authorities.push(v.source_authority.as_str());
            }
            if !absolute(&services.client_certificate_file)
                || !absolute(&services.client_key_file)
                || services.client_certificate_file == services.client_key_file
                || taken.contains(&&services.client_certificate_file)
                || taken.contains(&&services.client_key_file)
            {
                return reject("platform.character_services.client_certificate_file");
            }
            if !token(&services.source_authority, 128, b"/")
                || authorities.contains(&services.source_authority.as_str())
                || services.source_authority
                    == crate::native_admission_source::character_services_projection::PURPOSE
            {
                return reject("platform.character_services.source_authority");
            }
        }
        if let Some(commands) = &platform.character_commands {
            if !outside(&commands.account_deletion.epoch_fence_file, &self.character)
                || platform.account_characters.as_ref().is_some_and(|p| {
                    p.epoch_fence_file == commands.account_deletion.epoch_fence_file
                })
                || platform.public_projections.as_ref().is_some_and(|p| {
                    p.epoch_fence_file == commands.account_deletion.epoch_fence_file
                })
                || platform.world_event_outcomes.as_ref().is_some_and(|p| {
                    p.epoch_fence_file == commands.account_deletion.epoch_fence_file
                })
            {
                return reject("platform.character_commands.account_deletion.epoch_fence_file");
            }
            let status = platform.runtime_status.as_ref();
            let projection = platform.account_characters.as_ref();
            for (key, path) in [
                (
                    "platform.character_commands.client_certificate_file",
                    &commands.client_certificate_file,
                ),
                (
                    "platform.character_commands.client_key_file",
                    &commands.client_key_file,
                ),
            ] {
                if !absolute(path)
                    || path == &platform.client_certificate_file
                    || path == &platform.client_key_file
                    || status.is_some_and(|status| {
                        path == &status.client_certificate_file || path == &status.client_key_file
                    })
                    || projection.is_some_and(|projection| {
                        path == &projection.client_certificate_file
                            || path == &projection.client_key_file
                    })
                {
                    return reject(key);
                }
            }
            // The Character Authority's identity; the projection may share it.
            let authority = commands.source_authority.as_str();
            if !token(authority, 128, b"/")
                || authority == platform.source_authority
                || authority == readiness.source_authority
                || authority == crate::character_bootstrap_intent::ISSUER_AUTHORITY
                || authority == crate::native_admission_source::character_commands::PURPOSE
                || authority == crate::native_admission_source::account_characters::PURPOSE
            {
                return reject("platform.character_commands.source_authority");
            }
        }
        if let Some(bazaar) = &platform.bazaar {
            if platform.character_commands.is_none() {
                return reject("platform.bazaar.character_receipt_identity");
            }
            let mut taken = vec![&platform.client_certificate_file, &platform.client_key_file];
            if let Some(status) = &platform.runtime_status {
                taken.extend([&status.client_certificate_file, &status.client_key_file]);
            }
            if let Some(projection) = &platform.account_characters {
                taken.extend([
                    &projection.client_certificate_file,
                    &projection.client_key_file,
                ]);
            }
            if let Some(commands) = &platform.character_commands {
                taken.extend([&commands.client_certificate_file, &commands.client_key_file]);
            }
            if let Some(public) = &platform.public_projections {
                taken.extend([&public.client_certificate_file, &public.client_key_file]);
            }
            if let Some(league) = &platform.world_event_outcomes {
                taken.extend([&league.client_certificate_file, &league.client_key_file]);
            }
            if !absolute(&bazaar.client_certificate_file)
                || !absolute(&bazaar.client_key_file)
                || bazaar.client_certificate_file == bazaar.client_key_file
                || taken.contains(&&bazaar.client_certificate_file)
                || taken.contains(&&bazaar.client_key_file)
            {
                return reject("platform.bazaar.client_certificate_file");
            }
            if !token(&bazaar.source_authority, 128, b"/")
                || bazaar.source_authority == platform.source_authority
                || bazaar.source_authority == readiness.source_authority
                || bazaar.source_authority
                    == crate::native_admission_source::bazaar::transport::PURPOSE
            {
                return reject("platform.bazaar.source_authority");
            }
        }
        if let Some(public) = &platform.public_projections {
            check_public_projections(platform, public, &self.character, readiness)?;
        }
        if let Some(league) = &platform.world_event_outcomes {
            check_public_projections(
                platform,
                &PublicProjectionsConfig {
                    enabled: league.enabled,
                    character_skills_enabled: false,
                    character_achievements_enabled: false,
                    character_equipment_enabled: false,
                    character_outfit_enabled: false,
                    character_online_sessions_enabled: false,
                    world_daily_kills_enabled: false,
                    world_daily_enabled: false,
                    client_certificate_file: league.client_certificate_file.clone(),
                    client_key_file: league.client_key_file.clone(),
                    source_authority: league.source_authority.clone(),
                    epoch_fence_file: league.epoch_fence_file.clone(),
                },
                &self.character,
                readiness,
            )
            .map_err(|_| ConfigError {
                key: "platform.world_event_outcomes",
            })?;
            if league.source_authority
                == crate::native_admission_source::world_event_outcomes::publisher::PURPOSE
                || platform.public_projections.as_ref().is_some_and(|public| {
                    public.client_certificate_file == league.client_certificate_file
                        || public.client_key_file == league.client_key_file
                        || public.epoch_fence_file == league.epoch_fence_file
                })
            {
                return reject("platform.world_event_outcomes");
            }
        }
        if platform.descriptor_revision == 0 {
            return reject("platform.descriptor_revision");
        }
        if platform.installed_at < 0 {
            return reject("platform.installed_at");
        }
        if !absolute(&self.launch.authorization_file) {
            return reject("launch.authorization_file");
        }
        if self
            .launch
            .s2_authorization_file
            .as_deref()
            .is_some_and(|path| !absolute(path))
        {
            return reject("launch.s2_authorization_file");
        }
        if let Some(bundle) = &self.world_bundle {
            check_world_bundle(bundle)?;
        }
        if self.boot.as_ref().is_some_and(|boot| {
            !(MIN_BOOT_PASS_DEADLINE_MS..=MAX_BOOT_PASS_DEADLINE_MS)
                .contains(&boot.pass_deadline_ms)
        }) {
            return reject("boot.pass_deadline_ms");
        }
        Ok(())
    }
}

fn check_world_bundle(bundle: &WorldBundleConfig) -> Result<(), ConfigError> {
    if !absolute(&bundle.path) {
        return reject("world_bundle.path");
    }
    if bundle.digest_bytes().is_none() {
        return reject("world_bundle.digest");
    }
    for (key, value) in [
        (
            "world_bundle.project_format_version",
            &bundle.project_format_version,
        ),
        (
            "world_bundle.world_schema_version",
            &bundle.world_schema_version,
        ),
        ("world_bundle.content_revision", &bundle.content_revision),
    ] {
        if !token(value, 128, b"/") {
            return reject(key);
        }
    }
    if bundle.production {
        return reject("world_bundle.production");
    }
    if !(-15..=15).contains(&bundle.start_floor) {
        return reject("world_bundle.start_floor");
    }
    Ok(())
}

impl NodeConfig {
    fn check_recovery_locator(&self, locator: &RecoveryLocatorConfig) -> Result<(), ConfigError> {
        let platform = &self.platform;
        let max_epoch = crate::native_admission_source::recovery_locator::MAX_COUNTER as u64;
        if !platform
            .runtime_status
            .as_ref()
            .is_some_and(|status| (1..=max_epoch).contains(&status.assignment_epoch))
        {
            return reject("platform.runtime_status.assignment_epoch");
        }
        let mut taken = vec![
            &platform.client_certificate_file,
            &platform.client_key_file,
            &self.listener.certificate_chain_file,
            &self.listener.private_key_file,
        ];
        if let Some(v) = &platform.bootstrap_intents {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = &platform.runtime_status {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = &platform.store {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = &platform.account_characters {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = platform
            .character_services
            .as_ref()
            .filter(|_| platform.services_v2_enabled)
        {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = &platform.character_commands {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = &platform.bazaar {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = platform.public_projections.as_ref().filter(|v| v.enabled) {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = platform.world_event_outcomes.as_ref().filter(|v| v.enabled) {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        if let Some(v) = self
            .journal
            .as_ref()
            .filter(|_| self.game_journal_items_export_enabled)
        {
            taken.extend([&v.client_certificate_file, &v.client_key_file]);
        }
        for (key, path) in [
            (
                "platform.recovery_locator.client_certificate_file",
                &locator.client_certificate_file,
            ),
            (
                "platform.recovery_locator.client_key_file",
                &locator.client_key_file,
            ),
        ] {
            if !absolute(path)
                || taken.contains(&path)
                || locator.client_certificate_file == locator.client_key_file
            {
                return reject(key);
            }
        }
        Ok(())
    }
}

/// `[platform.public_projections]`: its own key pair, distinct from every
/// other Platform identity on the host; an authority that is never a
/// compiled purpose namespace or the evidence, readiness or intent one; and
/// its own fence, never the account projection's.
fn check_public_projections(
    platform: &PlatformConfig,
    public: &PublicProjectionsConfig,
    character: &CharacterFenceConfig,
    readiness: &ReadinessConfig,
) -> Result<(), ConfigError> {
    let mut taken = vec![&platform.client_certificate_file, &platform.client_key_file];
    if let Some(intents) = &platform.bootstrap_intents {
        taken.extend([&intents.client_certificate_file, &intents.client_key_file]);
    }
    if let Some(status) = &platform.runtime_status {
        taken.extend([&status.client_certificate_file, &status.client_key_file]);
    }
    if let Some(projection) = &platform.account_characters {
        taken.extend([
            &projection.client_certificate_file,
            &projection.client_key_file,
        ]);
    }
    if let Some(commands) = &platform.character_commands {
        taken.extend([&commands.client_certificate_file, &commands.client_key_file]);
    }
    if let Some(bazaar) = &platform.bazaar {
        taken.extend([&bazaar.client_certificate_file, &bazaar.client_key_file]);
    }
    for (key, path) in [
        (
            "platform.public_projections.client_certificate_file",
            &public.client_certificate_file,
        ),
        (
            "platform.public_projections.client_key_file",
            &public.client_key_file,
        ),
    ] {
        if !absolute(path) || taken.contains(&path) {
            return reject(key);
        }
    }
    if public.client_certificate_file == public.client_key_file {
        return reject("platform.public_projections.client_key_file");
    }
    let authority = public.source_authority.as_str();
    if !token(authority, 128, b"/")
        || authority == platform.source_authority
        || authority == readiness.source_authority
        || authority == crate::character_bootstrap_intent::ISSUER_AUTHORITY
        || authority == crate::native_admission_source::account_characters::PURPOSE
        || authority == crate::native_admission_source::character_commands::PURPOSE
        || authority == crate::native_admission_source::public_projections::PURPOSE
    {
        return reject("platform.public_projections.source_authority");
    }
    if !outside(&public.epoch_fence_file, character)
        || platform
            .account_characters
            .as_ref()
            .is_some_and(|projection| projection.epoch_fence_file == public.epoch_fence_file)
    {
        return reject("platform.public_projections.epoch_fence_file");
    }
    Ok(())
}

impl OpsConfig {
    /// Parse and validate one operator configuration document.
    pub fn parse(document: &[u8]) -> Result<Self, ConfigError> {
        let config: Self = parse(document)?;
        if !absolute(&config.operator.state_directory) {
            return reject("operator.state_directory");
        }
        // The operator identity is root and never the service user (D2).
        if config.operator.service_uid == 0 && super::qualification_operator_uid() != Some(0) {
            return reject("operator.service_uid");
        }
        check_database(&config.database)?;
        check_character(&config.character)?;
        if config
            .offline_socket
            .as_deref()
            .is_some_and(|path| !absolute(path))
        {
            return reject("offline_socket");
        }
        if config
            .offline_node_configs
            .iter()
            .any(|path| !absolute(path))
        {
            return reject("offline_node_configs");
        }
        if let Some(projection) = &config.projection {
            if !outside(&projection.epoch_fence_file, &config.character) {
                return reject("projection.epoch_fence_file");
            }
            check_database(&projection.database).map_err(|_| ConfigError {
                key: "projection.database",
            })?;
        }
        if let Some(public) = &config.public_projection {
            if !outside(&public.epoch_fence_file, &config.character)
                || config.projection.as_ref().is_some_and(|projection| {
                    projection.epoch_fence_file == public.epoch_fence_file
                })
            {
                return reject("public_projection.epoch_fence_file");
            }
            check_database(&public.database).map_err(|_| ConfigError {
                key: "public_projection.database",
            })?;
        }
        if let Some(services) = &config.store_services {
            check_database(&services.database).map_err(|_| ConfigError {
                key: "store_services.database",
            })?;
        }
        Ok(config)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    pub(crate) const NODE: &str = r#"
[listener]
address = "127.0.0.1:7171"
entry_deadline_ms = 20000
max_connections = 256
max_handshake_units = 64
certificate_chain_file = "/etc/oteryn/node/gameplay.crt"
private_key_file = "/etc/oteryn/node/gameplay.key"

[scope]
world_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0002"
channel_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0003"
assignment_wait_ms = 600000
preproduction_actor_capacity = 131072

[database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "node_login"
password_file = "/etc/oteryn/node/pg-password"
root_ca_file = "/etc/oteryn/node/db-ca.pem"
holder_slot = 0

[character]
fence_directory = "/var/lib/oteryn/character-fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"

[control]
socket_path = "/run/oteryn-node/control.sock"

[readiness]
source_authority = "oteryn:runtime:world-1:channel-1"
route_revision = "route-1"
runtime_observation_revision = "observation-1"
ruleset_revision = "ruleset-1"
content_revision = "content-1"
map_revision = "map-1"
world_policy_revision = "policy-1"
required_gameplay_capabilities = []
offer_revision = "offer-1"

[platform]
source_authority = "urn:oteryn:platform:game-auth"
endpoint = "10.0.0.5:8443"
peer_name = "game-auth.internal"
trust_roots_file = "/etc/oteryn/node/platform-roots.pem"
client_certificate_file = "/etc/oteryn/node/platform-client.crt"
client_key_file = "/etc/oteryn/node/platform-client.key"
descriptor_revision = 1
installed_at = 1790000000

[launch]
authorization_file = "/var/lib/oteryn-ops/launch-node-a.json"
s2_authorization_file = "/var/lib/oteryn-ops/s2-fresh-store.json"
"#;

    #[test]
    fn read_connections_default_can_be_switched_off_and_are_bounded() {
        let parse = |line: &str| {
            let node = NODE.replace("holder_slot = 0", &format!("holder_slot = 0\n{line}"));
            NodeConfig::parse(node.as_bytes()).map(|config| config.database.read_connections)
        };
        assert_eq!(parse(""), Ok(6));
        assert_eq!(parse("read_connections = 0"), Ok(0));
        assert_eq!(parse("read_connections = 32"), Ok(32));
        assert_eq!(
            parse("read_connections = 33"),
            Err(ConfigError {
                key: "database.read_connections"
            })
        );
        assert!(parse("read_connections = -1").is_err());
    }

    /// No setting means on, and only a boolean turns it off.
    #[test]
    fn the_background_save_is_on_unless_it_is_turned_off() {
        let parse = |line: &str| {
            let node = NODE.replace("holder_slot = 0", &format!("holder_slot = 0\n{line}"));
            NodeConfig::parse(node.as_bytes()).map(|config| config.database.background_save)
        };
        assert_eq!(parse(""), Ok(true));
        assert_eq!(parse("background_save = true"), Ok(true));
        assert_eq!(parse("background_save = false"), Ok(false));
        for value in ["0", "\"off\"", "\"\""] {
            assert!(parse(&format!("background_save = {value}")).is_err());
        }
    }

    /// Nothing is deleted without the setting.
    #[test]
    fn the_item_audit_cleanup_is_off_unless_it_is_turned_on() {
        let parse = |line: &str| {
            let node = NODE.replace("holder_slot = 0", &format!("holder_slot = 0\n{line}"));
            NodeConfig::parse(node.as_bytes()).map(|config| config.database.item_audit_cleanup)
        };
        assert_eq!(parse(""), Ok(false));
        assert_eq!(parse("item_audit_cleanup = true"), Ok(true));
        assert_eq!(parse("item_audit_cleanup = false"), Ok(false));
        assert!(parse("item_audit_cleanup = 1").is_err());
    }

    #[test]
    fn the_size_of_a_background_save_is_bounded() {
        let parse = |lines: &str| {
            let node = NODE.replace("holder_slot = 0", &format!("holder_slot = 0\n{lines}"));
            NodeConfig::parse(node.as_bytes()).map(|config| config.database.save_group())
        };
        let refused = |lines: &str| parse(lines).err().map(|error| error.key);
        assert_eq!(parse(""), Ok(Some(GroupLimits::default())));
        for (lines, items, time) in [
            ("save_group_items = 1\nsave_group_time_ms = 1", 1, 1),
            (
                "save_group_items = 64\nsave_group_time_ms = 1000",
                64,
                1_000,
            ),
        ] {
            let time = Duration::from_millis(time);
            assert_eq!(parse(lines), Ok(Some(GroupLimits { items, time })));
        }
        for count in [0, 65] {
            assert_eq!(
                refused(&format!("save_group_items = {count}")),
                Some("database.save_group_items")
            );
        }
        for time in [0, 1_001] {
            assert_eq!(
                refused(&format!("save_group_time_ms = {time}")),
                Some("database.save_group_time_ms")
            );
        }
    }

    #[test]
    fn several_write_connections_need_their_guarantees() {
        let parse = |lines: &str| {
            let node = NODE.replace("holder_slot = 0", &format!("holder_slot = 0\n{lines}"));
            NodeConfig::parse(node.as_bytes()).map(|config| config.database)
        };
        let refused = |lines: &str| parse(lines).err().map(|error| error.key);
        let defaults = parse("").expect("defaults");
        assert_eq!(defaults.write_connections, 1);
        assert!(!defaults.slot_member_lock);
        assert!(defaults.background_synchronous_commit);

        assert_eq!(defaults.runtime_threads, 0);

        let lock = "slot_member_lock = true";
        // The number of cores warns and refuses nothing.
        for cores in ["cores = 64", "cores = 3", ""] {
            for count in [1, 4, 64] {
                let parsed = parse(&format!("write_connections = {count}\n{lock}\n{cores}"));
                assert_eq!(parsed.map(|found| found.write_connections), Ok(count));
            }
        }
        assert_eq!(
            refused("write_connections = 2\ncores = 4"),
            Some("database.slot_member_lock")
        );
        assert!(parse("runtime_threads = 64").is_ok());
        assert_eq!(
            refused("runtime_threads = 65"),
            Some("database.runtime_threads")
        );
        for count in [0, 65] {
            assert_eq!(
                refused(&format!("write_connections = {count}\n{lock}\ncores = 64")),
                Some("database.write_connections")
            );
        }
    }

    #[test]
    fn audit_collector_defaults_and_rejects_bad_values() {
        let defaults = NodeConfig::parse(NODE.as_bytes()).expect("default audit collector");
        assert!(defaults.audit_collector.enabled);
        assert_eq!(defaults.audit_collector, AuditCollectorConfig::default());
        let parse = |section: &str| {
            NodeConfig::parse(format!("{NODE}\n[audit_collector]\n{section}\n").as_bytes())
        };
        assert!(parse("enabled = true").is_ok());
        assert!(
            !parse("enabled = false")
                .expect("explicit disable")
                .audit_collector
                .enabled
        );
        for section in [
            "directory = 'relative'",
            "directory = '/'",
            "directory = '/tmp/../audit'",
            "batch_size = 0",
            "batch_size = 65",
            "batch_size = -1",
            "interval_ms = 0",
            "interval_ms = 60001",
            "rotation_bytes = 524287",
            "rotation_bytes = 1073741825",
            "rotation_count = 0",
            "rotation_count = 33",
            "unknown = true",
        ] {
            assert!(parse(section).is_err(), "accepted {section}");
        }
        for section in [
            "batch_size = 1",
            "batch_size = 64",
            "interval_ms = 10",
            "interval_ms = 60000",
            "rotation_bytes = 524288",
            "rotation_bytes = 1073741824",
            "rotation_count = 1",
            "rotation_count = 32",
        ] {
            assert!(parse(section).is_ok(), "rejected {section}");
        }
    }

    #[test]
    fn game_journal_node_config_is_default_off_and_requires_identity() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("default node");
        assert!(!config.game_journal_items_export_enabled);
        assert!(config.journal.is_none());
        assert!(
            NodeConfig::parse(format!("game_journal_items_export_enabled=true\n{NODE}").as_bytes())
                .is_err()
        );
        let document = format!(
            "game_journal_items_export_enabled=true\n[journal]\nsource_authority=\"OTERYN_GAME_JOURNAL\"\nclient_certificate_file=\"/etc/oteryn/journal.crt\"\nclient_key_file=\"/etc/oteryn/journal.key\"\n{NODE}"
        );
        assert!(
            NodeConfig::parse(document.as_bytes())
                .expect("explicit identity")
                .game_journal_items_export_enabled
        );
    }

    #[test]
    fn store_purchase_mode_defaults_accepts_both_values_and_fails_closed() {
        assert_eq!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("enabled by default")
                .store_purchases,
            crate::gameplay_transport::StorePurchaseMode::Enabled
        );
        for mode in ["enabled", "disabled_restored_backup"] {
            let document = format!("store_purchases = \"{mode}\"\n{NODE}");
            let config =
                NodeConfig::parse(document.as_bytes()).expect("explicit Store purchase mode");
            assert_eq!(config.store_purchases.as_str(), mode);
        }
        for value in [
            "\"unknown\"",
            "true",
            "42",
            "[]",
            "{}",
            "\"ENABLED\"",
            "\"enabled \"",
            "",
        ] {
            let document = format!("store_purchases = {value}\n{NODE}");
            let error =
                NodeConfig::parse(document.as_bytes()).expect_err("invalid Store purchase mode");
            assert!(error.key.starts_with("store_purchases"), "{value}: {error}");
        }
    }

    #[test]
    fn idle_kick_node_config_defaults_overrides_and_rejects_invalid_thresholds() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("default idle policy");
        assert_eq!(config.gameplay_idle.warning_after_ms, 900_000);
        assert_eq!(config.gameplay_idle.removal_after_ms, 960_000);
        let document =
            format!("{NODE}\n[gameplay_idle]\nwarning_after_ms=15\nremoval_after_ms=16\n");
        let config = NodeConfig::parse(document.as_bytes()).expect("short test thresholds");
        assert_eq!(
            (
                config.gameplay_idle.warning_after_ms,
                config.gameplay_idle.removal_after_ms
            ),
            (15, 16)
        );
        for (warning, removal) in [(0, 16), (16, 16), (17, 16)] {
            let invalid = format!(
                "{NODE}\n[gameplay_idle]\nwarning_after_ms={warning}\nremoval_after_ms={removal}\n"
            );
            assert_eq!(
                NodeConfig::parse(invalid.as_bytes())
                    .expect_err("invalid thresholds")
                    .key,
                "gameplay_idle"
            );
        }
    }

    #[test]
    fn premchan_static_scope_configuration_defaults_public_and_accepts_premium_only() {
        let public = NodeConfig::parse(NODE.as_bytes()).expect("public configuration");
        assert!(!public.scope.premium_only);
        let premium = NODE.replace("[scope]", "[scope]\npremium_only = true");
        assert!(
            NodeConfig::parse(premium.as_bytes())
                .expect("premium configuration")
                .scope
                .premium_only
        );
        let invalid = NODE.replace("[scope]", "[scope]\npremium_only = 1");
        assert!(NodeConfig::parse(invalid.as_bytes()).is_err());
    }

    #[test]
    fn premium_activation_defaults_off_and_requires_a_complete_record() {
        assert!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("default")
                .premium_activation
                .is_none()
        );
        let configured = format!(
            "{NODE}\n[premium_activation]\nactivation_id = 'record-1'\nswitch_over_us = 1790769600000000\n"
        );
        let config = NodeConfig::parse(configured.as_bytes()).expect("activation");
        assert_eq!(
            config.premium_activation.expect("record").activation_id,
            "record-1"
        );
        for invalid in [
            configured.replace("record-1", ""),
            configured.replace("1790769600000000", "-1"),
            configured.replace("switch_over_us = 1790769600000000", ""),
        ] {
            assert!(NodeConfig::parse(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn t94_node_default_on_explicit_disable_and_dedicated_identity() {
        let c = NodeConfig::parse(NODE.as_bytes()).expect("valid node");
        let t94 = c.platform.world_event_outcomes.expect("default T94");
        assert!(t94.enabled);
        assert_eq!(t94.source_authority, "oteryn:game:primary");
        assert_eq!(t94.defaults.season_seconds, 86400);
        let disabled = format!("{NODE}\n[platform.world_event_outcomes]\nenabled=false\n");
        assert!(
            !NodeConfig::parse(disabled.as_bytes())
                .expect("disabled")
                .platform
                .world_event_outcomes
                .expect("T94")
                .enabled
        );
        let shared = format!(
            "{NODE}\n[platform.world_event_outcomes]\nclient_certificate_file=\"/etc/oteryn/node/platform.crt\"\n"
        );
        let c = NodeConfig::parse(NODE.as_bytes()).expect("node");
        let shared = shared.replace(
            "/etc/oteryn/node/platform.crt",
            c.platform.client_certificate_file.to_str().expect("path"),
        );
        assert!(NodeConfig::parse(shared.as_bytes()).is_err());
    }

    #[test]
    fn complete_node_configuration_parses() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("valid configuration");
        assert_eq!(config.listener.max_connections, 256);
        assert_eq!(
            config.scope.preproduction_actor_capacity,
            PREPRODUCTION_FIRST_SLICE_ACTOR_CAPACITY
        );
        assert_eq!(config.platform.descriptor_revision, 1);
        assert!(config.platform.runtime_status.is_none());
        let status = NODE.replace("\n[launch]", STATUS);
        let config = NodeConfig::parse(status.as_bytes()).expect("runtime status");
        assert_eq!(
            config.platform.runtime_status.map(|s| s.assignment_epoch),
            Some(1)
        );
    }

    #[cfg(feature = "qualification-clock")]
    #[test]
    fn qualification_clock_requires_disposable_configuration()
    -> Result<(), Box<dyn std::error::Error>> {
        const PROBE: &str = "OTERYN_QUALIFICATION_CONFIG_PROBE";
        if std::env::var_os(PROBE).is_some() {
            assert!(NodeConfig::parse(NODE.as_bytes()).is_err());
            qualification_fixture_requires_the_disposable_node_boot_configuration();
            return Ok(());
        }
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "node::config::tests::qualification_clock_requires_disposable_configuration",
                "--nocapture",
            ])
            .env(PROBE, "1")
            .env("OTERYN_QUALIFICATION_CLOCK_FILE", "disposable-clock")
            .status()?;
        assert!(status.success());
        Ok(())
    }

    #[test]
    fn qualification_fixture_requires_the_disposable_node_boot_configuration() {
        let enabled = format!("qualification_fixture = true\n{NODE}");
        assert!(NodeConfig::parse(enabled.as_bytes()).is_err());
        let disposable = enabled
            .replace("database = \"oteryn\"", "database = \"oteryn_node_boot\"")
            .replace(
                "oteryn:runtime:world-1:channel-1",
                "oteryn:runtime:node-boot",
            );
        assert!(NodeConfig::parse(disposable.as_bytes()).is_ok());
        let pvp = disposable.replace(
            "database = \"oteryn_node_boot\"",
            "database = \"oteryn_node_boot_pvp\"",
        );
        assert!(NodeConfig::parse(pvp.as_bytes()).is_ok());
        let other = disposable.replace(
            "database = \"oteryn_node_boot\"",
            "database = \"oteryn_node_boot_other\"",
        );
        assert!(NodeConfig::parse(other.as_bytes()).is_err());
    }

    #[test]
    fn qualification_taming_account_requires_disposable_fixture_configuration() {
        let account = "qualification_taming_account = \"01934f10-7c00-7000-8000-000000000002\"";
        assert!(NodeConfig::parse(format!("{account}\n{NODE}").as_bytes()).is_err());
        let disposable = format!("qualification_fixture = true\n{account}\n{NODE}")
            .replace("database = \"oteryn\"", "database = \"oteryn_node_boot\"")
            .replace(
                "oteryn:runtime:world-1:channel-1",
                "oteryn:runtime:node-boot",
            );
        assert!(NodeConfig::parse(disposable.as_bytes()).is_ok());
    }

    #[test]
    fn nologout_motd_config_bounds() {
        assert_eq!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("default")
                .server_motd,
            ""
        );
        for text in ["a".repeat(255), "é".repeat(127), String::new()] {
            let document = format!("server_motd = {text:?}\n{NODE}");
            assert_eq!(
                NodeConfig::parse(document.as_bytes())
                    .expect("bounded")
                    .server_motd,
                text
            );
        }
        for text in ["a".repeat(256), "é".repeat(128)] {
            let document = format!("server_motd = {text:?}\n{NODE}");
            assert!(NodeConfig::parse(document.as_bytes()).is_err());
        }
    }

    #[test]
    fn required_gameplay_capabilities_are_explicit_registered_and_canonical() {
        let field = "required_gameplay_capabilities = []";
        for ids in [
            "[0]",
            "[999]",
            "[18, 6]",
            "[18, 18]",
            "[\"WORLD_SPATIAL_FIELDS\"]",
        ] {
            let changed = NODE.replace(field, &format!("required_gameplay_capabilities = {ids}"));
            assert!(NodeConfig::parse(changed.as_bytes()).is_err(), "{ids}");
        }
        assert_eq!(
            NodeConfig::parse(NODE.replace(field, "").as_bytes()),
            Err(ConfigError {
                key: "readiness.required_gameplay_capabilities"
            })
        );
        let declared = NODE.replace(field, "required_gameplay_capabilities = [11, 18]");
        assert_eq!(
            NodeConfig::parse(declared.as_bytes())
                .expect("registered IDs; offer checked at boot")
                .readiness
                .required_gameplay_capabilities,
            [11, 18]
        );
    }

    #[test]
    fn bootstrap_intent_identity_is_optional_and_separate() {
        assert!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("default")
                .platform
                .bootstrap_intents
                .is_none()
        );
        let document = format!(
            "{NODE}\n[platform.bootstrap_intents]\nclient_certificate_file = \"/etc/oteryn/node/intent.crt\"\nclient_key_file = \"/etc/oteryn/node/intent.key\"\n"
        );
        assert!(
            NodeConfig::parse(document.as_bytes())
                .expect("dedicated intent channel")
                .platform
                .bootstrap_intents
                .is_some()
        );
        for (from, to) in [
            ("intent.crt", "platform-client.crt"),
            ("intent.key", "platform-client.key"),
        ] {
            assert!(NodeConfig::parse(document.replace(from, to).as_bytes()).is_err());
        }
    }

    const STATUS: &str = r#"
[platform.runtime_status]
client_certificate_file = "/etc/oteryn/node/runtime-status.crt"
client_key_file = "/etc/oteryn/node/runtime-status.key"
assignment_epoch = 1

[launch]"#;

    macro_rules! optional_locator_case {
        ($name:ident, $change:expr) => {
            #[test]
            fn $name() -> Result<(), ConfigError> {
                let locator = r#"[platform.recovery_locator]
client_certificate_file = "/etc/oteryn/node/recovery-locator.crt"
client_key_file = "/etc/oteryn/node/recovery-locator.key"

[launch]"#;
                let document = NODE
                    .replace("\n[launch]", STATUS)
                    .replace("[launch]", locator);
                let config = NodeConfig::parse(($change)(document, locator).as_bytes())?;
                assert!(config.platform.recovery_locator.is_none());
                Ok(())
            }
        };
    }

    optional_locator_case!(
        recovery_locator_missing_status_keeps_serving,
        |_, locator| NODE.replace("[launch]", locator)
    );
    optional_locator_case!(
        recovery_locator_large_epoch_keeps_serving,
        |doc: String, _| doc.replace(
            "assignment_epoch = 1",
            "assignment_epoch = 9007199254740992"
        )
    );
    optional_locator_case!(
        recovery_locator_relative_cert_keeps_serving,
        |doc: String, _| doc.replace(
            "/etc/oteryn/node/recovery-locator.crt",
            "recovery-locator.crt"
        )
    );
    optional_locator_case!(
        recovery_locator_relative_key_keeps_serving,
        |doc: String, _| doc.replace(
            "/etc/oteryn/node/recovery-locator.key",
            "recovery-locator.key"
        )
    );
    optional_locator_case!(
        recovery_locator_status_key_collision_keeps_serving,
        |doc: String, _| doc.replace("recovery-locator.key", "runtime-status.key")
    );
    optional_locator_case!(
        recovery_locator_cert_status_key_collision_keeps_serving,
        |doc: String, _| doc.replace("recovery-locator.crt", "runtime-status.key")
    );
    optional_locator_case!(
        recovery_locator_evidence_collision_keeps_serving,
        |doc: String, _| doc.replace("recovery-locator.key", "platform-client.crt")
    );
    optional_locator_case!(
        recovery_locator_identical_paths_keep_serving,
        |doc: String, _| doc.replace("recovery-locator.key", "recovery-locator.crt")
    );
    optional_locator_case!(
        recovery_locator_invalid_table_keeps_serving,
        |doc: String, _| doc.replace(
            "client_key_file = \"/etc/oteryn/node/recovery-locator.key\"",
            "client_key_file = 7"
        )
    );

    #[test]
    fn recovery_locator_valid_config_is_opt_in() -> Result<(), ConfigError> {
        let locator = r#"
[platform.recovery_locator]
client_certificate_file = "/etc/oteryn/node/recovery-locator.crt"
client_key_file = "/etc/oteryn/node/recovery-locator.key"

[launch]"#;
        assert!(
            NodeConfig::parse(NODE.as_bytes())?
                .platform
                .recovery_locator
                .is_none()
        );
        let configured = NODE
            .replace("\n[launch]", STATUS)
            .replace("[launch]", locator);
        assert!(
            NodeConfig::parse(configured.as_bytes())?
                .platform
                .recovery_locator
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn gpo11_event_instances_require_explicit_opt_in() -> Result<(), ConfigError> {
        let status = NODE.replace("\n[launch]", STATUS);
        let default = NodeConfig::parse(status.as_bytes())?;
        assert_eq!(
            default
                .platform
                .runtime_status
                .map(|v| v.event_instances_enabled),
            Some(false)
        );
        let enabled = status.replace(
            "assignment_epoch = 1",
            "assignment_epoch = 1\nevent_instances_enabled = true",
        );
        assert_eq!(
            NodeConfig::parse(enabled.as_bytes())?
                .platform
                .runtime_status
                .map(|v| v.event_instances_enabled),
            Some(true)
        );
        Ok(())
    }

    #[test]
    fn runtime_status_identity_is_separate_and_epoch_positive() {
        let status = NODE.replace("\n[launch]", STATUS);
        for (from, to, key) in [
            (
                "runtime-status.crt",
                "platform-client.crt",
                "platform.runtime_status.client_certificate_file",
            ),
            (
                "runtime-status.key",
                "platform-client.key",
                "platform.runtime_status.client_key_file",
            ),
            (
                "assignment_epoch = 1",
                "assignment_epoch = 0",
                "platform.runtime_status.assignment_epoch",
            ),
        ] {
            let changed = status.replace(from, to);
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(key);
            assert_eq!(error.key, key);
        }
        // No endpoint or route is configurable for the report.
        let endpoint = status.replace("assignment_epoch = 1", "assignment_epoch = 1\nhost = \"x\"");
        assert!(NodeConfig::parse(endpoint.as_bytes()).is_err());
    }

    const PROJECTION: &str = r#"
[platform.account_characters]
client_certificate_file = "/etc/oteryn/node/projection.crt"
client_key_file = "/etc/oteryn/node/projection.key"
source_authority = "oteryn:character-authority:primary"
epoch_fence_file = "/var/lib/oteryn/projection/epoch-fence"

[launch]"#;

    #[test]
    fn account_characters_section_is_optional_separate_and_fenced() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("valid configuration");
        assert!(config.platform.account_characters.is_none());
        let both = NODE
            .replace("\n[launch]", STATUS)
            .replace("\n[launch]", PROJECTION);
        let config = NodeConfig::parse(both.as_bytes()).expect("projection");
        let projection = config.platform.account_characters.expect("section");
        assert_eq!(
            projection.source_authority,
            "oteryn:character-authority:primary"
        );
        let alone = NODE.replace("\n[launch]", PROJECTION);
        assert!(NodeConfig::parse(alone.as_bytes()).is_ok());
        for (from, to, key) in [
            (
                "projection.crt",
                "platform-client.crt",
                "platform.account_characters.client_certificate_file",
            ),
            (
                "projection.crt",
                "runtime-status.crt",
                "platform.account_characters.client_certificate_file",
            ),
            (
                "projection.key",
                "runtime-status.key",
                "platform.account_characters.client_key_file",
            ),
            (
                "projection.key",
                "platform-client.key",
                "platform.account_characters.client_key_file",
            ),
            (
                "\"/etc/oteryn/node/projection.key\"",
                "\"etc/projection.key\"",
                "platform.account_characters.client_key_file",
            ),
            (
                "source_authority = \"oteryn:character-authority:primary\"",
                "source_authority = \"urn:oteryn:platform:game-auth\"",
                "platform.account_characters.source_authority",
            ),
            (
                "source_authority = \"oteryn:character-authority:primary\"",
                "source_authority = \"oteryn:runtime:world-1:channel-1\"",
                "platform.account_characters.source_authority",
            ),
            (
                "source_authority = \"oteryn:character-authority:primary\"",
                "source_authority = \"OTERYN_GAME_ACCOUNT_CHARACTERS_PROJECTION\"",
                "platform.account_characters.source_authority",
            ),
            (
                "source_authority = \"oteryn:character-authority:primary\"",
                "source_authority = \"bad authority\"",
                "platform.account_characters.source_authority",
            ),
            (
                "/var/lib/oteryn/projection/epoch-fence",
                "/var/lib/oteryn/character-fence/epoch-fence",
                "platform.account_characters.epoch_fence_file",
            ),
            (
                "/var/lib/oteryn/projection/epoch-fence",
                "/var/lib/oteryn/character-fence",
                "platform.account_characters.epoch_fence_file",
            ),
            (
                "/var/lib/oteryn/projection/epoch-fence",
                "/var/lib/oteryn/../epoch-fence",
                "platform.account_characters.epoch_fence_file",
            ),
        ] {
            let changed = both.replacen(from, to, 1);
            assert_ne!(changed, both, "{from}");
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(key);
            assert_eq!(error.key, key);
        }
        // Endpoint, peer name and trust roots are reused, never configured here.
        let endpoint = both.replace(
            "epoch_fence_file = ",
            "endpoint = \"10.0.0.6:8443\"\nepoch_fence_file = ",
        );
        assert!(NodeConfig::parse(endpoint.as_bytes()).is_err());
    }

    const PUBLIC: &str = r#"
[platform.public_projections]
client_certificate_file = "/etc/oteryn/node/public-projection.crt"
client_key_file = "/etc/oteryn/node/public-projection.key"
source_authority = "oteryn:game:primary"
epoch_fence_file = "/var/lib/oteryn/public-projection/epoch-fence"

[launch]"#;

    #[test]
    fn public_projection_extensions_are_disabled_separately_and_typed() {
        let base = NODE.replace("\n[launch]", PUBLIC);
        let config = NodeConfig::parse(base.as_bytes()).expect("valid disabled publisher");
        let flags = config.platform.public_projections.expect("section");
        assert!(!flags.enabled);
        assert!(!flags.character_online_sessions_enabled && !flags.world_daily_kills_enabled);
        assert!(!flags.world_daily_enabled);
        for flag in [
            "character_online_sessions_enabled",
            "world_daily_kills_enabled",
            "world_daily_enabled",
        ] {
            let on = base.replace(
                "[platform.public_projections]",
                &format!("[platform.public_projections]\n{flag}=true"),
            );
            let config = NodeConfig::parse(on.as_bytes()).expect("separate opt-in");
            assert!(!config.platform.public_projections.expect("section").enabled);
            let bad = base.replace(
                "[platform.public_projections]",
                &format!("[platform.public_projections]\n{flag}=\"true\""),
            );
            assert!(NodeConfig::parse(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn public_projections_v2_new_family_flags_default_off() {
        let base = NODE.replace("\n[launch]", PUBLIC);
        let parsed = NodeConfig::parse(base.as_bytes()).expect("valid config");
        let flags = parsed.platform.public_projections.expect("section");
        assert!(
            !flags.character_skills_enabled
                && !flags.character_achievements_enabled
                && !flags.character_equipment_enabled
                && !flags.character_outfit_enabled
        );
        for (index, flag) in [
            "character_skills_enabled",
            "character_achievements_enabled",
            "character_equipment_enabled",
            "character_outfit_enabled",
        ]
        .iter()
        .enumerate()
        {
            let on = base.replace(
                "[platform.public_projections]",
                &format!("[platform.public_projections]\n{flag}=true"),
            );
            let parsed = NodeConfig::parse(on.as_bytes()).expect("independent opt-in");
            let flags = parsed.platform.public_projections.expect("section");
            assert!(!flags.enabled);
            for (other, enabled) in [
                flags.character_skills_enabled,
                flags.character_achievements_enabled,
                flags.character_equipment_enabled,
                flags.character_outfit_enabled,
            ]
            .iter()
            .enumerate()
            {
                assert_eq!(*enabled, index == other);
            }
            let bad = on.replace(&format!("{flag}=true"), &format!("{flag}=\"true\""));
            assert!(NodeConfig::parse(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn public_projections_missing_and_invalid_configuration_exit_ten() {
        let valid = NODE.replace("\n[launch]", PUBLIC);
        for field in [
            "client_certificate_file",
            "client_key_file",
            "source_authority",
            "epoch_fence_file",
        ] {
            let at = valid
                .find("[platform.public_projections]")
                .expect("section");
            let without = format!(
                "{}{}",
                &valid[..at],
                valid[at..]
                    .lines()
                    .filter(|line| !line.starts_with(field))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            let invalid = format!(
                "{}{}",
                &valid[..at],
                valid[at..].replace(&format!("{field} = "), &format!("{field} = false # "))
            );
            for document in [without, invalid] {
                let rejected = NodeConfig::parse(document.as_bytes()).expect_err(field);
                let boot =
                    super::super::serve::BootError::Startup(super::super::StartupError::Invalid {
                        key: rejected.key,
                    });
                assert_eq!(boot.exit_code(), 10, "{field}");
            }
        }
    }

    #[test]
    fn public_projections_section_is_off_by_default_separate_and_fenced() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("valid configuration");
        assert!(config.platform.public_projections.is_none());
        let all = NODE
            .replace("\n[launch]", STATUS)
            .replace("\n[launch]", PROJECTION)
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", PUBLIC);
        let public = NodeConfig::parse(all.as_bytes())
            .expect("public projections")
            .platform
            .public_projections
            .expect("section");
        assert!(!public.enabled, "installed but off until enabled");
        let enabled = all.replace(
            "source_authority = \"oteryn:game:primary\"",
            "enabled = true\nsource_authority = \"oteryn:game:primary\"",
        );
        assert!(
            NodeConfig::parse(enabled.as_bytes())
                .expect("enabled")
                .platform
                .public_projections
                .expect("section")
                .enabled
        );
        let alone = NODE.replace("\n[launch]", PUBLIC);
        assert!(NodeConfig::parse(alone.as_bytes()).is_ok());
        let certificate = "platform.public_projections.client_certificate_file";
        let key = "platform.public_projections.client_key_file";
        let authority = "platform.public_projections.source_authority";
        let fence = "platform.public_projections.epoch_fence_file";
        for (from, to, key) in [
            ("public-projection.crt", "platform-client.crt", certificate),
            ("public-projection.crt", "runtime-status.crt", certificate),
            ("public-projection.crt", "projection.crt", certificate),
            ("public-projection.crt", "commands.crt", certificate),
            ("public-projection.key", "commands.key", key),
            ("public-projection.key", "public-projection.crt", key),
            (
                "\"/etc/oteryn/node/public-projection.key\"",
                "\"etc/public-projection.key\"",
                key,
            ),
            (
                "source_authority = \"oteryn:game:primary\"",
                "source_authority = \"urn:oteryn:platform:game-auth\"",
                authority,
            ),
            (
                "source_authority = \"oteryn:game:primary\"",
                "source_authority = \"OTERYN_GAME_PUBLIC_PROJECTIONS\"",
                authority,
            ),
            (
                "source_authority = \"oteryn:game:primary\"",
                "source_authority = \"bad authority\"",
                authority,
            ),
            (
                "/var/lib/oteryn/public-projection/epoch-fence",
                "/var/lib/oteryn/projection/epoch-fence",
                fence,
            ),
            (
                "/var/lib/oteryn/public-projection/epoch-fence",
                "/var/lib/oteryn/character-fence/epoch-fence",
                fence,
            ),
        ] {
            let at = all.find("[platform.public_projections]").expect("section");
            let changed = format!("{}{}", &all[..at], all[at..].replacen(from, to, 1));
            assert_ne!(changed, all, "{from}");
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(key);
            assert_eq!(error.key, key);
        }
    }

    pub(crate) const WORLD_BUNDLE: &str = r#"
[world_bundle]
path = "/var/lib/oteryn/world/world.otbundle"
digest = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
project_format_version = "OTERYN_WORLD_PROJECT/v2"
world_schema_version = "world-schema-1"
content_revision = "rev-1"
production = false
start_x = 100
start_y = 200
start_floor = -7
"#;

    #[test]
    fn store_section_is_opt_in_and_refuses_production_worlds() {
        assert!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("node config")
                .platform
                .store
                .is_none()
        );
        let store = r#"
[platform.store]
client_certificate_file = "/etc/oteryn/node/store.crt"
client_key_file = "/etc/oteryn/node/store.key"
"#;
        let preproduction = format!("{NODE}{WORLD_BUNDLE}{store}");
        let parsed = NodeConfig::parse(preproduction.as_bytes()).expect("preproduction config");
        assert_eq!(
            parsed.platform.store,
            Some(StoreConfig {
                client_certificate_file: "/etc/oteryn/node/store.crt".into(),
                client_key_file: "/etc/oteryn/node/store.key".into(),
            })
        );
        let production = preproduction.replace("production = false", "production = true");
        assert_eq!(
            NodeConfig::parse(production.as_bytes())
                .expect_err("Store is preproduction only")
                .key,
            "platform.store"
        );
    }

    const SERVICES: &str = r#"
[platform.character_services]
client_certificate_file="/etc/oteryn/node/services.crt"
client_key_file="/etc/oteryn/node/services.key"
source_authority="oteryn:character-services:primary"
epoch_fence_file="/var/lib/oteryn/projection/epoch-fence"

[launch]"#;
    const COMMANDS: &str = r#"
[platform.character_commands]
client_certificate_file = "/etc/oteryn/node/commands.crt"
client_key_file = "/etc/oteryn/node/commands.key"
source_authority = "oteryn:character-authority:primary"

[launch]"#;

    #[test]
    fn bazaar_section_defaults_on_and_requires_separate_receipt_identity() {
        assert!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("base")
                .platform
                .bazaar
                .is_none()
        );
        let section = r#"
[platform.bazaar]
client_certificate_file = "/etc/oteryn/node/bazaar.crt"
client_key_file = "/etc/oteryn/node/bazaar.key"
source_authority = "oteryn:game:primary"

[launch]"#;
        let all = NODE
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", section);
        assert!(
            NodeConfig::parse(all.as_bytes())
                .expect("configured")
                .platform
                .bazaar
                .expect("Bazaar section")
                .enabled
        );
        assert!(NodeConfig::parse(NODE.replace("\n[launch]", section).as_bytes()).is_err());
        let paused = all.replace("[platform.bazaar]", "[platform.bazaar]\nenabled = false");
        assert!(
            !NodeConfig::parse(paused.as_bytes())
                .expect("explicit pause")
                .platform
                .bazaar
                .expect("Bazaar section")
                .enabled
        );
        for invalid in [
            all.replace("bazaar.crt", "commands.crt"),
            all.replace("bazaar.key", "commands.key"),
            all.replace("bazaar.key", "bazaar.crt"),
            all.replace("oteryn:game:primary", "bad authority"),
        ] {
            assert!(NodeConfig::parse(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn packaged_producers_reject_shared_identity_and_epoch_files() {
        let bazaar = r#"
[platform.bazaar]
client_certificate_file = "/etc/oteryn/credentials/t94-client.crt"
client_key_file = "/etc/oteryn/credentials/bazaar.key"
source_authority = "oteryn:game:primary"

[launch]"#;
        let all = NODE
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", bazaar);
        assert!(NodeConfig::parse(all.as_bytes()).is_err());
        let distinct = all.replace("/credentials/t94-client.crt", "/credentials/bazaar.crt");
        assert!(NodeConfig::parse(distinct.as_bytes()).is_ok());
        let shared_key = distinct.replace("/credentials/bazaar.key", "/credentials/t94-client.key");
        assert!(NodeConfig::parse(shared_key.as_bytes()).is_err());
        let shared_fence = format!(
            "{distinct}\n[platform.world_event_outcomes]\nepoch_fence_file = \"/var/lib/oteryn/account-closure/epoch-fence\"\n"
        );
        assert!(NodeConfig::parse(shared_fence.as_bytes()).is_err());
    }

    #[test]
    fn character_services_v2_real_config_defaults_off_and_parses_environment() {
        assert!(
            !NodeConfig::parse_with_services_flag(NODE.as_bytes(), None)
                .expect("base")
                .platform
                .services_v2_enabled
        );
        let all = NODE
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", PROJECTION)
            .replace("\n[launch]", SERVICES);
        assert!(
            NodeConfig::parse_with_services_flag(all.as_bytes(), Some("true"))
                .expect("v2")
                .platform
                .services_v2_enabled
        );
        assert!(
            !NodeConfig::parse_with_services_flag(all.as_bytes(), Some("false"))
                .expect("off")
                .platform
                .services_v2_enabled
        );
        assert!(NodeConfig::parse_with_services_flag(all.as_bytes(), Some("TRUE")).is_err());
        assert!(NodeConfig::parse_with_services_flag(NODE.as_bytes(), Some("true")).is_err());
    }

    #[test]
    fn world_transfer_receipt_publication_requires_explicit_v2_configuration() {
        let with_services = NODE
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", PROJECTION)
            .replace("\n[launch]", SERVICES);
        let default = NodeConfig::parse_with_services_flag(with_services.as_bytes(), Some("true"))
            .expect("services enabled");
        assert!(!default.platform.world_transfer_receipts_enabled);
        assert!(!default.platform.world_transfer_enabled);
        let enabled = with_services.replace(
            "[platform]",
            "[platform]\nworld_transfer_receipts_enabled = true",
        );
        let config = NodeConfig::parse_with_services_flag(enabled.as_bytes(), Some("true"))
            .expect("receipt publication explicitly enabled");
        assert!(config.platform.world_transfer_receipts_enabled);
        assert!(!config.platform.world_transfer_recovery_enabled);
        assert!(NodeConfig::parse_with_services_flag(enabled.as_bytes(), Some("false")).is_err());
        let execution = |document: &str| {
            let document =
                document.replace("[platform]", "[platform]\nworld_transfer_enabled = true");
            NodeConfig::parse_with_services_flag(document.as_bytes(), Some("true"))
                .map(|config| config.platform.world_transfer_enabled)
        };
        assert!(execution(&with_services).is_err());
        assert!(execution(&enabled).expect("execution explicitly enabled"));
        let recovery_only = with_services.replace(
            "[platform]",
            "[platform]\nworld_transfer_recovery_enabled = true",
        );
        assert!(
            NodeConfig::parse_with_services_flag(recovery_only.as_bytes(), Some("true")).is_err()
        );
        let recovery = enabled.replace(
            "[platform]",
            "[platform]\nworld_transfer_recovery_enabled = true",
        );
        assert!(
            NodeConfig::parse_with_services_flag(recovery.as_bytes(), Some("true"))
                .expect("receipt recovery explicitly enabled")
                .platform
                .world_transfer_recovery_enabled
        );
    }

    #[test]
    fn world_creation_policy_publication_is_off_and_needs_the_command_identity() {
        let enable = |document: &str| {
            document.replace(
                "[platform]",
                "[platform]\nworld_creation_policy_enabled = true",
            )
        };
        let commands = NODE.replace("\n[launch]", COMMANDS);
        let parse = |document: &str| {
            NodeConfig::parse_with_services_flag(document.as_bytes(), None)
                .map(|config| config.platform.world_creation_policy_enabled)
        };
        assert!(!parse(&commands).expect("commands"));
        assert!(parse(&enable(&commands)).expect("publication enabled"));
        assert!(parse(&enable(NODE)).is_err());
    }

    #[test]
    fn character_services_v2_projection_requires_shared_fence_and_distinct_credentials() {
        let all = NODE
            .replace("\n[launch]", COMMANDS)
            .replace("\n[launch]", PROJECTION)
            .replace("\n[launch]", SERVICES);
        assert!(NodeConfig::parse_with_services_flag(all.as_bytes(), Some("true")).is_ok());
        for other in ["commands.crt", "projection.crt", "platform-client.crt"] {
            assert!(
                NodeConfig::parse_with_services_flag(
                    all.replace("services.crt", other).as_bytes(),
                    Some("true")
                )
                .is_err()
            );
        }
        let bad = all.replace(
            "epoch_fence_file=\"/var/lib/oteryn/projection/epoch-fence\"",
            "epoch_fence_file=\"/var/lib/oteryn/services/other-fence\"",
        );
        assert!(NodeConfig::parse_with_services_flag(bad.as_bytes(), Some("true")).is_err());
        assert!(
            NodeConfig::parse_with_services_flag(
                NODE.replace("\n[launch]", COMMANDS).as_bytes(),
                Some("true")
            )
            .is_err()
        );
    }
    #[test]
    fn character_commands_section_is_optional_off_by_default_and_separate() {
        let config = NodeConfig::parse(NODE.as_bytes()).expect("valid configuration");
        assert!(config.platform.character_commands.is_none());
        let all = NODE
            .replace("\n[launch]", STATUS)
            .replace("\n[launch]", PROJECTION)
            .replace("\n[launch]", COMMANDS);
        let commands = NodeConfig::parse(all.as_bytes())
            .expect("commands")
            .platform
            .character_commands
            .expect("section");
        assert!(commands.account_deletion.enabled);
        // The projection and the command consumer are one Character Authority.
        assert_eq!(
            commands.source_authority,
            "oteryn:character-authority:primary"
        );
        assert!(NodeConfig::parse(NODE.replace("\n[launch]", COMMANDS).as_bytes()).is_ok());
        let certificate = "platform.character_commands.client_certificate_file";
        let key = "platform.character_commands.client_key_file";
        let authority = "platform.character_commands.source_authority";
        for (from, to, field) in [
            ("commands.crt", "platform-client.crt", certificate),
            ("commands.crt", "runtime-status.crt", certificate),
            ("commands.crt", "projection.crt", certificate),
            ("commands.key", "platform-client.key", key),
            ("commands.key", "projection.key", key),
            (
                "\"/etc/oteryn/node/commands.key\"",
                "\"etc/commands.key\"",
                key,
            ),
            (
                "oteryn:character-authority:primary\"\n\n[launch]",
                "urn:oteryn:platform:game-auth\"\n\n[launch]",
                authority,
            ),
            (
                "oteryn:character-authority:primary\"\n\n[launch]",
                "OTERYN_GAME_CHARACTER_COMMANDS\"\n\n[launch]",
                authority,
            ),
            (
                "oteryn:character-authority:primary\"\n\n[launch]",
                "OTERYN_PLATFORM_CHARACTER_AUTHORITY\"\n\n[launch]",
                authority,
            ),
            (
                "oteryn:character-authority:primary\"\n\n[launch]",
                "bad authority\"\n\n[launch]",
                authority,
            ),
        ] {
            let changed = all.replacen(from, to, 1);
            assert_ne!(changed, all, "{from}");
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(field);
            assert_eq!(error.key, field);
        }
        // Endpoint, peer name and trust roots are reused, never configured here.
        let endpoint = all.replace(
            "client_key_file = \"/etc/oteryn/node/commands.key\"",
            "client_key_file = \"/etc/oteryn/node/commands.key\"\nendpoint = \"127.0.0.1:1\"",
        );
        assert_ne!(endpoint, all);
        assert!(NodeConfig::parse(endpoint.as_bytes()).is_err());
    }

    #[test]
    fn world_bundle_is_optional_and_checked() {
        assert_eq!(
            NodeConfig::parse(NODE.as_bytes())
                .expect("fixture node")
                .world_bundle,
            None
        );
        let with = format!("{NODE}{WORLD_BUNDLE}");
        let bundle = NodeConfig::parse(with.as_bytes())
            .expect("bundle node")
            .world_bundle
            .expect("world bundle");
        assert_eq!(
            bundle.digest_bytes().map(|digest| digest[..4].to_vec()),
            Some(vec![0x00, 0x11, 0x22, 0x33])
        );
        assert_eq!(bundle.start_floor, -7);
        for (from, to, key) in [
            (
                "path = \"/var/lib/oteryn/world/world.otbundle\"",
                "path = \"world.otbundle\"",
                "world_bundle.path",
            ),
            ("digest = \"0011", "digest = \"0O11", "world_bundle.digest"),
            ("digest = \"0011", "digest = \"00AA", "world_bundle.digest"),
            ("eeff\"\nproject", "ee\"\nproject", "world_bundle.digest"),
            (
                "world_schema_version = \"world-schema-1\"",
                "world_schema_version = \"world schema\"",
                "world_bundle.world_schema_version",
            ),
            (
                "content_revision = \"rev-1\"\nproduction",
                "content_revision = \"\"\nproduction",
                "world_bundle.content_revision",
            ),
            (
                "production = false",
                "production = true",
                "world_bundle.production",
            ),
            (
                "start_floor = -7",
                "start_floor = 16",
                "world_bundle.start_floor",
            ),
        ] {
            let changed = with.replace(from, to);
            assert_ne!(changed, with, "{key}");
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(key);
            assert_eq!(error.key, key);
        }
        let unknown = with.replace("start_floor = -7", "start_floor = -7\nstart_z = 0");
        assert!(NodeConfig::parse(unknown.as_bytes()).is_err());
        let missing = with.replace("start_y = 200\n", "");
        assert!(NodeConfig::parse(missing.as_bytes()).is_err());
    }

    #[test]
    fn boot_pass_deadline_is_optional_bounded_and_defaults_to_the_pass_deadline() {
        use std::time::Duration;
        // The bounds are the durability root's own.
        assert_eq!(
            Duration::from_millis(MIN_BOOT_PASS_DEADLINE_MS),
            crate::durability::DB_PASS_DEADLINE
        );
        assert_eq!(
            Duration::from_millis(MAX_BOOT_PASS_DEADLINE_MS),
            crate::durability::DurabilityRoot::MAX_BOOT_PASS_DEADLINE
        );
        let config = NodeConfig::parse(NODE.as_bytes()).expect("fixture node");
        assert_eq!(config.boot, None);
        assert_eq!(
            config.boot_pass_deadline(),
            crate::durability::DB_PASS_DEADLINE
        );
        for (millis, expected) in [
            ("2000", Duration::from_secs(2)),
            ("15000", Duration::from_secs(15)),
            ("60000", Duration::from_secs(60)),
        ] {
            let with = format!("{NODE}\n[boot]\npass_deadline_ms = {millis}\n");
            let config = NodeConfig::parse(with.as_bytes()).expect(millis);
            assert_eq!(config.boot_pass_deadline(), expected);
        }
        for millis in ["0", "1999", "60001", "9223372036854775807"] {
            let with = format!("{NODE}\n[boot]\npass_deadline_ms = {millis}\n");
            let error = NodeConfig::parse(with.as_bytes()).expect_err(millis);
            assert_eq!(error.key, "boot.pass_deadline_ms");
            assert!(!error.to_string().contains(millis));
        }
        // A negative, fractional, textual, unknown or missing value is a document error.
        for table in [
            "pass_deadline_ms = -1",
            "pass_deadline_ms = 15000.5",
            "pass_deadline_ms = \"15000\"",
            "pass_deadline_ms = 15000\nretries = 3",
            "",
        ] {
            let with = format!("{NODE}\n[boot]\n{table}\n");
            assert_eq!(
                NodeConfig::parse(with.as_bytes())
                    .err()
                    .map(|error| error.key),
                Some("<document>"),
                "{table}"
            );
        }
    }

    #[test]
    fn unknown_duplicate_and_missing_keys_reject() {
        let unknown = NODE.replace("[control]\n", "[control]\ndebug = true\n");
        assert!(NodeConfig::parse(unknown.as_bytes()).is_err());
        let duplicate = NODE.replace("port = 5432\n", "port = 5432\nport = 5433\n");
        assert!(NodeConfig::parse(duplicate.as_bytes()).is_err());
        let missing = NODE.replace("map_revision = \"map-1\"\n", "");
        assert!(NodeConfig::parse(missing.as_bytes()).is_err());
        let url = NODE.replace(
            "transport_ip = \"127.0.0.1\"\n",
            "url = \"postgresql://u:p@host/db\"\n",
        );
        assert!(NodeConfig::parse(url.as_bytes()).is_err());
    }

    #[test]
    fn the_handshake_deadline_is_five_seconds_unless_the_file_says_otherwise() {
        let parsed = NodeConfig::parse(NODE.as_bytes()).expect("node");
        assert_eq!(parsed.listener.handshake_deadline_ms, 5_000);
        let set = |value: &str| {
            NodeConfig::parse(
                NODE.replace(
                    "max_connections = 256",
                    &format!("max_connections = 256\nhandshake_deadline_ms = {value}"),
                )
                .as_bytes(),
            )
        };
        assert_eq!(
            set("2500").expect("node").listener.handshake_deadline_ms,
            2_500
        );
        for bad in ["0", "60001"] {
            assert_eq!(
                set(bad).expect_err("out of range").key,
                "listener.handshake_deadline_ms"
            );
        }
    }

    #[test]
    fn x7a_limit_of_players_is_optional_and_fits_the_listener() {
        let parsed = NodeConfig::parse(NODE.as_bytes()).expect("node");
        assert_eq!(parsed.scope.max_players, None);
        let set = |players: &str, connections: &str| {
            NodeConfig::parse(
                NODE.replace(
                    "preproduction_actor_capacity = 131072",
                    &format!("preproduction_actor_capacity = 131072\nmax_players = {players}"),
                )
                .replace(
                    "max_connections = 256",
                    &format!("max_connections = {connections}"),
                )
                .as_bytes(),
            )
        };
        for (players, connections) in [("1", "1"), ("256", "256"), ("500", "256"), ("500", "250")] {
            let node = set(players, connections).expect("in range");
            assert_eq!(
                node.scope.max_players.map(|n| n.to_string()).as_deref(),
                Some(players)
            );
        }
        for (players, connections) in [("0", "256"), ("501", "256"), ("500", "249"), ("3", "1")] {
            assert_eq!(
                set(players, connections).expect_err("refused").key,
                "scope.max_players"
            );
        }
        // Without the key a small listener boots as before.
        NodeConfig::parse(
            NODE.replace("max_connections = 256", "max_connections = 1")
                .as_bytes(),
        )
        .expect("no new check without the key");
    }

    const FURTHER: &str = r#"
[[channels]]
channel_id = "01890a4c-3b2a-7c01-8d11-9a321b7c0004"
address = "0.0.0.0:7772"
route_revision = "route-2"
preproduction_actor_capacity = 131072
"#;

    fn with_channels(channels: &str) -> Result<NodeConfig, ConfigError> {
        NodeConfig::parse(format!("{NODE}{channels}").as_bytes())
    }

    #[test]
    fn a_further_channel_changes_only_what_it_names() {
        let node = NodeConfig::parse(NODE.as_bytes()).expect("one Channel");
        assert!(node.channels.is_empty());
        let node = with_channels(&format!("{FURTHER}max_players = 40\n")).expect("two Channels");
        let second = node.for_channel(&node.channels[0]);
        let mut expected = node.clone();
        expected.channels.clear();
        expected.scope.channel_id = "01890a4c-3b2a-7c01-8d11-9a321b7c0004".into();
        expected.scope.max_players = Some(40);
        expected.listener.address = "0.0.0.0:7772".parse().expect("address");
        expected.readiness.route_revision = "route-2".into();
        assert_eq!(second, expected);
        let own = with_channels(&format!(
            "{FURTHER}certificate_chain_file = \"/etc/c2.pem\"\nprivate_key_file = \"/etc/k2.pem\"\n"
        ))
        .expect("own identity");
        let own = own.for_channel(&own.channels[0]).listener;
        assert_eq!(own.certificate_chain_file, PathBuf::from("/etc/c2.pem"));
        assert_eq!(own.private_key_file, PathBuf::from("/etc/k2.pem"));
    }

    #[test]
    fn a_further_channel_that_clashes_is_refused_by_name() {
        let node = NodeConfig::parse(NODE.as_bytes()).expect("node");
        let first = node.scope.channel_id.as_str();
        let address = node.listener.address.to_string();
        let second = "01890a4c-3b2a-7c01-8d11-9a321b7c0004";
        for (from, to, key) in [
            (second, first, "channels.channel_id"),
            (second, "not-a-uuid", "channels.channel_id"),
            ("0.0.0.0:7772", address.as_str(), "channels.address"),
            ("0.0.0.0:7772", "0.0.0.0:7171", "channels.address"),
            ("0.0.0.0:7772", "[::]:7171", "channels.address"),
            ("0.0.0.0:7772", "0.0.0.0:0", "channels.address"),
            ("route-2", "route-1", "channels.route_revision"),
            ("131072", "131071", "channels.preproduction_actor_capacity"),
            ("131072", "131072\nmax_players = 0", "channels.max_players"),
            (
                "131072",
                "131072\nprivate_key_file = \"/etc/k2.pem\"",
                "channels.certificate_chain_file",
            ),
        ] {
            let refused = with_channels(&FURTHER.replace(from, to)).expect_err("refused");
            assert_eq!(refused.key, key, "{to}");
        }
        assert_eq!(
            with_channels(&FURTHER.repeat(2)).expect_err("twice").key,
            "channels.channel_id"
        );
        let third = FURTHER
            .replace("0004\"", "0005\"")
            .replace("route-2", "route-3");
        for channels in [
            format!(
                "{FURTHER}{}",
                third.replace("0.0.0.0:7772", "127.0.0.1:7772")
            ),
            format!("{FURTHER}[metrics]\naddress = \"127.0.0.1:7772\"\n"),
        ] {
            assert_eq!(
                with_channels(&channels).expect_err("overlap").key,
                "channels.address"
            );
        }
        // Two addresses of the host may share a port.
        with_channels(&FURTHER.replace("0.0.0.0:7772", "127.0.0.2:7171")).expect("own address");
        assert!(with_channels(&format!("{FURTHER}world_id = \"{second}\"\n")).is_err());
    }

    #[test]
    fn one_process_runs_at_most_eight_channels() {
        let further = |count: usize| {
            (0..count)
                .map(|index| {
                    FURTHER
                        .replace("9a321b7c0004", &format!("9a321b7c01{index:02}"))
                        .replace("7772", &format!("{}", 7780 + index))
                        .replace("route-2", &format!("route-further-{index}"))
                })
                .collect::<String>()
        };
        assert_eq!(with_channels(&further(7)).expect("eight").channels.len(), 7);
        assert_eq!(
            with_channels(&further(8)).expect_err("nine").key,
            "channels"
        );
    }

    #[test]
    fn creature_planning_is_optional_and_bounded() {
        use crate::gameplay_transport::MonsterPlanning;
        let scope = |keys: &str| {
            NodeConfig::parse(
                NODE.replace(
                    "preproduction_actor_capacity = 131072",
                    &format!("preproduction_actor_capacity = 131072\n{keys}"),
                )
                .as_bytes(),
            )
            .map(|node| node.scope.monster_planning())
        };
        assert_eq!(scope("").expect("no key"), Some(MonsterPlanning::default()));
        assert_eq!(
            scope("monster_batch = 1024\nmonster_tasks = 1").expect("in range"),
            Some(MonsterPlanning {
                batch: 1024,
                tasks: 1
            })
        );
        for keys in [
            "monster_batch = 0",
            "monster_batch = 1025",
            "monster_tasks = 0",
            "monster_tasks = 17",
        ] {
            assert_eq!(
                scope(keys).expect_err("refused").key,
                "scope.monster_planning"
            );
        }
    }

    #[test]
    fn over_maximum_limits_and_bad_values_name_the_key_only() {
        // The readiness case below uses the compiled Character issuer.
        assert_eq!(
            crate::character_bootstrap_intent::ISSUER_AUTHORITY,
            "OTERYN_PLATFORM_CHARACTER_AUTHORITY"
        );
        for (from, to, key) in [
            (
                "max_connections = 256",
                "max_connections = 257",
                "listener.max_connections",
            ),
            (
                "max_handshake_units = 64",
                "max_handshake_units = 65",
                "listener.max_handshake_units",
            ),
            (
                "preproduction_actor_capacity = 131072",
                "preproduction_actor_capacity = 131071",
                "scope.preproduction_actor_capacity",
            ),
            (
                "password_file = \"/etc/oteryn/node/pg-password\"",
                "password_file = \"pg-password\"",
                "database.password_file",
            ),
            (
                "world_id = \"01890f4c-3b2a-7c01-8d11-9a321b7c0002\"",
                "world_id = \"01890f4c-3b2a-4c01-8d11-9a321b7c0002\"",
                "scope.world_id",
            ),
            (
                "source_authority = \"oteryn:runtime:world-1:channel-1\"",
                "source_authority = \"urn:oteryn:platform:game-auth\"",
                "readiness.source_authority",
            ),
            (
                "source_authority = \"oteryn:runtime:world-1:channel-1\"",
                "source_authority = \"OTERYN_PLATFORM_CHARACTER_AUTHORITY\"",
                "readiness.source_authority",
            ),
            (
                "route_revision = \"route-1\"",
                "route_revision = \"route 1\"",
                "readiness.route_revision",
            ),
        ] {
            let changed = NODE.replace(from, to);
            assert_ne!(changed, NODE, "{from}");
            let error = NodeConfig::parse(changed.as_bytes()).expect_err(key);
            assert_eq!(error.key, key);
            assert!(
                !error
                    .to_string()
                    .contains(to.split('=').nth(1).unwrap_or(to).trim())
            );
        }
    }

    #[test]
    fn operator_configuration_requires_a_non_root_service_user() {
        let ops = r#"
[operator]
state_directory = "/var/lib/oteryn-ops"
service_uid = 990

[database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "control_login"
password_file = "/etc/oteryn/ops/pg-password"
root_ca_file = "/etc/oteryn/ops/db-ca.pem"
holder_slot = 1

[character]
fence_directory = "/var/lib/oteryn/character-fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
"#;
        assert!(
            OpsConfig::parse(ops.as_bytes())
                .expect("ops")
                .projection
                .is_none()
        );
        let projection = format!(
            "{ops}{}",
            r#"
[projection]
epoch_fence_file = "/var/lib/oteryn/projection/epoch-fence"

[projection.database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "projection_owner"
password_file = "/etc/oteryn/ops/projection-pg-password"
root_ca_file = "/etc/oteryn/ops/db-ca.pem"
holder_slot = 2
"#
        );
        assert!(
            OpsConfig::parse(projection.as_bytes())
                .expect("projection")
                .projection
                .is_some()
        );
        let services = projection.replace("[projection.database]", "[store_services.database]");
        let services = services.replace(
            "[projection]\nepoch_fence_file = \"/var/lib/oteryn/projection/epoch-fence\"\n",
            "",
        );
        let parsed = OpsConfig::parse(services.as_bytes()).expect("Store services");
        assert!(parsed.projection.is_none() && parsed.store_services.is_some());
        assert_eq!(
            OpsConfig::parse(
                services
                    .replace("username = \"projection_owner\"", "username = \"bad user\"")
                    .as_bytes()
            )
            .err()
            .map(|e| e.key),
            Some("store_services.database")
        );
        for (from, to, key) in [
            (
                "/var/lib/oteryn/projection/epoch-fence",
                "/var/lib/oteryn/character-fence/f",
                "projection.epoch_fence_file",
            ),
            (
                "username = \"projection_owner\"",
                "username = \"bad user\"",
                "projection.database",
            ),
            (
                "/etc/oteryn/ops/projection-pg-password",
                "pg-password",
                "projection.database",
            ),
        ] {
            let changed = projection.replace(from, to);
            assert_eq!(
                OpsConfig::parse(changed.as_bytes()).err().map(|e| e.key),
                Some(key)
            );
        }
        let public = format!(
            "{projection}{}",
            r#"
[public_projection]
epoch_fence_file = "/var/lib/oteryn/public-projection/epoch-fence"

[public_projection.database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "projection_owner"
password_file = "/etc/oteryn/ops/projection-pg-password"
root_ca_file = "/etc/oteryn/ops/db-ca.pem"
holder_slot = 2
"#
        );
        assert!(
            OpsConfig::parse(public.as_bytes())
                .expect("public projection")
                .public_projection
                .is_some()
        );
        for (from, to) in [
            (
                "/var/lib/oteryn/public-projection/epoch-fence",
                "/var/lib/oteryn/projection/epoch-fence",
            ),
            (
                "/var/lib/oteryn/public-projection/epoch-fence",
                "/var/lib/oteryn/character-fence/f",
            ),
        ] {
            let changed = public.replace(from, to);
            assert_eq!(
                OpsConfig::parse(changed.as_bytes()).err().map(|e| e.key),
                Some("public_projection.epoch_fence_file")
            );
        }
        let root = ops.replace("service_uid = 990", "service_uid = 0");
        assert_eq!(
            OpsConfig::parse(root.as_bytes()).err(),
            Some(ConfigError {
                key: "operator.service_uid"
            })
        );
    }
}
