use crate::adm_g10::{GmGrantParams, GmGrantResult, StatsSetParams, StatsSetResult};
use crate::node_identity::valid_node_identity_target;
use crate::{
    BroadcastPublishParams, BroadcastPublishResult, CharacterDisconnectParams,
    CharacterDisconnectResult, CharacterRescueParams, CharacterRescueResult, CompensationParams,
    CompensationResult, ConfiscationParams, ConfiscationResult, DbQueryReadParams,
    DbQueryReadResult, EnforcementId as CanonicalId, NodeEnrollResult, NodeIdentityParams,
    NodeRemoveResult, PlacementParams, PlacementResult, RiskClass, StaffParams, StaffRenameParams,
    StaffRenameResult, StaffResult, WireError,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! closed {
    ($name:ident { $($(#[$meta:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $($(#[$meta])* pub $field: $ty),* }
    };
}
#[path = "adm_g14.rs"]
mod adm_g14;
#[path = "adm_g14_house.rs"]
mod adm_g14_house;
#[path = "adm_g14_population.rs"]
mod adm_g14_population;
#[path = "bazaar_custody.rs"]
mod bazaar_custody;
mod incident;
pub use incident::*;

#[path = "phase2.rs"]
mod phase2;
pub use adm_g14::*;
pub use adm_g14_house::*;
pub use adm_g14_population::*;
pub use bazaar_custody::*;
pub use phase2::*;
#[path = "restore_lifecycle.rs"]
mod restore_lifecycle;
pub use restore_lifecycle::*;

closed!(CharacterDeletionStatusParams {
    #[schemars(regex(
        pattern = "^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$"
    ))]
    schedule_operation_id: String,
    #[schemars(regex(pattern = "^[A-Za-z0-9._:-]{1,128}$"))]
    case_ref: String
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "lifecycle",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum CharacterDeletionStatus {
    DeletionPending {
        deletion_effective_at: String,
        character_revision: String,
        projection_epoch: String,
        projection_revision: String,
        source_observed_at: String,
    },
    Deleted {
        deletion_effective_at: String,
        character_revision: String,
        projection_epoch: String,
        projection_revision: String,
        source_observed_at: String,
        tombstone_ref: String,
        finalized_at: String,
    },
}

closed!(ReadParams { preview_digest: Option<String> });
closed!(Page { #[schemars(range(min = 1, max = 100))] limit: u16, cursor: Option<String> });
closed!(PlayerSearch { #[schemars(range(min = 1, max = 100))] limit: u16, cursor: Option<String>, name_prefix: Option<String>, character_id: Option<String>, account_ref: Option<String>, ip_hash: Option<String> });
closed!(LedgerQuery { #[schemars(range(min = 1, max = 100))] limit: u16, cursor: Option<String>, admin_id: Option<String>, operation: Option<String>, world_id: Option<String>, character_id: Option<String>, from: String, to: String });
closed!(World { world_id: String, name: String, state: String, channels: Vec<String>, ruleset_revision: String, content_revision: String, map_revision: String, policy_revision: String, #[serde(default, skip_serializing)] #[schemars(skip)] admission_revision: Option<String> });
closed!(Node { node_id: String, host: String, build: String, uptime_seconds: u32, worlds: Vec<String>, ready: bool, cpu_percent: f64, memory_bytes: String });
closed!(Agent {
    agent_id: String,
    build: String,
    catalog_digest: String,
    last_heartbeat: String,
    connected: bool
});
closed!(Overview { agents: Vec<Agent>, worlds: Vec<World>, nodes: Vec<Node>, players_online: u32, db_available: bool, backup_age_seconds: Option<u32>, alerts: Vec<String> });
closed!(WorldPage { worlds: Vec<World>, next_cursor: Option<String> });
closed!(NodePage { nodes: Vec<Node>, next_cursor: Option<String> });
closed!(TableSize {
    schema: String,
    table: String,
    bytes: String
});
closed!(RoleConnections {
    role: String,
    connections: u32
});
closed!(DatabaseStatus { tables: Vec<TableSize>, connections: Vec<RoleConnections>, locks_waiting: u32, replication_lag_seconds: Option<f64>, bloat_estimate_bytes: Option<String>, oldest_transaction_seconds: Option<u32>, cache_hit_ratio: f64 });
closed!(Migration {
    version: String,
    description: String,
    applied: bool,
    checksum_drift: bool
});
closed!(MigrationPage { migrations: Vec<Migration>, next_cursor: Option<String> });
closed!(OnlineSession {
    game_session_id: EnforcementId,
    session_generation: SessionGeneration,
    node_id: String
});
closed!(PlayerSummary {
    character_id: String,
    name: String,
    world_id: String,
    level: u32,
    online: bool,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    live_session: Option<OnlineSession>
});
closed!(PlayerPage { players: Vec<PlayerSummary>, next_cursor: Option<String> });
closed!(Skill {
    name: String,
    level: u32,
    progress: u16
});
closed!(Position {
    x: i32,
    y: i32,
    z: i32
});
closed!(Character { character_id: String, name: String, world_id: String, level: u32, vocation: String, skills: Vec<Skill>, position: Position, online: bool, premium: bool, guild: Option<String>, house: Option<String>, bank_balance: String, sanctions: Vec<Sanction>, last_logins: Vec<String> });
closed!(Item { instance_id: String, type_id: u32, count: String, location: String, parent_id: Option<String> });
closed!(StashBalance {
    type_id: u32,
    count: String
});
closed!(Inventory { items: Vec<Item>, stash_balances: Vec<StashBalance>, next_cursor: Option<String> });
closed!(Sanction { sanction_id: String, character_id: Option<String>, account_ref: Option<String>, kind: String, starts_at: String, expires_at: Option<String>, active: bool });
closed!(SanctionPage { sanctions: Vec<Sanction>, next_cursor: Option<String> });
closed!(LedgerEntry { ledger_id: String, request_id: String, admin_operation_id: String, operation: String, admin_id: String, risk_class: RiskClass, target: crate::Target, status: crate::Status, error_code: Option<crate::ErrorCode>, started_at: String, finished_at: String });
closed!(LedgerPage { entries: Vec<LedgerEntry>, next_cursor: Option<String> });
closed!(PolicyOperation { operation: String, min_risk_class: RiskClass, allowed_permissions: Vec<String>, worlds: Vec<String> });
closed!(PolicyView { operations: Vec<PolicyOperation> });
closed!(AgentPage { agents: Vec<Agent>, next_cursor: Option<String> });
closed!(AnalyticsMetric { query_id: String, metric_revision: String, watermark: Option<String> });
closed!(AnalyticsCatalog { metrics: Vec<AnalyticsMetric> });

// Keep the wire name, risk, and schema pair together so every catalog entry is exported.
macro_rules! operations {
    (
        $($variant:ident => ($name:literal, $phase:literal, $kind:ident, $risk:ident, $perm:literal, $params:ty, $result:ty),)+
        @staff {
            $($staff:ident => ($staff_name:literal, $staff_permission:literal)),+ $(,)?
        }
    ) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub enum Operation {
            $(#[serde(rename = $name)] $variant,)+
            $(#[serde(rename = $staff_name)] $staff),+
        }

        impl Operation {
            pub const ALL: [Self; [$(Self::$variant,)+ $(Self::$staff),+].len()] = [$(Self::$variant,)+ $(Self::$staff),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ $(Self::$staff => $staff_name),+ }
            }

            pub fn is_staff_write(self) -> bool {
                matches!(self, $(Self::$staff)|+)
            }

            pub fn phase(self) -> u8 {
                match self { $(Self::$variant => $phase,)+ $(Self::$staff => 2),+ }
            }

            pub fn kind(self) -> crate::Kind {
                match self { $(Self::$variant => crate::Kind::$kind,)+ $(Self::$staff => crate::Kind::Command),+ }
            }

            /// Base minimum. Use minimum_for_params for named queries.
            pub fn minimum(self) -> RiskClass {
                match self { $(Self::$variant => RiskClass::$risk,)+ $(Self::$staff => RiskClass::R3),+ }
            }

            pub fn permission(self) -> &'static str {
                match self { $(Self::$variant => $perm,)+ $(Self::$staff => $staff_permission),+ }
            }

            fn decode_params(self, value: &Value) -> Result<(), WireError> {
                match self { $(Self::$variant => decode::<$params>(value),)+ $(Self::$staff)|+ => serde_json::from_value::<StaffParams>(value.clone())?.validate(self), }
            }

            pub fn validate_result(self, value: &Value) -> Result<(), WireError> {
                match self {
                    $(Self::$variant => decode::<$result>(value),)+
                    $(Self::$staff)|+ => serde_json::from_value::<StaffResult>(value.clone())?.validate_for(self),
                }
            }

            pub(crate) fn insert_schemas(out: &mut std::collections::BTreeMap<String, String>) -> Result<(), WireError> {
                $(crate::schema::insert_pair::<$params, $result>(out, $name)?;)+
                economy_schemas(out)?;
                crate::schema::insert_pair::<HouseOccupancyParams, HouseOccupancyResult>(
                    out, "analytics.query.house_occupancy",
                )?;
                crate::schema::insert_pair::<PopulationParams, PopulationResult>(
                    out, "analytics.query.population",
                )?;
                crate::schema::insert_pair::<KillsByCreatureParams, KillsByCreatureResult>(
                    out, "analytics.query.kills_by_creature",
                )
            }
        }

        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(untagged)]
        pub enum OperationResult {
            $($variant($result)),+,
            PlayerInventoryV2(crate::ItemCorrectionCandidate),
            #[schemars(skip)]
            ActivityQuery(crate::ActivityResult),
            #[schemars(skip)]
            Staff(StaffResult),
        }
    };
}

operations! {
    AccountSessionRevocationStatusGet => ("account.session.revocation.status.get", 1, Query, R1, "game.account.session.revocation.read", crate::SessionRevocationStatusParams, crate::SessionRevocationStatus),
    AdminAgentList => ("admin.agent.list", 1, Query, R0, "game.ops.read", Page, AgentPage),
    AdminLedgerQuery => ("admin.ledger.query", 1, Query, R1, "game.audit.read", LedgerQuery, LedgerPage),
    AdminPolicyGet => ("admin.policy.get", 1, Query, R0, "game.ops.read", ReadParams, PolicyView),
    AnalyticsCatalog => ("analytics.catalog", 1, Query, R0, "game.analytics.read", ReadParams, AnalyticsCatalog),
    AnalyticsQuery => ("analytics.query", 2, Query, R0, "game.analytics.read", AnalyticsQueryParams, AnalyticsQueryResult),
    BazaarCustodyStatusGet => ("bazaar.custody.status.get", 3, Query, R1, "game.bazaar.custody.read", BazaarCustodyParams, BazaarCustodyStatus),
    CharacterDeletionStatusGet => ("character.deletion.status.get", 1, Query, R1, "game.player.deletion.status.read", CharacterDeletionStatusParams, CharacterDeletionStatus),
    CharacterItemCompensate => ("character.item.compensate", 3, Command, R3, "game.player.item.compensate", CompensationParams, CompensationResult),
    CharacterItemConfiscate => ("character.item.confiscate", 3, Command, R4, "game.player.item.confiscate", ConfiscationParams, ConfiscationResult),
    CharacterOutfitCorrect => ("character.outfit.correct", 3, Command, R2, "game.player.outfit.correct", crate::OutfitCorrectionParams, crate::OutfitCorrectionResult),
    CharacterRenameStaff => ("character.rename.staff", 3, Command, R3, "game.player.rename.staff", StaffRenameParams, StaffRenameResult),
    CharacterRescueTeleport => ("character.rescue.teleport", 3, Command, R3, "game.player.rescue", CharacterRescueParams, CharacterRescueResult),
    CharacterSessionDisconnect => ("character.session.disconnect", 3, Command, R3, "game.player.session.disconnect", CharacterDisconnectParams, CharacterDisconnectResult),
    CharacterTransferPlacement => ("character.transfer.placement", 2, Command, R4, "game.player.transfer.placement", PlacementParams, PlacementResult),
    DbBackupList => ("db.backup.list", 2, Query, R0, "game.db.read", BackupListParams, BackupListResult),
    DbMigrationsApply => ("db.migrations.apply", 4, Command, R4, "game.db.admin", ApplyMigrationsParams, ApplyMigrationsResult),
    DbMigrationsList => ("db.migrations.list", 1, Query, R0, "game.db.read", Page, MigrationPage),
    DbQueryRead => ("db.query.read", 3, Query, R1, "game.db.query", DbQueryReadParams, DbQueryReadResult),
    DbRestore => ("db.restore", 4, Command, R4, "game.db.admin", DatabaseRestoreParams, DatabaseRestoreResult),
    DbStatus => ("db.status", 1, Query, R0, "game.db.read", ReadParams, DatabaseStatus),
    GuildDisband => ("guild.disband", 3, Command, R3, "game.player.manage", crate::GuildDisbandParams, crate::GuildDisbandResult),
    GuildGet => ("guild.get", 3, Query, R1, "game.player.manage", crate::GuildGetParams, crate::GuildDisbandImpact),
    GuildMemberRemove => ("guild.member.remove", 3, Command, R3, "game.player.manage", crate::GuildMemberRemoveParams, crate::GuildMemberRemoveResult),
    GuildRename => ("guild.rename", 3, Command, R3, "game.player.manage", crate::GuildRenameParams, crate::GuildRenameResult),
    HouseEvict => ("house.evict", 3, Command, R3, "game.player.manage", crate::HouseModerationParams, crate::HouseModerationResult),
    HouseGet => ("house.get", 3, Query, R1, "game.player.read", crate::HouseGetParams, crate::HouseModerationImpact),
    HouseReset => ("house.reset", 3, Command, R3, "game.player.manage", crate::HouseModerationParams, crate::HouseModerationResult),
    HouseTransfer => ("house.transfer", 3, Command, R3, "game.player.manage", crate::HouseTransferParams, crate::HouseModerationResult),
    IncidentEvidenceActivityList => ("incident.evidence.activity.list", 1, Query, R1, "game.incident.evidence.read", IncidentTimelineParams, IncidentActivityPage),
    IncidentEvidenceTimelineList => ("incident.evidence.timeline.list", 1, Query, R1, "game.incident.evidence.read", IncidentTimelineParams, IncidentTimelinePage),
    MarketOfferCancel => ("market.offer.cancel", 3, Command, R2, "game.economy.moderate", crate::MarketCancelParams, crate::MarketCancelResult),
    NodeDrain => ("node.drain", 2, Command, R2, "game.node.ops", ReadParams, DrainResult),
    NodeEnroll => ("node.enroll", 4, Command, R4, "game.node.admin", NodeIdentityParams, NodeEnrollResult),
    NodeGet => ("node.get", 1, Query, R0, "game.node.read", ReadParams, Node),
    NodeList => ("node.list", 1, Query, R0, "game.node.read", Page, NodePage),
    NodeRemove => ("node.remove", 4, Command, R4, "game.node.admin", NodeIdentityParams, NodeRemoveResult),
    OpsAlertsAck => ("ops.alerts.ack", 2, Command, R2, "game.ops.write", AlertAckParams, AlertAckResult),
    OpsAlertsList => ("ops.alerts.list", 2, Query, R0, "game.ops.read", AlertsParams, AlertsResult),
    OpsLogsTail => ("ops.logs.tail", 2, Query, R1, "game.ops.logs.read", LogsParams, LogsResult),
    OpsMetricsSeries => ("ops.metrics.series", 2, Query, R0, "game.ops.read", MetricsParams, MetricsResult),
    OpsOverviewGet => ("ops.overview.get", 1, Query, R0, "game.ops.read", ReadParams, Overview),
    PlayerCharacterGet => ("player.character.get", 1, Query, R1, "game.player.read", ReadParams, Character),
    PlayerCharacterRestore => ("player.character.restore", 4, Command, R4, "game.player.value.write", CharacterRestoreParams, CharacterRestoreResult),
    PlayerGmGrant => ("player.gm.grant", 3, Command, R3, "game.staff.admin", GmGrantParams, GmGrantResult),
    PlayerInventoryGet => ("player.inventory.get", 1, Query, R1, "game.player.read", Page, Inventory),
    PlayerKick => ("player.kick", 2, Command, R2, "game.player.moderate", KickParams, KickResult),
    PlayerMessage => ("player.message", 2, Command, R2, "game.player.moderate", MessageParams, MessageResult),
    PlayerSearch => ("player.search", 1, Query, R1, "game.player.read", PlayerSearch, PlayerPage),
    PlayerStatsSet => ("player.stats.set", 3, Command, R3, "game.player.value.write", StatsSetParams, Box<StatsSetResult>),
    PlayerTeleport => ("player.teleport", 2, Command, R2, "game.player.moderate", TeleportParams, TeleportResult),
    SanctionBanAccount => ("sanction.ban.account", 2, Command, R3, "game.sanction.ban", BanParams, BanAccountResult),
    SanctionBanCharacter => ("sanction.ban.character", 2, Command, R3, "game.sanction.ban", BanParams, BanCharacterResult),
    SanctionList => ("sanction.list", 1, Query, R1, "game.sanction.read", Page, SanctionPage),
    SanctionMute => ("sanction.mute", 2, Command, R2, "game.sanction.write", MuteParams, MuteResult),
    SanctionNamelock => ("sanction.namelock", 3, Command, R3, "game.sanction.write", NamelockParams, NamelockResult),
    SanctionNotationAdd => ("sanction.notation.add", 2, Command, R2, "game.sanction.write", NotationParams, NotationResult),
    SanctionRevoke => ("sanction.revoke", 2, Command, R3, "game.sanction.ban", RevokeParams, RevokeResult),
    SanctionUnmute => ("sanction.unmute", 2, Command, R2, "game.sanction.write", UnmuteParams, UnmuteResult),
    WorldBroadcast => ("world.broadcast", 2, Command, R2, "game.world.ops", MessageParams, BroadcastResult),
    WorldBroadcastPublish => ("world.broadcast.publish", 3, Command, R3, "game.world.broadcast", BroadcastPublishParams, BroadcastPublishResult),
    WorldEventControl => ("world.event.control", 3, Command, R4, "game.world.event.control", crate::EventControlParams, crate::EventControlResult),
    WorldEventDefinitionList => ("world.event.definition.list", 1, Query, R1, "game.world.event.read", Page, crate::EventDefinitionPage),
    WorldEventInstanceList => ("world.event.instance.list", 1, Query, R1, "game.world.event.read", Page, crate::EventInstancePage),
    WorldGet => ("world.get", 1, Query, R0, "game.world.read", ReadParams, World),
    WorldList => ("world.list", 1, Query, R0, "game.world.read", Page, WorldPage),
    WorldMaintenanceControl => ("world.maintenance.control", 3, Command, R4, "game.world.maintenance.set", crate::MaintenanceParams, crate::MaintenanceResult),
    WorldMotdSet => ("world.motd.set", 2, Command, R2, "game.world.ops", MotdParams, MotdResult),
    WorldRaidSchedule => ("world.raid.schedule", 3, Command, R4, "game.world.events", crate::adm_g13::RaidScheduleParams, crate::adm_g13::RaidScheduleResult),
    WorldRaidTrigger => ("world.raid.trigger", 3, Command, R4, "game.world.events", crate::adm_g13::RaidTriggerParams, crate::adm_g13::RaidTriggerResult),
    WorldRestart => ("world.restart", 2, Command, R3, "game.world.ops", RestartParams, RestartResult),
    WorldSaveNow => ("world.save_now", 2, Command, R2, "game.world.ops", ReadParams, SaveReceipt),
    WorldSpawnCreature => ("world.spawn.creature", 3, Command, R2, "game.world.events", crate::adm_g13::CreatureSpawnParams, crate::adm_g13::CreatureSpawnResult),
    WorldStateSet => ("world.state.set", 2, Command, R3, "game.world.config", WorldStateParams, WorldStateResult),
    @staff {
        StaffBan => ("staff.ban", "game.sanction.ban"),
        StaffNamelock => ("staff.namelock", "game.sanction.ban"),
        StaffNotation => ("staff.notation", "game.sanction.write"),
        StaffUnban => ("staff.unban", "game.sanction.ban"),
        StaffWarning => ("staff.warning", "game.sanction.write"),
    }
}

fn decode<T: serde::de::DeserializeOwned>(value: &Value) -> Result<(), WireError> {
    serde_json::from_value::<T>(value.clone())?;
    Ok(())
}

impl Operation {
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.name() == name)
    }

    /// Phase 2 is published for form generation. The agent advertises only implemented executors.
    pub fn minimum_for_params(self, params: &Value) -> Result<RiskClass, WireError> {
        if self == Self::AnalyticsQuery {
            return Ok(serde_json::from_value::<AnalyticsQueryParams>(params.clone())?.minimum());
        }
        if self.is_staff_write() {
            return Ok(serde_json::from_value::<StaffParams>(params.clone())?.minimum(self));
        }
        if self == Self::CharacterItemCompensate {
            return Ok(
                serde_json::from_value::<CompensationParams>(params.clone())?.minimum_risk(),
            );
        }
        Ok(self.minimum())
    }

    pub fn is_global_read(self) -> bool {
        matches!(
            self,
            Self::AdminPolicyGet | Self::DbBackupList | Self::DbMigrationsList | Self::DbStatus
        )
    }

    pub fn is_item_correction(self) -> bool {
        matches!(
            self,
            Self::CharacterItemCompensate | Self::CharacterItemConfiscate
        )
    }

    pub fn is_sanction_write(self) -> bool {
        self.is_staff_write()
            || matches!(
                self,
                Self::SanctionBanAccount
                    | Self::SanctionBanCharacter
                    | Self::SanctionMute
                    | Self::SanctionNamelock
                    | Self::SanctionNotationAdd
                    | Self::SanctionRevoke
                    | Self::SanctionUnmute
            )
    }

    pub fn validate_target(self, target: &crate::Target) -> Result<(), WireError> {
        if self == Self::BazaarCustodyStatusGet {
            return bazaar_custody::validate_target(target);
        }
        if self == Self::CharacterRenameStaff {
            return crate::staff_rename::validate_staff_rename_target(target);
        }
        let present = |id: &Option<String>| id.as_deref().is_some_and(|s| !s.trim().is_empty());
        let valid = match self {
            Self::AccountSessionRevocationStatusGet
            | Self::WorldBroadcastPublish
            | Self::WorldEventControl
            | Self::WorldEventDefinitionList
            | Self::WorldEventInstanceList => target
                .world_id
                .as_ref()
                .is_some_and(|world| CanonicalId::try_from(world.clone()).is_ok()),
            Self::CharacterOutfitCorrect => {
                present(&target.account_ref)
                    && present(&target.character_id)
                    && present(&target.world_id)
            }
            Self::CharacterRescueTeleport => {
                [&target.world_id, &target.character_id, &target.account_ref]
                    .into_iter()
                    .all(|id| {
                        id.as_ref()
                            .is_some_and(|id| EnforcementId::try_from(id.clone()).is_ok())
                    })
                    && target.node_id.is_none()
            }
            Self::CharacterSessionDisconnect => {
                [&target.account_ref, &target.character_id, &target.world_id]
                    .into_iter()
                    .all(|id| {
                        id.as_ref()
                            .is_some_and(|s| EnforcementId::try_from(s.clone()).is_ok())
                    })
            }
            Self::PlayerGmGrant | Self::PlayerStatsSet => {
                present(&target.account_ref)
                    && present(&target.character_id)
                    && present(&target.world_id)
            }
            Self::AnalyticsQuery
            | Self::DbQueryRead
            | Self::WorldGet
            | Self::WorldMaintenanceControl
            | Self::WorldMotdSet
            | Self::WorldRaidSchedule
            | Self::WorldRaidTrigger
            | Self::WorldRestart
            | Self::WorldSaveNow
            | Self::WorldSpawnCreature
            | Self::WorldStateSet => present(&target.world_id),
            Self::CharacterDeletionStatusGet => {
                present(&target.world_id)
                    && present(&target.account_ref)
                    && present(&target.character_id)
            }
            Self::CharacterTransferPlacement => {
                present(&target.world_id)
                    && present(&target.character_id)
                    && present(&target.account_ref)
            }
            op if op.is_item_correction() => {
                present(&target.account_ref)
                    && present(&target.character_id)
                    && present(&target.world_id)
            }
            Self::GuildMemberRemove => crate::guild_moderation::valid_member_target(target),
            Self::GuildDisband
            | Self::GuildGet
            | Self::GuildRename
            | Self::HouseEvict
            | Self::HouseGet
            | Self::HouseReset
            | Self::HouseTransfer
            | Self::MarketOfferCancel => crate::market_moderation::valid_target(target),
            Self::NodeDrain | Self::NodeGet => present(&target.node_id),
            Self::NodeEnroll | Self::NodeRemove => valid_node_identity_target(target),
            Self::PlayerCharacterGet
            | Self::PlayerCharacterRestore
            | Self::PlayerInventoryGet
            | Self::PlayerKick
            | Self::PlayerMessage
            | Self::PlayerTeleport
            | Self::SanctionBanCharacter
            | Self::SanctionMute
            | Self::SanctionNamelock
            | Self::SanctionUnmute => present(&target.character_id) && present(&target.world_id),
            Self::StaffNamelock => present(&target.account_ref) && present(&target.character_id),
            Self::StaffBan
            | Self::StaffNotation
            | Self::StaffUnban
            | Self::StaffWarning
            | Self::SanctionBanAccount => present(&target.account_ref),
            Self::SanctionList | Self::SanctionNotationAdd | Self::SanctionRevoke => {
                present(&target.character_id) || present(&target.account_ref)
            }
            _ => true,
        };
        if !valid {
            return Err("required operation target missing".into());
        }
        let incompatible = match self {
            Self::PlayerGmGrant | Self::PlayerStatsSet => target.node_id.is_some(),
            op if op.is_sanction_write() || op.is_item_correction() => target.node_id.is_some(),
            Self::AccountSessionRevocationStatusGet
            | Self::WorldBroadcastPublish
            | Self::WorldEventControl
            | Self::WorldEventDefinitionList
            | Self::WorldEventInstanceList => {
                target.node_id.is_some()
                    || target.character_id.is_some()
                    || target.account_ref.is_some()
            }
            op if op.is_global_read()
                || matches!(op, Self::DbMigrationsApply | Self::DbRestore) =>
            {
                target.world_id.is_some()
                    || target.node_id.is_some()
                    || target.character_id.is_some()
                    || target.account_ref.is_some()
            }
            Self::DbQueryRead => {
                target.node_id.is_some()
                    || target.character_id.is_some()
                    || target.account_ref.is_some()
            }
            Self::NodeGet
            | Self::NodeList
            | Self::OpsOverviewGet
            | Self::WorldGet
            | Self::WorldList => {
                target.character_id.is_some()
                    || target.account_ref.is_some()
                    || (matches!(self, Self::WorldGet | Self::WorldList)
                        && target.node_id.is_some())
            }
            Self::PlayerCharacterRestore => {
                target.node_id.is_some() || target.account_ref.is_some()
            }
            Self::CharacterDeletionStatusGet
            | Self::PlayerCharacterGet
            | Self::PlayerInventoryGet
            | Self::PlayerSearch
            | Self::SanctionList => target.node_id.is_some(),
            _ => false,
        };
        if incompatible {
            return Err("incompatible operation target".into());
        }
        Ok(())
    }

    /// Payload schemas in the contract catalog. Executor support is advertised separately.
    pub fn versions(self) -> &'static [u32] {
        match self {
            Self::AdminLedgerQuery
            | Self::AnalyticsQuery
            | Self::PlayerInventoryGet
            | Self::PlayerKick => &[1, 2],
            _ => &[1],
        }
    }

    pub fn supports_version(self, version: u32) -> bool {
        self.versions().contains(&version)
    }

    pub fn validate_versioned_params(self, version: u32, value: &Value) -> Result<(), WireError> {
        if !self.supports_version(version) {
            return Err("unknown operation version".into());
        }
        if self == Self::AnalyticsQuery && version == 2 {
            return decode::<crate::ActivityQuery>(value);
        }
        if self == Self::PlayerInventoryGet && version == 2 {
            return decode::<crate::ItemCorrectionLookup>(value);
        }
        if self == Self::PlayerKick && version == 2 {
            return decode::<KickV2Params>(value);
        }
        self.validate_params(value)
    }

    pub fn minimum_for_versioned_params(
        self,
        version: u32,
        value: &Value,
    ) -> Result<RiskClass, WireError> {
        if self == Self::AnalyticsQuery && version == 2 {
            self.validate_versioned_params(version, value)?;
            return Ok(RiskClass::R0);
        }
        self.minimum_for_params(value)
    }

    pub fn validate_versioned_result(self, version: u32, value: &Value) -> Result<(), WireError> {
        if !self.supports_version(version) {
            return Err("unknown operation version".into());
        }
        if self == Self::AnalyticsQuery && version == 2 {
            return decode::<crate::ActivityResult>(value);
        }
        if self == Self::PlayerInventoryGet && version == 2 {
            return decode::<crate::ItemCorrectionCandidate>(value);
        }
        if self == Self::AdminLedgerQuery && version == 1 {
            let page: LedgerPage = serde_json::from_value(value.clone())?;
            if page
                .entries
                .iter()
                .filter_map(|entry| entry.error_code)
                .any(|code| code != code.legacy_result_code())
            {
                return Err("ledger result requires operation version 2".into());
            }
        }
        self.validate_result(value)
    }

    pub fn validate_params(self, value: &Value) -> Result<(), WireError> {
        if self == Self::CharacterOutfitCorrect {
            return serde_json::from_value::<crate::OutfitCorrectionParams>(value.clone())?
                .validate();
        }
        if self == Self::CharacterRenameStaff {
            return serde_json::from_value::<StaffRenameParams>(value.clone())?.validate();
        }
        match self {
            Self::PlayerGmGrant => GmGrantParams::decode(value.clone())
                .map(|_| ())
                .map_err(|_| "invalid GM grant params")?,
            Self::PlayerStatsSet => StatsSetParams::decode(value.clone())
                .map(|_| ())
                .map_err(|_| "invalid stats params")?,
            _ => self.decode_params(value)?,
        }
        let integer = |key| value.get(key).and_then(Value::as_u64);
        if integer("effective_at_ms")
            .zip(integer("expires_at_ms"))
            .is_some_and(|(start, end)| start >= end)
        {
            return Err("sanction expiry must follow its effective time".into());
        }
        if integer("prior_decision_revision")
            .zip(integer("decision_revision"))
            .is_some_and(|(prior, next)| prior >= next)
        {
            return Err("sanction decision revision must advance".into());
        }
        if self.phase() == 1
            && let Some(limit) = value.get("limit")
            && limit.as_u64().is_none_or(|n| n == 0 || n > 100)
        {
            return Err("limit must be 1..=100".into());
        }
        if self == Self::PlayerSearch
            && !["name_prefix", "character_id", "account_ref", "ip_hash"]
                .iter()
                .any(|k| {
                    value
                        .get(k)
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty())
                })
        {
            return Err("search filter required".into());
        }
        Ok(())
    }
}
