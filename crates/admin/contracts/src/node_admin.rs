//! Local GameNode control protocol. ADM-01 authentication and policy run on the agent.
use crate::adm_g10::{GmGrantParams, NodeGmGrantResult, NodeStatsSetResult, StatsSetParams};
use crate::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A single length-prefixed JSON frame on each connection.
pub const NODE_ADMIN_MAX_FRAME: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeAdminRequest {
    pub agent_id: String,
    pub request: Request,
}

/// Bind node receipts and agent preflight to the same signed request fields.
pub fn node_command_binding(request: &Request) -> Result<String, WireError> {
    if request.operation == Operation::CharacterRenameStaff.name() {
        return serde_json::from_value::<StaffRenameParams>(request.params.clone())?
            .binding(request);
    }
    if request.operation == CHARACTER_RESCUE {
        return crate::character_rescue::receipt_binding(request);
    }
    if request.operation == Operation::CharacterSessionDisconnect.name() {
        return crate::character_disconnect::command_binding(request);
    }
    digest(&(
        &request.operation,
        request.operation_version,
        request.dry_run,
        &request.target,
        &request.actor.admin_id,
        &request.params,
    ))
}

fn node_body<T, R: From<T>>(value: T) -> R {
    R::from(value)
}

macro_rules! commands {
    ($($variant:ident($name:literal): $params:ty => $result:ty),+ $(,)?) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "operation", content = "params", deny_unknown_fields)]
        pub enum NodeCommand { $(#[serde(rename = $name)] $variant($params)),+ }

        impl NodeCommand {
            pub const OPERATIONS: &[Operation] = &[$(Operation::$variant),+];

            pub fn decode(request: &Request) -> Result<Self, ErrorCode> {
                let op = Operation::parse(&request.operation).ok_or(ErrorCode::AdmUnknownOperation)?;
                if request.contract != CONTRACT || request.kind != Kind::Command
                    || !op.supports_version(request.operation_version) || !Self::OPERATIONS.contains(&op)
                {
                    return Err(ErrorCode::AdmUnknownOperation);
                }
                op.validate_target(&request.target).map_err(|_| ErrorCode::AdmInvalidParams)?;
                op.validate_versioned_params(request.operation_version, &request.params)
                    .map_err(|_| ErrorCode::AdmInvalidParams)?;
                if matches!(op, Operation::WorldRaidSchedule | Operation::WorldRaidTrigger | Operation::WorldSpawnCreature) {
                    crate::adm_g13::Command::decode(request)?;
                }
                if op == Operation::CharacterOutfitCorrect { crate::gpo_8::validate_controls(request)?; }
                let decoded = match op {
                    $(Operation::$variant => serde_json::from_value::<$params>(request.params.clone())
                        .map(Self::$variant),)+
                    _ => return Err(ErrorCode::AdmUnknownOperation),
                };
                decoded.map_err(|_| ErrorCode::AdmInvalidParams)
            }
        }

        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "operation", content = "result", deny_unknown_fields)]
        pub enum NodeResult { $(#[serde(rename = $name)] $variant($result)),+ }

        impl NodeResult {
            pub fn operation(&self) -> Operation {
                match self { $(Self::$variant(_) => Operation::$variant),+ }
            }
        }

        impl From<NodeResult> for OperationResult {
            fn from(result: NodeResult) -> Self {
                match result { $(NodeResult::$variant(value) => Self::$variant(node_body(value))),+ }
            }
        }
    };
}

commands! {
    CharacterItemCompensate("character.item.compensate"): CompensationParams => CompensationResult,
    CharacterItemConfiscate("character.item.confiscate"): ConfiscationParams => ConfiscationResult,
    CharacterOutfitCorrect("character.outfit.correct"): OutfitCorrectionParams => OutfitCorrectionResult,
    CharacterRenameStaff("character.rename.staff"): StaffRenameParams => StaffRenameResult,
    CharacterRescueTeleport("character.rescue.teleport"): CharacterRescueParams => CharacterRescueResult,
    CharacterSessionDisconnect("character.session.disconnect"): CharacterDisconnectParams => CharacterDisconnectResult,
    CharacterTransferPlacement("character.transfer.placement"): Box<PlacementParams> => PlacementResult,
    GuildDisband("guild.disband"): GuildDisbandParams => GuildDisbandResult,
    GuildMemberRemove("guild.member.remove"): GuildMemberRemoveParams => GuildMemberRemoveResult,
    GuildRename("guild.rename"): GuildRenameParams => GuildRenameResult,
    HouseEvict("house.evict"): HouseModerationParams => HouseModerationResult,
    HouseReset("house.reset"): HouseModerationParams => HouseModerationResult,
    HouseTransfer("house.transfer"): HouseTransferParams => HouseModerationResult,
    MarketOfferCancel("market.offer.cancel"): MarketCancelParams => MarketCancelResult,
    NodeDrain("node.drain"): ReadParams => DrainResult,
    PlayerGmGrant("player.gm.grant"): GmGrantParams => NodeGmGrantResult,
    PlayerKick("player.kick"): KickParams => KickResult,
    PlayerMessage("player.message"): MessageParams => MessageResult,
    PlayerStatsSet("player.stats.set"): Box<StatsSetParams> => Box<NodeStatsSetResult>,
    PlayerTeleport("player.teleport"): TeleportParams => TeleportResult,
    WorldBroadcast("world.broadcast"): MessageParams => BroadcastResult,
    WorldBroadcastPublish("world.broadcast.publish"): BroadcastPublishParams => BroadcastPublishResult,
    WorldEventControl("world.event.control"): EventControlParams => EventControlResult,
    WorldMaintenanceControl("world.maintenance.control"): MaintenanceParams => MaintenanceResult,
    WorldMotdSet("world.motd.set"): MotdParams => MotdResult,
    WorldRaidSchedule("world.raid.schedule"): adm_g13::RaidScheduleParams => adm_g13::RaidScheduleResult,
    WorldRaidTrigger("world.raid.trigger"): adm_g13::RaidTriggerParams => adm_g13::RaidTriggerResult,
    WorldRestart("world.restart"): RestartParams => RestartResult,
    WorldSaveNow("world.save_now"): ReadParams => SaveReceipt,
    WorldSpawnCreature("world.spawn.creature"): adm_g13::CreatureSpawnParams => adm_g13::CreatureSpawnResult,
    WorldStateSet("world.state.set"): WorldStateParams => WorldStateResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeReceipt {
    pub ledger_id: String,
    pub request_id: String,
    pub operation_id: String,
    pub completed_at: String,
    pub preview: Option<Preview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_revision: Option<String>,
    pub result: NodeResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeAdminReply {
    CharacterDisconnectPending,
    CharacterDisconnectPreview {
        preview: Preview,
    },
    Completed {
        receipt: Box<NodeReceipt>,
    },
    IssuedUnknown,
    KickPreview {
        result: KickResult,
        preview: Preview,
    },
    MarketCancelPreview {
        receipt: Box<MarketCancelPreviewReceipt>,
    },
    NotIssued {
        code: ErrorCode,
    },
    ReadFailed,
}

/// Operations with a runtime owner wired on this build.
pub const ACTIVE_NODE_OPERATIONS: &[Operation] = &[
    Operation::CharacterOutfitCorrect,
    Operation::CharacterRenameStaff,
    Operation::CharacterRescueTeleport,
    Operation::CharacterSessionDisconnect,
    Operation::GuildDisband,
    Operation::GuildMemberRemove,
    Operation::GuildRename,
    Operation::HouseEvict,
    Operation::HouseReset,
    Operation::HouseTransfer,
    Operation::MarketOfferCancel,
    Operation::NodeDrain,
    Operation::PlayerGmGrant,
    Operation::PlayerKick,
    Operation::PlayerMessage,
    Operation::WorldBroadcast,
    Operation::WorldEventControl,
    Operation::WorldMaintenanceControl,
    Operation::WorldRaidSchedule,
    Operation::WorldRaidTrigger,
    Operation::WorldSaveNow,
    Operation::WorldSpawnCreature,
    Operation::WorldStateSet,
];

pub const OFFLINE_CHARACTER_OPERATIONS: &[Operation] = &[
    Operation::CharacterItemCompensate,
    Operation::CharacterItemConfiscate,
    Operation::CharacterTransferPlacement,
    Operation::PlayerStatsSet,
];
