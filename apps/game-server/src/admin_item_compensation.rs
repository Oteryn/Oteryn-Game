//! Game-owned compensation previews and transaction-local Inbox grants.

use crate::admin_item_confiscation::{
    PreviewFailure, authorize_item_delivery, authorize_item_effect, check_window, required_uuid,
};
use oteryn_admin_contracts::{
    COMPENSATE_MAX_QUANTITY, COMPENSATE_OPERATION, COMPENSATE_PERMISSION, COMPENSATE_VERSION,
    CONTRACT, CompensationCandidate, CompensationEffect, CompensationParams, CompensationPreview,
    CompensationRefusal, Effect, ErrorCode, Kind, Preview, Request, Target, digest,
};
use serde::{Deserialize, Serialize};
use sqlx::{Acquire, PgConnection, PgTransaction, Postgres, types::Uuid};
use std::time::Duration;

#[derive(Default)]
pub struct CompensationPreviewPolicy {
    pub enabled_worlds: Vec<Uuid>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CompensationFailure {
    NotIssued(ErrorCode),
    LossRefusal(CompensationRefusal),
    ReadFailed,
}

impl From<sqlx::Error> for CompensationFailure {
    fn from(_: sqlx::Error) -> Self {
        Self::ReadFailed
    }
}

impl From<PreviewFailure> for CompensationFailure {
    fn from(error: PreviewFailure) -> Self {
        match error {
            PreviewFailure::NotIssued(code) => Self::NotIssued(code),
            _ => Self::ReadFailed,
        }
    }
}

struct Subject {
    account: Uuid,
    character: Uuid,
    world: Uuid,
    loss: Uuid,
    source: Option<Uuid>,
}

impl Subject {
    fn decode(
        target: &Target,
        loss_id: &str,
        source: Option<Uuid>,
    ) -> Result<Self, CompensationFailure> {
        if target.node_id.is_some() {
            return Err(CompensationFailure::NotIssued(ErrorCode::AdmInvalidParams));
        }
        Ok(Self {
            account: required_uuid(target.account_ref.as_deref())?,
            character: required_uuid(target.character_id.as_deref())?,
            world: required_uuid(target.world_id.as_deref())?,
            loss: required_uuid(Some(loss_id))?,
            source,
        })
    }
}

struct Selection {
    subject: Subject,
    params: CompensationParams,
    approved_digest: Option<String>,
}

impl Selection {
    fn decode(request: &Request) -> Result<Self, CompensationFailure> {
        use CompensationFailure::{LossRefusal, NotIssued};
        if request.contract != CONTRACT
            || request.operation != COMPENSATE_OPERATION
            || request.operation_version != COMPENSATE_VERSION
            || request.kind != Kind::Command
            || request.target.node_id.is_some()
        {
            return Err(NotIssued(ErrorCode::AdmInvalidParams));
        }
        if request.actor.permission != COMPENSATE_PERMISSION {
            return Err(NotIssued(ErrorCode::AdmForbidden));
        }
        if request.reason.as_ref().is_none_or(|reason| {
            reason.code.trim().is_empty()
                || reason.text.trim().is_empty()
                || reason
                    .ticket_ref
                    .as_deref()
                    .is_none_or(|case| case.trim().is_empty())
        }) || request.actor.step_up_at.is_none()
            || (request.dry_run && !request.approvals.is_empty())
        {
            return Err(NotIssued(ErrorCode::AdmControlMissing));
        }

        let mut params = request.params.clone();
        let approved_digest = if request.dry_run {
            None
        } else {
            Some(
                params
                    .as_object_mut()
                    .and_then(|object| object.remove("preview_digest"))
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .ok_or(NotIssued(ErrorCode::AdmControlMissing))?,
            )
        };
        let params: CompensationParams =
            serde_json::from_value(params).map_err(|_| NotIssued(ErrorCode::AdmInvalidParams))?;
        if !(1..=COMPENSATE_MAX_QUANTITY).contains(&params.quantity) {
            return Err(LossRefusal(CompensationRefusal::QuantityLimit));
        }
        if request.risk_class < params.minimum_risk() {
            return Err(NotIssued(ErrorCode::AdmRiskClassMismatch));
        }
        let valid_revision = params.expected_loss_revision.parse::<u64>().is_ok_and(|n| {
            (1..=101).contains(&n) && n.to_string() == params.expected_loss_revision
        });
        if !valid_revision
            || params.expected_inventory_revision.len() != 64
            || !params
                .expected_inventory_revision
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || [&params.item_definition_key, &params.definition_revision]
                .iter()
                .any(|value| value.is_empty() || value.len() > 512 || value.trim() != *value)
        {
            return Err(NotIssued(ErrorCode::AdmInvalidParams));
        }
        required_uuid(Some(&params.line_id))?;
        Ok(Self {
            subject: Subject::decode(
                &request.target,
                &params.loss_id,
                Some(required_uuid(Some(&params.provenance_ref))?),
            )?,
            params,
            approved_digest,
        })
    }
}

#[derive(sqlx::FromRow, Serialize)]
#[cfg_attr(test, derive(Deserialize))]
struct Snapshot {
    source_item_id: String,
    inventory_revision: String,
    character_revision: String,
    lease_generation: Option<String>,
    in_session: bool,
    occupied: bool,
    loss_revision: String,
    remaining: i64,
    definition_key: String,
    definition_revision: String,
    content_digest: String,
    current_definition: bool,
}

async fn read_snapshot(
    tx: &mut PgConnection,
    subject: &Subject,
) -> Result<Snapshot, CompensationFailure> {
    let snapshot = sqlx::query_as(
        "SELECT game_admin_compensation_inbox_revision(r.account_id,r.character_id,r.world_id,
                    r.character_revision,coalesce(i.committed,0),coalesce(i.market_reserved,0),
                    coalesce(i.next_ordinal,1)) AS inventory_revision,
                r.character_revision::text AS character_revision,g.lease_generation::text AS lease_generation,
                l.source_item_id::text AS source_item_id,
                (g.holder_game_session_id IS NOT NULL OR EXISTS(
                    SELECT 1 FROM game_durability_reconnect_sessions s
                     WHERE s.character_id=r.character_id AND s.session_state IN(1,2)
                )) AS in_session, coalesce(i.committed,0)+coalesce(i.market_reserved,0)>=10000 AS occupied,
                l.revision::text AS loss_revision,l.remaining,l.definition_key,l.definition_revision,
                encode(l.content_digest,'hex') AS content_digest,
                game_admin_compensation_definition_current(l.world_id,l.content_digest) AS current_definition
           FROM game_admin_item_losses l
           JOIN game_character_roots r USING(character_id,account_id,world_id)
           LEFT JOIN game_durability_admission_character_guards g USING(character_id,account_id,world_id)
           LEFT JOIN LATERAL game_admin_compensation_inbox_snapshot(r.account_id,r.character_id,r.world_id) i ON true
          WHERE l.loss_id=$1 AND ($2::uuid IS NULL OR l.source_item_id=$2) AND r.account_id=$3
            AND r.character_id=$4 AND r.world_id=$5 AND r.lifecycle=1",
    )
    .bind(subject.loss)
    .bind(subject.source)
    .bind(subject.account)
    .bind(subject.character)
    .bind(subject.world)
    .fetch_optional(tx)
    .await?;
    snapshot.ok_or(CompensationFailure::LossRefusal(
        CompensationRefusal::ProvenanceUnverified,
    ))
}

/// Reads a canonical loss and its current Inbox revision for an authenticated
/// scoped read. The requested loss ID resolves to the Game-recorded source.
pub async fn read_compensation_candidate<'a>(
    source: impl Acquire<'a, Database = Postgres>,
    policy: &CompensationPreviewPolicy,
    target: &Target,
    loss_id: &str,
) -> Result<CompensationCandidate, CompensationFailure> {
    let subject = Subject::decode(target, loss_id, None)?;
    if !policy.enabled_worlds.contains(&subject.world) {
        return Err(CompensationFailure::NotIssued(
            ErrorCode::AdmUnknownOperation,
        ));
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut tx = source.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let snapshot = read_snapshot(&mut tx, &subject).await?;
        let candidate = CompensationCandidate {
            loss_id: subject.loss.to_string(),
            item_definition_key: snapshot.definition_key,
            definition_revision: snapshot.definition_revision,
            remaining_quantity: snapshot.remaining,
            provenance_ref: snapshot.source_item_id,
            expected_inventory_revision: snapshot.inventory_revision,
            expected_loss_revision: snapshot.loss_revision,
        };
        tx.rollback().await?;
        Ok(candidate)
    })
    .await
    .map_err(|_| CompensationFailure::ReadFailed)?
}

fn project(
    request: &Request,
    selection: &Selection,
    snapshot: &Snapshot,
) -> Result<CompensationPreview, CompensationFailure> {
    use CompensationFailure::{LossRefusal, NotIssued};
    let params = &selection.params;
    if snapshot.in_session || snapshot.lease_generation.is_none() {
        return Err(NotIssued(ErrorCode::AdmPreconditionFailed));
    }
    if snapshot.inventory_revision != params.expected_inventory_revision
        || snapshot.loss_revision != params.expected_loss_revision
    {
        return Err(NotIssued(ErrorCode::AdmPreviewStale));
    }
    if !snapshot.current_definition
        || snapshot.definition_key != params.item_definition_key
        || snapshot.definition_revision != params.definition_revision
    {
        return Err(LossRefusal(CompensationRefusal::InvalidItemDefinition));
    }
    let remaining_quantity = snapshot.remaining - i64::from(params.quantity);
    if remaining_quantity < 0 {
        return Err(LossRefusal(CompensationRefusal::LossAllowanceExceeded));
    }
    if snapshot.occupied {
        return Err(LossRefusal(CompensationRefusal::InventoryCapacity));
    }
    let effects = vec![
        Effect {
            aggregate: "character_inbox".into(),
            id: selection.subject.character.to_string(),
            before_revision: Some(snapshot.inventory_revision.clone()),
            after_revision: None,
        },
        Effect {
            aggregate: "item_loss_allowance".into(),
            id: selection.subject.loss.to_string(),
            before_revision: Some(snapshot.loss_revision.clone()),
            after_revision: snapshot
                .loss_revision
                .parse::<u64>()
                .ok()
                .map(|n| (n + 1).to_string()),
        },
    ];
    let digest = digest(&(
        COMPENSATE_OPERATION,
        COMPENSATE_VERSION,
        &request.actor.admin_id,
        &request.target,
        &request.reason,
        request.risk_class,
        params,
        snapshot,
        &effects,
    ))
    .map_err(|_| CompensationFailure::ReadFailed)?;
    Ok(CompensationPreview {
        loss_id: params.loss_id.clone(),
        provenance_ref: params.provenance_ref.clone(),
        definition_key: params.item_definition_key.clone(),
        definition_revision: params.definition_revision.clone(),
        quantity: params.quantity,
        remaining_quantity,
        inventory_revision: snapshot.inventory_revision.clone(),
        loss_revision: snapshot.loss_revision.clone(),
        preview: Preview { effects, digest },
    })
}

/// Reads current Game loss and Inbox revisions for a verified, scoped ADM dry run.
pub async fn preview_compensation<'a>(
    source: impl Acquire<'a, Database = Postgres>,
    policy: &CompensationPreviewPolicy,
    request: &Request,
) -> Result<CompensationPreview, CompensationFailure> {
    let selection = Selection::decode(request)?;
    if !request.dry_run || !policy.enabled_worlds.contains(&selection.subject.world) {
        return Err(CompensationFailure::NotIssued(
            ErrorCode::AdmUnknownOperation,
        ));
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut tx = source.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        check_window(&mut tx, request).await?;
        let snapshot = read_snapshot(&mut tx, &selection.subject).await?;
        let preview = project(request, &selection, &snapshot)?;
        check_window(&mut tx, request).await?;
        tx.rollback().await?;
        Ok(preview)
    })
    .await
    .map_err(|_| CompensationFailure::ReadFailed)?
}

pub(crate) async fn preview_node_compensation(
    tx: &mut PgConnection,
    request: &Request,
) -> Result<CompensationPreview, CompensationFailure> {
    let selection = Selection::decode(request)?;
    if !request.dry_run || selection.params.preview_digest.is_some() {
        return Err(CompensationFailure::NotIssued(ErrorCode::AdmInvalidParams));
    }
    check_window(tx, request).await?;
    authorize_item_effect(tx, request).await?;
    let snapshot = read_snapshot(tx, &selection.subject).await?;
    project(request, &selection, &snapshot)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EffectReply {
    Succeeded(CompensationEffect),
    Refused { error: EffectRefusal },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EffectRefusal {
    Admin(ErrorCode),
    Loss(CompensationRefusal),
}

/// Apply the previously registered delivery in the operator's transaction.
pub async fn dispatch_compensation(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    agent: &str,
) -> Result<CompensationEffect, CompensationFailure> {
    let selection = Selection::decode(request)?;
    let Some(approved_digest) = selection.approved_digest.as_deref() else {
        return Err(CompensationFailure::NotIssued(ErrorCode::AdmControlMissing));
    };
    let mut effect = tx.begin().await?;
    sqlx::query(
        "LOCK TABLE game_durability_admission_account_guards, game_durability_admission_character_guards,
                    game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut *effect)
    .await?;
    check_window(&mut effect, request).await?;
    let (issuer, binding) = authorize_item_delivery(
        &mut effect,
        request,
        agent,
        COMPENSATE_OPERATION,
        COMPENSATE_PERMISSION,
    )
    .await?;
    let snapshot = read_snapshot(&mut effect, &selection.subject).await?;
    let preview = project(request, &selection, &snapshot)?;
    let digest = oteryn_admin_contracts::EffectPreview::new(
        request,
        oteryn_admin_contracts::ItemCorrectionPreviewImpact::CharacterItemCompensate {
            projection: Box::new(preview),
        },
    )
    .and_then(|preview| preview.digest())
    .map_err(|_| CompensationFailure::ReadFailed)?;
    if digest != approved_digest {
        return Err(CompensationFailure::NotIssued(ErrorCode::AdmPreviewStale));
    }
    let sqlx::types::Json(reply): sqlx::types::Json<EffectReply> = sqlx::query_scalar(
        "SELECT game_admin_item_compensate_effect(
             $1,(q->>'admin_operation_id')::uuid,$2,(p->>'line_id')::uuid,$3,$4,$5,
             $6::text::numeric,$7,(p->>'expected_loss_revision')::bigint,p->>'expected_inventory_revision',
             (p->>'quantity')::bigint,q->>'risk_class',p->>'item_definition_key',p->>'definition_revision',
             (p->>'provenance_ref')::uuid,(q->>'expires_at')::timestamptz)
         FROM (SELECT $8::jsonb AS q, $8::jsonb->'params' AS p) AS input",
    )
    .bind(issuer).bind(binding).bind(selection.subject.account).bind(selection.subject.character)
    .bind(selection.subject.world).bind(&snapshot.lease_generation).bind(selection.subject.loss)
    .bind(sqlx::types::Json(request)).fetch_one(&mut *effect).await?;
    let result = match reply {
        EffectReply::Succeeded(result) => result,
        EffectReply::Refused {
            error: EffectRefusal::Admin(code),
        } => return Err(CompensationFailure::NotIssued(code)),
        EffectReply::Refused {
            error: EffectRefusal::Loss(code),
        } => return Err(CompensationFailure::LossRefusal(code)),
    };
    check_window(&mut effect, request).await?;
    effect.commit().await?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::RiskClass;
    use serde_json::json;

    #[tokio::test]
    async fn compensation_owner_is_disabled_in_an_unconfigured_environment()
    -> Result<(), Box<dyn std::error::Error>> {
        let request: Request = serde_json::from_str(include_str!(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json"
        ))?;
        let pool =
            sqlx::postgres::PgPoolOptions::new().connect_lazy("postgresql://127.0.0.1:1/gpo_9")?;
        let result =
            preview_compensation(&pool, &CompensationPreviewPolicy::default(), &request).await;
        assert_eq!(
            result.err(),
            Some(CompensationFailure::NotIssued(
                ErrorCode::AdmUnknownOperation
            ))
        );
        Ok(())
    }

    #[test]
    fn compensation_owner_matches_the_pinned_loss_preview() -> Result<(), Box<dyn std::error::Error>>
    {
        let request: Request = serde_json::from_str(include_str!(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json"
        ))?;
        let snapshot: Snapshot = serde_json::from_str(include_str!(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.snapshot.json"
        ))?;
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.preview.json"
        ))?;
        let selection = Selection::decode(&request).map_err(|err| format!("{err:?}"))?;
        let actual = project(&request, &selection, &snapshot).map_err(|err| format!("{err:?}"))?;
        assert_eq!(serde_json::to_value(actual)?, expected);
        Ok(())
    }

    #[test]
    fn compensation_owner_derives_risk_from_quantity_and_requires_a_case()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut request: Request = serde_json::from_str(include_str!(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json"
        ))?;
        request.operation = COMPENSATE_OPERATION.into();
        request.actor.permission = COMPENSATE_PERMISSION.into();
        request.risk_class = RiskClass::R3;
        request.params = json!({
            "expected_inventory_revision": "31db6fef1337876b8cc57cb602aee3b543a8167a0b75d995ff8b7a3d756ba7e9",
            "item_definition_key": "oteryn:item.tibia.i3031",
            "definition_revision": "tibia-i3031-r1",
            "quantity": 20,
            "provenance_ref": "12020304-0506-7008-800a-0b0c0d0e0f12",
            "line_id": "13020304-0506-7008-800a-0b0c0d0e0f13",
            "loss_id": "14020304-0506-7008-800a-0b0c0d0e0f14",
            "expected_loss_revision": "1"
        });
        assert!(Selection::decode(&request).is_ok());
        request.params["quantity"] = json!(21);
        assert_eq!(
            Selection::decode(&request).err(),
            Some(CompensationFailure::NotIssued(
                ErrorCode::AdmRiskClassMismatch
            ))
        );
        request.risk_class = RiskClass::R4;
        assert!(Selection::decode(&request).is_ok());
        request.params["quantity"] = json!(101);
        assert_eq!(
            Selection::decode(&request).err(),
            Some(CompensationFailure::LossRefusal(
                CompensationRefusal::QuantityLimit
            ))
        );
        request.params["quantity"] = json!(20);
        request.reason.as_mut().ok_or("case")?.ticket_ref = None;
        assert_eq!(
            Selection::decode(&request).err(),
            Some(CompensationFailure::NotIssued(ErrorCode::AdmControlMissing))
        );
        Ok(())
    }
}
