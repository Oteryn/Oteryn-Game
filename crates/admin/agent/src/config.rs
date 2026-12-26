pub use crate::node_admin::NodeAdminConfig;
use crate::policy::{Environment, decode_key};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::WireError;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub(crate) adm_g18_migrations: Option<crate::store::MigrationRoute>,
    pub agent_id: String,
    pub platform_endpoint: String,
    pub mtls_certificate_path: PathBuf,
    pub mtls_private_key_path: PathBuf,
    pub mtls_ca_path: PathBuf,
    pub signing_key_path: PathBuf,
    pub policy_file_path: PathBuf,
    pub db_url_env_name: String,
    pub read_db_url_env_name: Option<String>,
    pub owner_epoch: u64,
    #[serde(default)]
    pub(crate) negotiate_wire_versions: bool,
    /// Send the event refusal codes themselves. Off: send their fallback codes, for a
    /// Platform whose pinned schema does not hold them.
    #[serde(default)]
    pub(crate) event_error_codes_enabled: bool,
    pub worlds: Vec<String>,
    /// The fixed Nodes this agent serves. Empty: the Nodes that hold its Worlds now.
    pub nodes: Vec<String>,
    pub(crate) backup_inventory: Option<crate::read::backup::BackupInventoryConfig>,
    pub build_revision: String,
    pub node_admin: Option<NodeAdminConfig>,
    pub(crate) environment_trust: Option<EnvironmentTrust>,
    #[serde(default)]
    pub analytics_combat_kills_enabled: bool,
    #[serde(default)]
    pub analytics_house_occupancy_enabled: bool,
    #[serde(default)]
    pub analytics_population_enabled: bool,
    #[serde(default)]
    pub analytics_worlds: BTreeMap<String, AnalyticsContext>,
    #[serde(default)]
    pub(crate) diagnostics: crate::read::ops::DiagnosticsConfig,
}
impl Config {
    pub fn parse(text: &str) -> Result<Self, WireError> {
        let config: Self = toml::from_str(text)?;
        let endpoint = reqwest::Url::parse(&config.platform_endpoint)?;
        if endpoint.scheme() != "https"
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || endpoint.path() != "/"
        {
            return Err("Platform endpoint must be an HTTPS origin".into());
        }
        if config
            .adm_g18_migrations
            .as_ref()
            .is_some_and(|route| config.environment_trust.is_none() || !route.is_valid())
        {
            return Err("invalid ADM-G18 migration route".into());
        }
        if config.agent_id.is_empty()
            || config.db_url_env_name.is_empty()
            || config.owner_epoch > 9_007_199_254_740_991
        {
            return Err("invalid agent configuration".into());
        }
        if config
            .environment_trust
            .as_ref()
            .is_some_and(|trust| trust.not_before >= trust.not_after)
        {
            return Err("invalid ADM result key validity window".into());
        }
        if let Some(node) = &config.node_admin
            && (!node.socket_path.is_absolute()
                || node.node_uid == 0
                || !config.worlds.contains(&node.world_id)
                || config.nodes.is_empty() != node.node_id.is_empty()
                || (!config.nodes.is_empty() && !config.nodes.contains(&node.node_id))
                || uuid::Uuid::parse_str(&node.world_id).is_err()
                || (!config.nodes.is_empty() && uuid::Uuid::parse_str(&node.node_id).is_err()))
        {
            return Err("invalid node_admin route".into());
        }
        if let Some(backup_inventory) = &config.backup_inventory {
            backup_inventory.validate()?;
        }
        config.diagnostics.validate()?;
        if config.analytics_worlds.len() > 64 {
            return Err("too many analytics worlds".into());
        }
        for (world, context) in &config.analytics_worlds {
            if !config.worlds.contains(world)
                || uuid::Uuid::parse_str(world).is_err()
                || crate::policy::timestamp(&context.launched_at).is_none_or(|at| at < 0)
                || [&context.ruleset_revision, &context.content_revision]
                    .iter()
                    .any(|s| {
                        s.is_empty()
                            || s.len() > 128
                            || !s
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
                    })
            {
                return Err("invalid operator-configured analytics context".into());
            }
        }
        Ok(config)
    }

    pub fn database_options(
        &self,
        url: &str,
    ) -> Result<sqlx::postgres::PgConnectOptions, WireError> {
        // Every admin statement is short; compiling one costs more than it saves.
        let options = url
            .parse::<sqlx::postgres::PgConnectOptions>()
            .map_err(|_| "invalid admin DB configuration")?
            .options([("jit", "off")]);
        if self.adm_g18_migrations.is_some() {
            crate::store::MigrationRoute::check_database(&options)
                .map_err(|_| "ADM-G18 requires an explicit database name")?;
        }
        Ok(options)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnvironmentTrust {
    pub environment: Environment,
    #[serde(deserialize_with = "decode_result_key")]
    pub public_key: VerifyingKey,
    pub not_before: i64,
    pub not_after: i64,
}

impl EnvironmentTrust {
    pub fn contains(&self, time: i64) -> bool {
        (self.not_before..self.not_after).contains(&time)
    }
}

fn decode_result_key<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<VerifyingKey, D::Error> {
    let value = String::deserialize(deserializer)?;
    decode_key(&value)
        .filter(|key| !key.is_weak())
        .ok_or_else(|| serde::de::Error::custom("invalid ADM result public key"))
}

/// Operator-supplied world metadata: no Game table currently owns this tuple.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsContext {
    pub launched_at: String,
    pub ruleset_revision: String,
    pub content_revision: String,
}
