//! Root emergency operations against the Game-owned world admission store and ADM ledger.

mod character;
mod sanction;

pub use character::{LogoutRequest, RelocateRequest, TempleMap};
pub use sanction::{SanctionProfile, SanctionRequest};

use super::{uuid_bytes, uuid_text};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::platform_streams::enforcement_wire::EnforcementResult;
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use crate::foundation::WorldId;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{NodeReceipt, NodeResult, WorldState, canonical};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection, PgTransaction};
use std::time::Duration;

const SOURCE: &str = "oteryn-game-ops";
const BUDGET: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorldAction {
    Maintenance {
        enabled: bool,
        expected_revision: String,
    },
    Status,
    Logout {
        request: LogoutRequest,
    },
    Relocate {
        request: RelocateRequest,
    },
    Sanction {
        decision: SanctionRequest,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldRequest {
    pub version: u8,
    pub operation_id: String,
    pub world_id: String,
    pub operator: String,
    pub reason: String,
    pub action: WorldAction,
}

impl WorldRequest {
    pub fn is_valid(&self) -> bool {
        self.version == 1
            && v7(&self.operation_id).is_some()
            && self.world().is_some()
            && !self.operator.is_empty()
            && self.operator.len() <= 63
            && !self.operator.chars().any(char::is_control)
            && !self.reason.trim().is_empty()
            && self.reason.len() <= 512
            && !self.reason.chars().any(char::is_control)
            && match &self.action {
                WorldAction::Status => true,
                WorldAction::Logout { request } => request.is_valid(),
                WorldAction::Relocate { request } => request.is_valid(&self.world_id),
                WorldAction::Sanction { decision } => decision.is_valid(),
                WorldAction::Maintenance {
                    expected_revision, ..
                } => expected_revision == "0" || v7(expected_revision).is_some(),
            }
    }

    fn world(&self) -> Option<WorldId> {
        v7(&self.world_id).and_then(|id| WorldId::decode(&id).ok())
    }
}

impl WorldAction {
    fn registry_operation(&self) -> Option<&'static str> {
        // These are the operation names recorded by the offline SQL writers.
        Some(match self {
            Self::Maintenance { .. } => "world.state.set",
            Self::Logout { request } if request.require_kick => "offline.character.kick_release",
            Self::Logout { .. } => "offline.character.force_logout",
            Self::Relocate { .. } => "player.position.reset",
            Self::Sanction { decision } => match (decision.profile, decision.prior.is_some()) {
                (SanctionProfile::BanCharacter, false) => "sanction.ban.character",
                (SanctionProfile::BanCharacter, true) => "sanction.revoke",
                (SanctionProfile::Mute, false) => "sanction.mute",
                (SanctionProfile::Mute, true) => "sanction.unmute",
            },
            Self::Status => return None,
        })
    }
}

fn v7(value: &str) -> Option<[u8; 16]> {
    uuid_bytes(value).filter(|id| id[6] >> 4 == 7 && id[8] >> 6 == 2 && uuid_text(id) == value)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldReport {
    pub operation_id: String,
    pub world_id: String,
    pub state: WorldState,
    pub revision: Option<String>,
    pub observed_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
pub enum CharacterEffect {
    SessionReleased {
        session_id: String,
        generation: u64,
        decided_at: i64,
    },
    TempleRelocated {
        x: i32,
        y: i32,
        floor: i16,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterReceipt {
    pub operation_id: String,
    pub world_id: String,
    pub character_id: String,
    pub effect: CharacterEffect,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Committed {
    Maintenance(NodeReceipt),
    Status(WorldReport),
    Character(CharacterReceipt),
    Sanction(EnforcementResult),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    InvalidRequest,
    Forbidden,
    Busy,
    UnknownWorld,
    HeldWorld,
    RevisionChanged,
    InvalidState,
    StaleTarget,
    MissingTemple,
    OperationConflict,
    WriteFailed,
    PreparationTimedOut,
}

#[derive(Debug)]
pub enum Failure {
    Checkout(DurabilityError),
    NotIssued(Refusal),
    ReadFailed,
    IssuedUnknown,
}

pub struct CharacterContext<'a, 's> {
    pub seal: &'a SealedCharacterRecoveryFence<'s>,
    pub map: &'a TempleMap,
}

pub async fn submit(
    root: &DurabilityRoot,
    request: &WorldRequest,
    context: Option<CharacterContext<'_, '_>>,
) -> Result<Committed, Failure> {
    let mut connection = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(connection) => connection,
        CheckoutOutcome::Busy(busy) => {
            return Err(Failure::Checkout(DurabilityError::HolderBusy(busy)));
        }
        CheckoutOutcome::Failed(error) => return Err(Failure::Checkout(error)),
    };
    let result = submit_with_context(&mut connection, request, Some(root), context.as_ref()).await;
    if matches!(result, Err(Failure::NotIssued(Refusal::MissingTemple))) {
        // The CLI needs this same single holder again after loading the map
        // and seal. Await the rollback and pool return before it can retry.
        let returned = connection
            .return_to_pool_observed_until(std::time::Instant::now() + BUDGET)
            .await;
        if !matches!(
            returned,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
        ) {
            return Err(Failure::ReadFailed);
        }
    }
    result
}

#[cfg(test)]
pub(crate) async fn submit_on(
    connection: &mut PgConnection,
    request: &WorldRequest,
) -> Result<Committed, Failure> {
    submit_with_context(connection, request, None, None).await
}

pub(crate) async fn submit_with_context(
    connection: &mut PgConnection,
    request: &WorldRequest,
    root: Option<&DurabilityRoot>,
    context: Option<&CharacterContext<'_, '_>>,
) -> Result<Committed, Failure> {
    let world = request
        .world()
        .filter(|_| request.is_valid())
        .ok_or(Failure::NotIssued(Refusal::InvalidRequest))?;
    let deadline = tokio::time::Instant::now() + BUDGET;
    let mut tx = tokio::time::timeout_at(deadline, connection.begin())
        .await
        .map_err(|_| Failure::NotIssued(Refusal::PreparationTimedOut))?
        .map_err(read_failed)?;
    let prepared =
        tokio::time::timeout_at(deadline, prepare(&mut tx, request, world, root, context))
            .await
            .unwrap_or(Err(Failure::NotIssued(Refusal::PreparationTimedOut)));
    let result = match prepared {
        Ok(Prepared::Commit(receipt)) => {
            return match tokio::time::timeout(BUDGET, tx.commit()).await {
                Ok(Ok(())) => Ok(receipt),
                _ => Err(Failure::IssuedUnknown),
            };
        }
        Ok(Prepared::Recorded(receipt)) => Ok(receipt),
        Err(error) => Err(error),
    };
    // Release the World custody and admission locks before returning a
    // refusal or a retained receipt to a caller reusing this connection.
    tokio::time::timeout(BUDGET, tx.rollback())
        .await
        .map_err(|_| Failure::ReadFailed)?
        .map_err(read_failed)?;
    result
}

enum Prepared {
    Recorded(Committed),
    Commit(Committed),
}

async fn prepare(
    tx: &mut PgTransaction<'_>,
    request: &WorldRequest,
    world: WorldId,
    root: Option<&DurabilityRoot>,
    context: Option<&CharacterContext<'_, '_>>,
) -> Result<Prepared, Failure> {
    let world_id = uuid_text(world.as_bytes());
    let authorized: bool = sqlx::query_scalar(
        "SELECT $1 = session_user
            AND pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE')
            AND (rolsuper OR NOT (
                pg_has_role(session_user, 'oteryn_game_control', 'MEMBER')
                OR pg_has_role(session_user, 'oteryn_game_runtime', 'MEMBER')
            ))
         FROM pg_catalog.pg_roles WHERE rolname = session_user",
    )
    .bind(&request.operator)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_failed)?;
    require(authorized, Refusal::Forbidden)?;

    let bytes = canonical(request).map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let hash = Sha256::digest(&bytes);
    let registry_matched = if let Some(operation) = request.action.registry_operation() {
        // The CLI uses one UUID for both roles. Its full canonical request
        // binds both the intent and the delivery.
        let reservation: String = sqlx::query_scalar(
            "SELECT public.admin_identity_reserve($1::text::uuid, $1::text::uuid, $2, $3, $4, $4)",
        )
        .bind(&request.operation_id)
        .bind(operation)
        .bind(i32::from(request.version))
        .bind(hash.as_slice())
        .fetch_one(&mut **tx)
        .await
        .map_err(read_failed)?;
        match reservation.as_str() {
            "matched" => true,
            "reserved" => false,
            "conflict" => return Err(Failure::NotIssued(Refusal::OperationConflict)),
            _ => return Err(Failure::ReadFailed),
        }
    } else {
        true // Offline status has its own audit path.
    };

    // Same per-world lock as the online writer, including receipt recovery.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{world_id}"))
            .fetch_one(&mut **tx)
            .await
            .map_err(read_failed)?;
    require(locked, Refusal::Busy)?;
    let binding = URL_SAFE_NO_PAD.encode(hash);
    if let Some(receipt) = retained(tx, request, &bytes, &binding, registry_matched).await? {
        return Ok(Prepared::Recorded(receipt));
    }

    if matches!(request.action, WorldAction::Maintenance { .. }) {
        let sqlx::types::Json(receipt) =
            sqlx::query_scalar("SELECT game_admin_offline_maintenance($1)")
                .bind(bytes)
                .fetch_one(&mut **tx)
                .await
                .map_err(maintenance_failed)?;
        return Ok(Prepared::Commit(Committed::Maintenance(receipt)));
    }

    if matches!(request.action, WorldAction::Status) {
        let sqlx::types::Json(report) = sqlx::query_scalar("SELECT game_admin_offline_status($1)")
            .bind(bytes)
            .fetch_one(&mut **tx)
            .await
            .map_err(maintenance_failed)?;
        return Ok(Prepared::Commit(Committed::Status(report)));
    }

    let character_receipt = |id: &str, effect| CharacterReceipt {
        operation_id: request.operation_id.clone(),
        world_id: request.world_id.clone(),
        character_id: id.into(),
        effect,
    };
    let receipt = match &request.action {
        WorldAction::Logout { request: logout } => {
            let root = root.ok_or(Failure::ReadFailed)?;
            let effect = character::logout(tx, root, world, logout, &bytes).await?;
            Committed::Character(character_receipt(&logout.character, effect))
        }
        WorldAction::Relocate {
            request: relocation,
        } => {
            let context = context.ok_or(Failure::NotIssued(Refusal::MissingTemple))?;
            let effect =
                character::relocate(tx, context.seal, context.map, world, relocation, &bytes)
                    .await?;
            Committed::Character(character_receipt(&relocation.character, effect))
        }
        WorldAction::Sanction { decision } => {
            Committed::Sanction(sanction::decide(tx, request, decision, bytes).await?)
        }
        WorldAction::Status | WorldAction::Maintenance { .. } => {
            return Err(Failure::NotIssued(Refusal::InvalidRequest));
        }
    };
    Ok(Prepared::Commit(receipt))
}

fn maintenance_failed(error: sqlx::Error) -> Failure {
    let refusal = match error
        .as_database_error()
        .and_then(|db| db.code())
        .as_deref()
    {
        Some("OA001") => Refusal::InvalidRequest,
        Some("OA002") => return Failure::ReadFailed,
        Some("OA003") => Refusal::UnknownWorld,
        Some("OA004") => Refusal::HeldWorld,
        Some("OA005") => Refusal::RevisionChanged,
        Some("OA006") => Refusal::InvalidState,
        Some("42501") => Refusal::Forbidden,
        _ => return write_failed(error),
    };
    Failure::NotIssued(refusal)
}

async fn retained(
    tx: &mut PgConnection,
    request: &WorldRequest,
    canonical: &[u8],
    binding: &str,
    registry_matched: bool,
) -> Result<Option<Committed>, Failure> {
    let audited: Option<(String, Vec<u8>, serde_json::Value)> = sqlx::query_as(
        "SELECT agent_id,canonical_request,effects FROM admin_command_ledger WHERE ledger_id = $1::text::uuid",
    )
    .bind(&request.operation_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(read_failed)?;
    if let Some((source, bytes, effects)) = audited {
        // A reservation made by this transaction cannot corroborate old evidence.
        require(
            registry_matched && source == SOURCE && bytes == canonical,
            Refusal::OperationConflict,
        )?;
        let receipt = match &request.action {
            WorldAction::Logout { .. } | WorldAction::Relocate { .. } => {
                let receipt: CharacterReceipt =
                    serde_json::from_value(effects[0].clone()).map_err(|_| Failure::ReadFailed)?;
                if receipt.operation_id != request.operation_id
                    || receipt.world_id != request.world_id
                {
                    return Err(Failure::ReadFailed);
                }
                Committed::Character(receipt)
            }
            WorldAction::Sanction { decision } => {
                let receipt: EnforcementResult =
                    serde_json::from_value(effects[0].clone()).map_err(|_| Failure::ReadFailed)?;
                if receipt.operation_id != request.operation_id
                    || receipt.sanction_stream_id != decision.stream
                {
                    return Err(Failure::ReadFailed);
                }
                Committed::Sanction(receipt)
            }
            WorldAction::Status => {
                let report: WorldReport =
                    serde_json::from_value(effects[0]["world_admission_observed"].clone())
                        .map_err(|_| Failure::ReadFailed)?;
                if report.operation_id != request.operation_id
                    || report.world_id != request.world_id
                {
                    return Err(Failure::ReadFailed);
                }
                Committed::Status(report)
            }
            WorldAction::Maintenance { .. } => {
                let stored: sqlx::types::Json<NodeReceipt> = sqlx::query_scalar(
                    "SELECT receipt FROM admin_node_receipts
                     WHERE operation_id = $1::text::uuid AND request_id = $1::text::uuid AND binding = $2",
                )
                .bind(&request.operation_id)
                .bind(binding)
                .fetch_one(tx)
                .await
                .map_err(read_failed)?;
                let receipt = stored.0;
                if receipt.operation_id != request.operation_id
                    || receipt.request_id != request.operation_id
                    || receipt.ledger_id != request.operation_id
                    || !matches!(receipt.result, NodeResult::WorldStateSet(_))
                {
                    return Err(Failure::ReadFailed);
                }
                Committed::Maintenance(receipt)
            }
        };
        return Ok(Some(receipt));
    }
    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_command_claims
                       WHERE operation_id=$1::text::uuid OR request_id=$1::text::uuid)",
    )
    .bind(&request.operation_id)
    .fetch_one(tx)
    .await
    .map_err(read_failed)?;
    require(!claimed, Refusal::OperationConflict)?;
    Ok(None)
}

fn require(condition: bool, refusal: Refusal) -> Result<(), Failure> {
    if condition {
        Ok(())
    } else {
        Err(Failure::NotIssued(refusal))
    }
}

fn read_failed(error: sqlx::Error) -> Failure {
    match error
        .as_database_error()
        .and_then(|db| db.code())
        .as_deref()
    {
        Some("55P03" | "40P01") => Failure::NotIssued(Refusal::Busy),
        _ => Failure::ReadFailed,
    }
}

fn write_failed(error: sqlx::Error) -> Failure {
    let refusal = match error
        .as_database_error()
        .and_then(|db| db.code())
        .as_deref()
    {
        Some("55P03" | "40P01") => Refusal::Busy,
        Some("23505") => Refusal::OperationConflict,
        _ => Refusal::WriteFailed,
    };
    Failure::NotIssued(refusal)
}
