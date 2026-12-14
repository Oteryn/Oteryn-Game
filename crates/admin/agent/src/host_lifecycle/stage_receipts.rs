//! Read deferred Game stages for the host transition owner. Never close or
//! reissue a Game stage from the host. The current runtime owner still has
//! to prove that the observed drain/save state remains valid.

use oteryn_admin_contracts::{EffectJobPlan, ErrorCode};
use oteryn_gameplay_durability::admin_effects::{EffectStageExecution, read_effect_stage};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

#[derive(Debug)]
pub enum StageRead {
    NotIssued(RefusedStage),
    ReadFailed,
    IssuedUnknown,
    Committed(CommittedStage),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommittedStage {
    pub stage_id: Uuid,
    pub authorization_revision: u64,
    pub ledger_id: Uuid,
    pub completed_at: String,
    pub result: Value,
    pub authority_revision: u64,
    pub approval_id: Option<String>,
    pub approval_revision: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefusedStage {
    pub stage_id: Uuid,
    pub authorization_revision: u64,
    pub ledger_id: Uuid,
    pub completed_at: String,
    pub code: ErrorCode,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum CutStatus {
    IssuedUnknown,
    Refused,
    Committed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageCut {
    status: CutStatus,
    receipt: Option<Value>,
    original_agent_id: String,
    original_owner_epoch: u64,
    current_agent_id: String,
    current_owner_epoch: u64,
    plan_digest: String,
}

/// Resolve a receipt from the Game control pool against the immutable plan.
/// Pass the plan and owner identity from their authenticated Game sources.
pub async fn read_runtime_stage(
    control: &PgPool,
    plan: &EffectJobPlan,
    execution: &EffectStageExecution<'_>,
    deadline: Instant,
) -> StageRead {
    let Ok(plan_digest) = plan.digest() else {
        return StageRead::ReadFailed;
    };
    if !plan
        .stages
        .iter()
        .any(|stage| stage.stage_id == execution.stage_id && stage.operation == execution.operation)
    {
        return StageRead::ReadFailed;
    }
    let cut = timeout_at(deadline, async {
        let mut transaction = control.begin().await?;
        let cut = read_effect_stage(&mut transaction, execution, &plan_digest, false).await?;
        transaction.commit().await?;
        Ok::<_, sqlx::Error>(cut)
    })
    .await;
    match cut {
        Ok(Ok(Some(cut))) => validate_cut(cut, execution, &plan_digest),
        Ok(Ok(None)) => StageRead::IssuedUnknown,
        Ok(Err(_)) | Err(_) => StageRead::ReadFailed,
    }
}

fn validate_cut(cut: Value, execution: &EffectStageExecution<'_>, plan_digest: &str) -> StageRead {
    let Ok(cut) = serde_json::from_value::<StageCut>(cut) else {
        return StageRead::ReadFailed;
    };
    let matches = |stage: Uuid, revision: u64, completed_at: &str| {
        execution.stage_id == stage.to_string()
            && u64::try_from(execution.authorization_revision) == Ok(revision)
            && crate::policy::timestamp(completed_at).is_some()
    };
    if cut.plan_digest != plan_digest
        || cut.current_agent_id != execution.agent_id
        || u64::try_from(execution.owner_epoch) != Ok(cut.current_owner_epoch)
        || cut.original_agent_id.is_empty()
        || cut.original_owner_epoch == 0
        || cut.original_owner_epoch > cut.current_owner_epoch
    {
        return StageRead::ReadFailed;
    }
    match (cut.status, cut.receipt) {
        (CutStatus::IssuedUnknown, None) => StageRead::IssuedUnknown,
        (CutStatus::Refused, Some(receipt)) => serde_json::from_value::<RefusedStage>(receipt)
            .ok()
            .filter(|receipt| {
                matches(
                    receipt.stage_id,
                    receipt.authorization_revision,
                    &receipt.completed_at,
                )
            })
            .map_or(StageRead::ReadFailed, StageRead::NotIssued),
        (CutStatus::Committed, Some(receipt)) => serde_json::from_value::<CommittedStage>(receipt)
            .ok()
            .filter(|receipt| {
                matches(
                    receipt.stage_id,
                    receipt.authorization_revision,
                    &receipt.completed_at,
                ) && receipt.authority_revision > 0
                    && receipt.result.is_object()
                    && receipt.approval_id.is_some() == receipt.approval_revision.is_some()
            })
            .map_or(StageRead::ReadFailed, StageRead::Committed),
        _ => StageRead::ReadFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deferred_stage_read_does_not_reuse_a_receipt_from_another_revision_or_plan() {
        let stage = Uuid::now_v7();
        let stage_text = stage.to_string();
        let execution = EffectStageExecution {
            stage_id: &stage_text,
            authorization_revision: 2,
            agent_id: "current-maintenance-owner",
            owner_epoch: 3,
            operation: "game.node.drain",
            observed_revision_digest: "current-revisions",
        };
        let cut = |revision, plan_digest| {
            json!({
                "status": "committed",
                "original_agent_id": "original-maintenance-owner",
                "original_owner_epoch": 2,
                "current_agent_id": execution.agent_id,
                "current_owner_epoch": execution.owner_epoch,
                "plan_digest": plan_digest,
                "receipt": {
                    "stage_id": stage,
                    "authorization_revision": revision,
                    "ledger_id": Uuid::now_v7(),
                    "completed_at": "2026-12-07T10:00:00Z",
                    "result": {"sessions_remaining":0},
                    "authority_revision": 10,
                    "approval_id": "test-approval",
                    "approval_revision": 4
                }
            })
        };
        assert!(matches!(
            validate_cut(cut(2, "approved-plan"), &execution, "approved-plan"),
            StageRead::Committed(_)
        ));
        assert!(matches!(
            validate_cut(cut(1, "approved-plan"), &execution, "approved-plan"),
            StageRead::ReadFailed
        ));
        assert!(matches!(
            validate_cut(cut(2, "other-plan"), &execution, "approved-plan"),
            StageRead::ReadFailed
        ));
    }
}
