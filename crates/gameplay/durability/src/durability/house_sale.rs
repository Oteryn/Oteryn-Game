//! Ownership negotiations use current actor fences; receipts are never authority.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::premium_activation_latch::{PremiumGateOwner, PremiumGateTx};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::premium::PremiumStatus;
use crate::foundation::{CommandRef, RuntimeScopeRefV1};
use oteryn_gameplay_character_recovery_fence::CharacterRecoveryFenceV1;
use oteryn_protocol_oteryn::house_sale::HouseSaleRequest;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Acquire, Postgres, Transaction};
pub(in crate::durability) mod audit;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static STALL_SALE_COMMIT_RESPONSE: std::cell::Cell<bool>;
}

/// Stall the standalone Sale writer's COMMIT response after PostgreSQL accepts it.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_house_sale_stalled_commit_response<F: std::future::Future>(
    operation: F,
) -> (F::Output, bool) {
    STALL_SALE_COMMIT_RESPONSE
        .scope(std::cell::Cell::new(false), async {
            let result = operation.await;
            (
                result,
                STALL_SALE_COMMIT_RESPONSE.with(std::cell::Cell::get),
            )
        })
        .await
}

#[derive(Debug)]
pub enum HouseSaleError {
    Rejected,
    Conflict,
    ReadFailed(DurabilityError),
    Unavailable(DurabilityError),
}
impl From<DurabilityError> for HouseSaleError {
    fn from(e: DurabilityError) -> Self {
        Self::Unavailable(e)
    }
}
impl From<sqlx::Error> for HouseSaleError {
    fn from(e: sqlx::Error) -> Self {
        Self::Unavailable(e.into())
    }
}
type Result<T> = std::result::Result<T, HouseSaleError>;
#[derive(Debug, Clone, Deserialize)]
pub struct HouseSaleTerms {
    pub house: String,
    pub revision: u64,
    pub owner: String,
    pub recipient: String,
    pub transfer_state: u8,
    #[serde(rename = "due")]
    pub due_at_unix_ms: i64,
    pub price: u64,
    pub rent: u64,
    pub allowed: u8,
    pub move_out_state: u8,
}
#[derive(Debug, Clone, Deserialize)]
pub struct HouseSaleSnapshot {
    #[serde(rename = "now")]
    pub now_unix_ms: i64,
    pub rows: Vec<HouseSaleTerms>,
    pub has_more: bool,
}
#[derive(Clone)]
struct Work {
    p: Value,
    mode: &'static str,
    command: CommandRef,
}
impl DurabilityRoot {
    pub async fn house_sale_request<G: PremiumGateOwner>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        gate: Option<&G>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        request: HouseSaleRequest,
    ) -> Result<HouseSaleSnapshot> {
        if !request.valid() || command.game_session_id() != fence.game_session_id {
            return Err(HouseSaleError::Rejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseSaleError::Rejected)?;
        let mut work = sale_inspection(fence, command, request.clone());
        let inspected = run(self, None, &recovery, node, work.clone())
            .await
            .map_err(|error| match error {
                HouseSaleError::Unavailable(error) => HouseSaleError::ReadFailed(error),
                error => error,
            })?;
        if let Some(prior) = inspected.get("prior") {
            return snapshot(prior.clone());
        }
        if request.action == 0 {
            return snapshot(inspected);
        }
        work.mode = "command";
        let outcome = if matches!(request.action, 3 | 5) {
            let account = inspected
                .get("target")
                .and_then(Value::as_str)
                .ok_or(HouseSaleError::Rejected)?;
            let account = super::character_progression::uuid_text(account)?;
            let gate = gate.ok_or(HouseSaleError::Rejected)?;
            let root = self.clone();
            let node = node.clone();
            gate.with_house_recipient_premium_gate(account, move |status, tx| {
                Box::pin(async move {
                    work.p["premium_account"] = hex(&account).into();
                    work.p["premium_allowed"] =
                        (!matches!(status, PremiumStatus::NotCurrent)).into();
                    run(&root, tx, &recovery, &node, work).await
                })
            })
            .await??
        } else {
            run(self, None, &recovery, node, work).await?
        };
        snapshot(
            outcome
                .get("prior")
                .or_else(|| outcome.get("outcome"))
                .cloned()
                .ok_or(HouseSaleError::Rejected)?,
        )
    }

    /// Probe the original mutation under the same command lock as the writer.
    /// Reconnect can read the historical answer without issuing the mutation.
    pub async fn read_house_sale_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        request: HouseSaleRequest,
        loss_epoch: Option<crate::foundation::ControlLossEpochRefV1>,
    ) -> Result<Option<HouseSaleSnapshot>> {
        if request.action == 0
            || !request.valid()
            || command.game_session_id() != fence.game_session_id
        {
            return Err(HouseSaleError::Rejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseSaleError::Rejected)?;
        let work = sale_inspection(fence, command, request);
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let inspected = port(&mut tx, &node, work.mode, &work.p).await?;
                    let lost_house =
                        matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                            && loss_epoch.is_some();
                    if lost_house
                        && let Some(epoch) = loss_epoch
                        && !super::house_hireling::fence::assert_house_loss_fence(
                            &mut tx, &node, &fence, epoch,
                        )
                        .await?
                    {
                        return Ok(Err(HouseSaleError::Rejected));
                    }
                    if inspected.get("conflict").is_some() {
                        return Ok(Err(HouseSaleError::Conflict));
                    }
                    let result = if let Some(prior) = inspected.get("prior") {
                        snapshot(prior.clone()).map(Some)
                    } else if lost_house
                        || port(&mut tx, &node, "fence", &work.p).await? == Value::Bool(true)
                    {
                        Ok(None)
                    } else {
                        Err(HouseSaleError::Rejected)
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await?
    }
}
fn sale_inspection(
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    request: HouseSaleRequest,
) -> Work {
    let world_id = fence.runtime_scope.world_id();
    let channel = match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => Some(hex(channel_id.as_bytes())),
        RuntimeScopeRefV1::Instance { .. } => None,
    };
    let mut p = json!({"world":hex(world_id.as_bytes()),"channel":channel,
        "generation":fence.scope_ownership_generation.get().to_string(),"session":hex(fence.game_session_id.as_bytes()),
        "character":hex(fence.character_id.as_bytes()),"command":command.command_id().get().to_string(),
        "connection":fence.connection_generation.get().to_string(),"lease":fence.character_lease_generation.to_string(),
        "action":request.action,"house":request.house,"revision":request.expected_revision.to_string(),
        "due":request.due_at_unix_ms,"recipient":request.recipient,"price":request.price,"after":request.after_house});
    if let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope {
        p["instance"] = hex(&instance_id).into();
    }
    Work {
        p,
        mode: "inspect",
        command,
    }
}

fn snapshot(value: Value) -> Result<HouseSaleSnapshot> {
    let result: HouseSaleSnapshot =
        serde_json::from_value(value).map_err(|_| DurabilityError::InvalidStoredState)?;
    if result.now_unix_ms <= 0
        || result.rows.len() > 20
        || result.rows.windows(2).any(|w| w[0].house >= w[1].house)
        || result.rows.iter().any(|r| {
            r.revision == 0
                || r.price
                    .checked_add(r.rent)
                    .is_none_or(|v| v > 999_999_999_999)
                || r.transfer_state > 2
                || r.move_out_state > 4
                || r.allowed & !0x7e != 0
                || r.due_at_unix_ms < 0
        })
    {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    Ok(result)
}
async fn run(
    root: &DurabilityRoot,
    gate_tx: Option<&mut PremiumGateTx<'_>>,
    recovery: &CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    work: Work,
) -> Result<Value> {
    if let Some(tx) = gate_tx {
        let mut savepoint = tx.begin().await?;
        let result = execute(&mut savepoint, recovery, node, work).await?;
        savepoint.commit().await?;
        return Ok(result);
    }
    let recovery = recovery.clone();
    let node = node.clone();
    root.issue_semantic_pass_in_turn()
        .await?
        .run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                #[cfg(any(test, feature = "test-support"))]
                let sale_command = work.mode == "command";
                let result = execute(&mut tx, &recovery, &node, work).await;
                if result.is_ok() {
                    let commit = commit_semantic_transaction(tx, deadline);
                    #[cfg(any(test, feature = "test-support"))]
                    let commit = async {
                        if sale_command && STALL_SALE_COMMIT_RESPONSE.try_with(|_| ()).is_ok() {
                            let (result, stalled) =
                                super::db::with_stalled_commit_response(commit).await;
                            STALL_SALE_COMMIT_RESPONSE.with(|reached| reached.set(stalled));
                            result
                        } else {
                            commit.await
                        }
                    };
                    commit.await?;
                }
                Ok(result)
            })
        })
        .await?
}
async fn execute(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    work: Work,
) -> Result<Value> {
    assert_recovery_fence(tx, recovery).await?;
    lock_admission_relations(tx).await?;
    let value = port(tx, node, work.mode, &work.p).await?;
    if value.is_null() {
        #[cfg(test)]
        eprintln!(
            "T135 native sale refused mode={} action={}",
            work.mode, work.p["action"]
        );
        return Err(HouseSaleError::Rejected);
    }
    if value.get("conflict").is_some() {
        return Err(HouseSaleError::Conflict);
    }
    if value.get("prior").is_none() && port(tx, node, "fence", &work.p).await? != Value::Bool(true)
    {
        return Err(HouseSaleError::Rejected);
    }
    if value.get("new").and_then(Value::as_bool) == Some(true) {
        if let Some(operation) = value.get("disposition").and_then(Value::as_str) {
            super::house_disposition::write_actor_disposition_audit(tx, node, &work.p, operation)
                .await?;
        }
        if let Some(event) = value.get("event").and_then(Value::as_str) {
            audit::write(tx, node, &work.p, event).await?;
        }
    }
    if work.mode == "command" && value.get("outcome").is_some() {
        super::db::house_command_commit_issued(work.command);
    }
    Ok(value)
}
async fn port(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    mode: &str,
    p: &Value,
) -> std::result::Result<Value, DurabilityError> {
    let result: Option<Value> = sqlx::query_scalar(
        "SELECT game_house_sale_port($1,$2,encode($3,'hex')::uuid,$4::text::numeric,$5)",
    )
    .bind(mode)
    .bind(p)
    .bind(node.fact().node_id().as_bytes().as_slice())
    .bind(node.fact().registration_revision().to_string())
    .bind(node.sql_possession_secret())
    .fetch_one(&mut **tx)
    .await?;
    Ok(result.unwrap_or(Value::Null))
}
fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}
