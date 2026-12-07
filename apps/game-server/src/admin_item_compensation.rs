//! Game-owned compensation previews and transaction-local Inbox grants.

use crate::admin_item_confiscation::{PreviewFailure, check_window, required_uuid};
use oteryn_admin_contracts::{
    COMPENSATE_MAX_QUANTITY, COMPENSATE_OPERATION, COMPENSATE_PERMISSION, COMPENSATE_VERSION,
    CONTRACT, CompensationEffect, CompensationParams, CompensationPreview, CompensationRefusal,
    Effect, ErrorCode, Kind, Preview, Request, RiskClass, digest,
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

struct Selection {
    account: Uuid,
    character: Uuid,
    world: Uuid,
    loss: Uuid,
    source: Uuid,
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
            account: required_uuid(request.target.account_ref.as_deref())?,
            character: required_uuid(request.target.character_id.as_deref())?,
            world: required_uuid(request.target.world_id.as_deref())?,
            loss: required_uuid(Some(&params.loss_id))?,
            source: required_uuid(Some(&params.provenance_ref))?,
            params,
            approved_digest,
        })
    }
}

#[derive(sqlx::FromRow, Serialize)]
struct Snapshot {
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
    selection: &Selection,
) -> Result<Snapshot, CompensationFailure> {
    let snapshot = sqlx::query_as(
        "SELECT game_admin_compensation_inbox_revision(r.account_id,r.character_id,r.world_id,
                    r.character_revision,coalesce(i.committed,0),coalesce(i.market_reserved,0),
                    coalesce(i.next_ordinal,1)) AS inventory_revision,
                r.character_revision::text AS character_revision,g.lease_generation::text AS lease_generation,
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
           LEFT JOIN game_character_inbox_counters i USING(character_id)
          WHERE l.loss_id=$1 AND l.source_item_id=$2 AND r.account_id=$3
            AND r.character_id=$4 AND r.world_id=$5 AND r.lifecycle=1",
    )
    .bind(selection.loss)
    .bind(selection.source)
    .bind(selection.account)
    .bind(selection.character)
    .bind(selection.world)
    .fetch_optional(tx)
    .await?;
    snapshot.ok_or(CompensationFailure::LossRefusal(
        CompensationRefusal::ProvenanceUnverified,
    ))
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
            id: selection.character.to_string(),
            before_revision: Some(snapshot.inventory_revision.clone()),
            after_revision: None,
        },
        Effect {
            aggregate: "item_loss_allowance".into(),
            id: selection.loss.to_string(),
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
    if !request.dry_run || !policy.enabled_worlds.contains(&selection.world) {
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
        let snapshot = read_snapshot(&mut tx, &selection).await?;
        let preview = project(request, &selection, &snapshot)?;
        check_window(&mut tx, request).await?;
        tx.rollback().await?;
        Ok(preview)
    })
    .await
    .map_err(|_| CompensationFailure::ReadFailed)?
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

/// Stages the grant in the dispatcher's authorized ledger transaction. The
/// operation still depends on the GPO-0 commit fence and shared receipt writer.
pub async fn stage_compensation(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    issuer: &str,
    intent_digest: &str,
) -> Result<CompensationEffect, CompensationFailure> {
    let selection = Selection::decode(request)?;
    let Some(approved_digest) = selection.approved_digest.as_deref() else {
        return Err(CompensationFailure::NotIssued(ErrorCode::AdmControlMissing));
    };
    let mut effect = tx.begin().await?;
    check_window(&mut effect, request).await?;
    let snapshot = read_snapshot(&mut effect, &selection).await?;
    let preview = project(request, &selection, &snapshot)?;
    if preview.preview.digest != approved_digest {
        return Err(CompensationFailure::NotIssued(ErrorCode::AdmPreviewStale));
    }
    let params = &selection.params;
    let risk = match request.risk_class {
        RiskClass::R4 => "R4",
        _ => "R3",
    };
    let sqlx::types::Json(reply): sqlx::types::Json<EffectReply> = sqlx::query_scalar(
        "SELECT game_admin_item_compensate_effect(
           $1,$2,$3,$4,$5,$6,$7::text::numeric,$8,$9::text::bigint,$10,$11,$12,$13,$14,$15,$16::text::timestamptz
         )",
    )
    .bind(issuer)
    .bind(required_uuid(Some(&request.admin_operation_id))?)
    .bind(intent_digest)
    .bind(selection.account)
    .bind(selection.character)
    .bind(selection.world)
    .bind(&snapshot.lease_generation)
    .bind(selection.loss)
    .bind(&params.expected_loss_revision)
    .bind(&params.expected_inventory_revision)
    .bind(i64::from(params.quantity))
    .bind(risk)
    .bind(&params.item_definition_key)
    .bind(&params.definition_revision)
    .bind(selection.source)
    .bind(&request.expires_at)
    .fetch_one(&mut *effect)
    .await?;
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
