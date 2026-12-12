//! Root emergency operations against the Game-owned world admission store and ADM ledger.

mod character;
mod sanction;
pub mod socket;

pub use character::{LogoutRequest, RelocateRequest, TempleMap};
pub use sanction::{SanctionProfile, SanctionRequest};

use super::{uuid_bytes, uuid_text};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::platform_streams::enforcement_wire::EnforcementResult;
use crate::durability::{
    CheckoutOutcome, DurabilityError, DurabilityRoot, HolderCommitError, begin_holder_transaction,
    commit_holder_transaction_with_peer,
};
use crate::foundation::WorldId;
use oteryn_admin_contracts::{NodeReceipt, NodeResult, WorldState, canonical, digest};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgTransaction};
use std::time::Duration;

const SOURCE: &str = "oteryn-game-ops";
const TRANSACTION_BUDGET_MS: i32 = 1000;
const BUDGET: Duration = Duration::from_millis(TRANSACTION_BUDGET_MS as u64);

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
    pub deployment: String,
    pub operator: String,
    pub reason: String,
    pub action: WorldAction,
}

impl WorldRequest {
    pub fn is_valid(&self) -> bool {
        self.version == 1
            && v7(&self.operation_id).is_some()
            && self.world().is_some()
            && self
                .deployment
                .split_once(':')
                .is_some_and(|(environment, id)| {
                    matches!(environment, "test" | "staging" | "production") && v7(id).is_some()
                })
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Committed {
    Maintenance(Box<NodeReceipt>),
    Status(WorldReport),
    Character(CharacterReceipt),
    Sanction(EnforcementResult),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// The worker owns this root and retires every connection that has carried
/// an offline transaction. Only the worker's login can acquire the SQL slot.
pub struct OfflineWorldExecutor {
    root: DurabilityRoot,
}

impl OfflineWorldExecutor {
    pub fn new(root: DurabilityRoot) -> Self {
        Self { root }
    }

    pub async fn execute(
        &self,
        request: &WorldRequest,
        context: Option<CharacterContext<'_, '_>>,
        peer_closed: impl std::future::Future<Output = ()>,
    ) -> Result<Committed, Failure> {
        self.execute_when_ready(request, context, peer_closed, async { Ok(()) })
            .await
    }

    /// Acknowledge the request with a ready connection, before opening the
    /// deciding transaction or taking its slot.
    pub async fn execute_when_ready(
        &self,
        request: &WorldRequest,
        context: Option<CharacterContext<'_, '_>>,
        peer_closed: impl std::future::Future<Output = ()>,
        accept: impl std::future::Future<Output = std::io::Result<()>>,
    ) -> Result<Committed, Failure> {
        self.root
            .maintain_ready_once()
            .await
            .map_err(Failure::Checkout)?;
        let mut connection = match self.root.checkout_ready().checkout_outcome() {
            CheckoutOutcome::Acquired(connection) => connection,
            CheckoutOutcome::Busy(busy) => {
                return Err(Failure::Checkout(DurabilityError::HolderBusy(busy)));
            }
            CheckoutOutcome::Failed(error) => return Err(Failure::Checkout(error)),
        };
        connection.close_on_drop();
        let result = match accept.await {
            Ok(()) => {
                Self::execute_on(
                    &mut connection,
                    request,
                    Some(&self.root),
                    context.as_ref(),
                    peer_closed,
                )
                .await
            }
            Err(_) => Err(Failure::ReadFailed),
        };
        let _closed = tokio::time::timeout(BUDGET, connection.close()).await;
        self.root.request_ready();
        result
    }

    async fn execute_on(
        connection: &mut PgConnection,
        request: &WorldRequest,
        root: Option<&DurabilityRoot>,
        context: Option<&CharacterContext<'_, '_>>,
        peer_closed: impl std::future::Future<Output = ()>,
    ) -> Result<Committed, Failure> {
        let world = request
            .world()
            .filter(|_| request.is_valid())
            .ok_or(Failure::NotIssued(Refusal::InvalidRequest))?;
        let deadline = tokio::time::Instant::now() + BUDGET;
        tokio::pin!(peer_closed);
        let setup = begin_holder_transaction(
            connection,
            deadline,
            Some("BEGIN ISOLATION LEVEL READ COMMITTED"),
        );
        let mut tx = tokio::select! {
            biased;
            () = &mut peer_closed => return Err(Failure::ReadFailed),
            result = tokio::time::timeout_at(deadline, setup) => {
                result.map_err(|_| Failure::NotIssued(Refusal::PreparationTimedOut))?
                    .map_err(|error| match error {
                        DurabilityError::RootPassDeadlineExceeded => Failure::NotIssued(Refusal::PreparationTimedOut),
                        DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement) => {
                            Failure::NotIssued(Refusal::Busy)
                        }
                        _ => Failure::ReadFailed,
                    })?
            }
        };
        let staged = prepare(&mut tx, request, world, root, context);
        let prepared = tokio::select! {
            biased;
            () = &mut peer_closed => Err(Failure::ReadFailed),
            result = tokio::time::timeout_at(deadline, staged) => {
                result.unwrap_or(Err(Failure::NotIssued(Refusal::PreparationTimedOut)))
            }
        };
        let result = match prepared {
            Ok(Prepared::Commit(receipt)) => {
                return commit_holder_transaction_with_peer(tx, deadline, &mut peer_closed)
                    .await
                    .map(|()| receipt)
                    .map_err(|error| match error {
                        HolderCommitError::BeforeCommit(
                            DurabilityError::RootPassDeadlineExceeded
                            | DurabilityError::CommitTransactionTimeout,
                        ) => Failure::NotIssued(Refusal::PreparationTimedOut),
                        HolderCommitError::BeforeCommit(_) => Failure::ReadFailed,
                        HolderCommitError::Commit(error) => commit_failure(error),
                        HolderCommitError::OutcomeUnknown => Failure::IssuedUnknown,
                    });
            }
            Ok(Prepared::Recorded(receipt)) => Ok(receipt),
            Err(error) => Err(error),
        };
        match tokio::time::timeout_at(deadline, tx.rollback()).await {
            Ok(Ok(())) => result,
            _ if matches!(
                &result,
                Err(Failure::NotIssued(Refusal::PreparationTimedOut))
            ) =>
            {
                result
            }
            _ => Err(Failure::ReadFailed),
        }
    }
}

fn commit_failure(error: sqlx::Error) -> Failure {
    match error
        .as_database_error()
        .and_then(|db| db.code())
        .as_deref()
    {
        Some("40001" | "40P01") => Failure::NotIssued(Refusal::Busy),
        Some("23502" | "23503" | "23505" | "23514" | "23P01") => {
            Failure::NotIssued(Refusal::WriteFailed)
        }
        _ => Failure::IssuedUnknown,
    }
}

#[cfg(test)]
pub(crate) async fn submit_on(
    connection: &mut PgConnection,
    request: &WorldRequest,
) -> Result<Committed, Failure> {
    submit_with_context(connection, request, None, None).await
}

#[cfg(test)]
pub(crate) async fn submit_with_context(
    connection: &mut PgConnection,
    request: &WorldRequest,
    root: Option<&DurabilityRoot>,
    context: Option<&CharacterContext<'_, '_>>,
) -> Result<Committed, Failure> {
    OfflineWorldExecutor::execute_on(connection, request, root, context, std::future::pending())
        .await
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
    let bytes = canonical(request).map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    sqlx::query("SELECT public.game_admin_offline_request($1)")
        .bind(&bytes)
        .execute(&mut **tx)
        .await
        .map_err(maintenance_failed)?;

    sqlx::query("SELECT public.game_admin_offline_lock_executor_slot()")
        .execute(&mut **tx)
        .await
        .map_err(maintenance_failed)?;

    // Same per-world lock as the online writer, including receipt recovery.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{world_id}"))
            .fetch_one(&mut **tx)
            .await
            .map_err(read_failed)?;
    require(locked, Refusal::Busy)?;
    let binding = digest(request).map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    if let Some(receipt) = retained(tx, request, &bytes, &binding).await? {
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
) -> Result<Option<Committed>, Failure> {
    let audited: Option<(String, Vec<u8>, serde_json::Value)> = sqlx::query_as(
        "SELECT agent_id,canonical_request,effects FROM admin_command_ledger WHERE ledger_id = $1::text::uuid",
    )
    .bind(&request.operation_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(read_failed)?;
    if let Some((source, bytes, effects)) = audited {
        require(
            source == SOURCE && bytes == canonical,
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
                let stored: sqlx::types::Json<Box<NodeReceipt>> = sqlx::query_scalar(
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
        Some("25P04") => Failure::NotIssued(Refusal::PreparationTimedOut),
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
        Some("25P04") => Refusal::PreparationTimedOut,
        Some("23505") => Refusal::OperationConflict,
        _ => Refusal::WriteFailed,
    };
    Failure::NotIssued(refusal)
}
