//! Root emergency operations against the Game-owned world admission store and ADM ledger.

mod character;
mod sanction;

pub use character::{LogoutRequest, RelocateRequest, TempleMap};
pub use sanction::{SanctionProfile, SanctionRequest};

use super::{uuid_bytes, uuid_text};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::platform_streams::enforcement_wire::{Code, EnforcementResult};
use crate::durability::{CheckoutOutcome, DurabilityRoot};
use crate::foundation::WorldId;
use oteryn_admin_contracts::{
    NodeReceipt, NodeResult, Operation, WorldState, WorldStateResult, canonical, digest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::json;
use sqlx::{Connection, PgConnection, PgTransaction};
use std::time::Duration;

const SOURCE: &str = "oteryn-game-ops";
const STATUS: &str = "offline.world.status";
const FORCE_LOGOUT: &str = "offline.character.force_logout";
const RELEASE_KICK: &str = "offline.character.kick_release";
const RELOCATE: &str = "player.position.reset";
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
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
        CheckoutOutcome::Busy(_) => return Err(Failure::NotIssued(Refusal::Busy)),
        CheckoutOutcome::Failed(_) => return Err(Failure::ReadFailed),
    };
    submit_with_context(&mut connection, request, Some(root), context.as_ref()).await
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
    let prepared = tokio::time::timeout(BUDGET, prepare(connection, request, world, root, context))
        .await
        .map_err(|_| Failure::NotIssued(Refusal::PreparationTimedOut))??;
    let (tx, receipt) = match prepared {
        Prepared::Recorded(receipt) => return Ok(receipt),
        Prepared::Commit(tx, receipt) => (tx, receipt),
    };
    match tokio::time::timeout(BUDGET, tx.commit()).await {
        Ok(Ok(())) => Ok(receipt),
        _ => Err(Failure::IssuedUnknown),
    }
}

enum Prepared<'a> {
    Recorded(Committed),
    Commit(PgTransaction<'a>, Committed),
}

async fn prepare<'a>(
    connection: &'a mut PgConnection,
    request: &WorldRequest,
    world: WorldId,
    root: Option<&DurabilityRoot>,
    context: Option<&CharacterContext<'_, '_>>,
) -> Result<Prepared<'a>, Failure> {
    let mut tx = connection.begin().await.map_err(read_failed)?;
    let world_id = uuid_text(world.as_bytes());
    let authorized: bool = sqlx::query_scalar(
        "SELECT $1 = session_user AND pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE')",
    )
    .bind(&request.operator)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_failed)?;
    require(authorized, Refusal::Forbidden)?;

    // Same per-world lock as the online writer, including receipt recovery.
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("admin-world:{world_id}"))
            .fetch_one(&mut *tx)
            .await
            .map_err(read_failed)?;
    require(locked, Refusal::Busy)?;
    let bytes = canonical(request).map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let binding = digest(request).map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    if let Some(receipt) = retained(&mut tx, request, &bytes, &binding).await? {
        return Ok(Prepared::Recorded(receipt));
    }

    let character_receipt = |id: &str, effect| CharacterReceipt {
        operation_id: request.operation_id.clone(),
        world_id: request.world_id.clone(),
        character_id: id.into(),
        effect,
    };
    let (operation, risk, status, effects, receipt) = match &request.action {
        WorldAction::Logout { request: logout } => {
            let root = root.ok_or(Failure::ReadFailed)?;
            let effect = character::logout(&mut tx, root, world, logout).await?;
            let receipt = character_receipt(&logout.character, effect);
            let operation = if logout.require_kick {
                RELEASE_KICK
            } else {
                FORCE_LOGOUT
            };
            (
                operation,
                "R2",
                "succeeded",
                json!([&receipt]),
                Committed::Character(receipt),
            )
        }
        WorldAction::Relocate {
            request: relocation,
        } => {
            let context = context.ok_or(Failure::NotIssued(Refusal::MissingTemple))?;
            let effect =
                character::relocate(&mut tx, context.seal, context.map, world, relocation).await?;
            let receipt = character_receipt(&relocation.character, effect);
            (
                RELOCATE,
                "R2",
                "succeeded",
                json!([&receipt]),
                Committed::Character(receipt),
            )
        }
        WorldAction::Sanction { decision } => {
            lock_world(&mut tx, &world_id).await?;
            let receipt = sanction::decide(&mut tx, request, decision, &binding).await?;
            let op = decision.operation();
            let risk = if decision.profile == SanctionProfile::Mute {
                "R2"
            } else {
                "R3"
            };
            let status = if receipt.result_code == Code::Ok {
                "succeeded"
            } else {
                "failed"
            };
            (
                op.name(),
                risk,
                status,
                json!([&receipt]),
                Committed::Sanction(receipt),
            )
        }
        action @ (WorldAction::Status | WorldAction::Maintenance { .. }) => {
            lock_world(&mut tx, &world_id).await?;
            let (op, risk, effects, receipt) =
                world_effect(&mut tx, request, &world_id, action).await?;
            (op, risk, "succeeded", effects, receipt)
        }
    };
    let (character, account) = match &request.action {
        WorldAction::Logout { request } => (Some(&request.character), None),
        WorldAction::Relocate { request } => (Some(&request.character), None),
        WorldAction::Sanction { decision } => {
            (decision.character.as_ref(), decision.account.as_ref())
        }
        _ => (None, None),
    };
    sqlx::query(
        "INSERT INTO admin_command_ledger(
             ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
             canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
             started_at,finished_at,agent_id)
         VALUES($1::text::uuid,$1::text::uuid,$1::text::uuid,$2,1,$3,$4,$5,$6,$7,$8,$10,$9,
                transaction_timestamp(),clock_timestamp(),$5)",
    )
    .bind(&request.operation_id)
    .bind(operation)
    .bind(&binding)
    .bind(bytes)
    .bind(SOURCE)
    .bind(&request.operator)
    .bind(risk)
    .bind(
        json!({"world_id":world_id,"node_id":null,"character_id":character,"account_ref":account}),
    )
    .bind(effects)
    .bind(status)
    .execute(&mut *tx)
    .await
    .map_err(write_failed)?;
    if let Committed::Maintenance(receipt) = &receipt {
        sqlx::query(
            "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
             VALUES($1::text::uuid,$1::text::uuid,$2,$3)",
        )
        .bind(&request.operation_id)
        .bind(&binding)
        .bind(sqlx::types::Json(receipt))
        .execute(&mut *tx)
        .await
        .map_err(write_failed)?;
    }
    if matches!(&receipt, Committed::Character(_) | Committed::Sanction(_)) {
        sqlx::query(
            "INSERT INTO admin_command_claims(operation_id,request_id,binding)
             VALUES($1::text::uuid,$1::text::uuid,$2)",
        )
        .bind(&request.operation_id)
        .bind(binding)
        .execute(&mut *tx)
        .await
        .map_err(write_failed)?;
    }
    Ok(Prepared::Commit(tx, receipt))
}

async fn lock_world(tx: &mut PgTransaction<'_>, world_id: &str) -> Result<(), Failure> {
    // Both scope assignment and admission take these relations in lexical order.
    // The runtime guard lock also excludes assignments for a previously unseen
    // Channel or Instance until this transaction ends.
    sqlx::query(
        "LOCK TABLE game_durability_admission_account_guards,
                    game_durability_admission_character_guards,
                    game_durability_admission_runtime_guards,
                    game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut **tx)
    .await
    .map_err(read_failed)?;
    sqlx::query("LOCK TABLE game_runtime_scope_assignments IN SHARE MODE NOWAIT")
        .execute(&mut **tx)
        .await
        .map_err(read_failed)?;
    let (known, held, history_valid): (bool, bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM game_runtime_scope_assignments WHERE world_id = $1::text::uuid),
                EXISTS (
                    SELECT 1 FROM game_runtime_scope_assignments a
                    WHERE a.world_id = $1::text::uuid AND a.state = 1
                      AND NOT EXISTS (
                          SELECT 1 FROM game_node_registrations n
                          JOIN game_node_registration_endings e USING (node_id)
                          WHERE n.node_id = a.holder_node_id
                            AND n.registration_revision = a.holder_registration_revision
                            AND n.state = e.state AND n.ended_at = e.ended_at
                            AND n.superseded_by IS NOT DISTINCT FROM e.superseded_by
                            AND e.ending_revision > n.registration_revision
                      )
                ), game_node_registration_history_valid()",
    )
    .bind(world_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_failed)?;
    if !history_valid {
        return Err(Failure::ReadFailed);
    }
    require(known, Refusal::UnknownWorld)?;
    require(!held, Refusal::HeldWorld)?;

    Ok(())
}

async fn world_effect(
    tx: &mut PgTransaction<'_>,
    request: &WorldRequest,
    world_id: &str,
    action: &WorldAction,
) -> Result<(&'static str, &'static str, Value, Committed), Failure> {
    let (state, revision, observed_at): (Option<String>, Option<String>, String) =
        sqlx::query_as(
            r#"SELECT a.state, a.revision::text,
                      to_char(statement_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
               FROM (SELECT $1::text::uuid AS world_id) target
               LEFT JOIN admin_world_admission a USING (world_id)"#,
        )
        .bind(world_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(read_failed)?;
    let state = match state {
        Some(state) => serde_json::from_value(json!(state)).map_err(|_| Failure::ReadFailed)?,
        None => WorldState::Open,
    };
    let report = WorldReport {
        operation_id: request.operation_id.clone(),
        world_id: world_id.to_owned(),
        state,
        revision,
        observed_at,
    };

    let effect = match action {
        WorldAction::Status => (
            STATUS,
            "R0",
            json!([{ "world_admission_observed": &report }]),
            Committed::Status(report),
        ),
        WorldAction::Maintenance {
            enabled,
            expected_revision,
        } => {
            require(
                report.revision.as_deref().unwrap_or("0") == expected_revision,
                Refusal::RevisionChanged,
            )?;
            let state = if *enabled {
                require(report.state != WorldState::Closed, Refusal::InvalidState)?;
                WorldState::Maintenance
            } else {
                require(
                    report.state == WorldState::Maintenance,
                    Refusal::InvalidState,
                )?;
                WorldState::Open
            };
            sqlx::query(
                "INSERT INTO admin_world_admission(world_id,state,revision)
                 VALUES($1::text::uuid,$2,$3::text::uuid)
                 ON CONFLICT(world_id) DO UPDATE SET state = EXCLUDED.state, revision = EXCLUDED.revision",
            )
            .bind(world_id)
            .bind(if *enabled { "maintenance" } else { "open" })
            .bind(&request.operation_id)
            .execute(&mut **tx)
            .await
            .map_err(write_failed)?;
            let result = NodeResult::WorldStateSet(WorldStateResult {
                previous_state: report.state,
                state,
                sessions_kicked: 0,
            });
            let receipt = NodeReceipt {
                ledger_id: request.operation_id.clone(),
                request_id: request.operation_id.clone(),
                operation_id: request.operation_id.clone(),
                completed_at: sqlx::query_scalar(
                    r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
                )
                .fetch_one(&mut **tx)
                .await
                .map_err(read_failed)?,
                preview: None,
                result,
            };
            (
                Operation::WorldStateSet.name(),
                "R3",
                json!([&receipt.result]),
                Committed::Maintenance(receipt),
            )
        }
        _ => return Err(Failure::NotIssued(Refusal::InvalidRequest)),
    };
    Ok(effect)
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
            WorldAction::Sanction { .. } => {
                let receipt: EnforcementResult =
                    serde_json::from_value(effects[0].clone()).map_err(|_| Failure::ReadFailed)?;
                if receipt.operation_id != request.operation_id {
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
