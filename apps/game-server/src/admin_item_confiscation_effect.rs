//! Transaction-local confiscation effect. The dispatcher owns the effect fence
//! and the outer transaction containing the shared ledger and receipt.

use super::*;
use sqlx::PgTransaction;

pub use oteryn_admin_contracts::ConfiscationEffect;

/// Apply the previously registered delivery in the operator's transaction.
pub async fn dispatch_confiscation(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    agent: &str,
) -> Result<ConfiscationEffect, PreviewFailure> {
    if request.contract != CONTRACT
        || request.operation != CONFISCATE_OPERATION
        || request.operation_version != CONFISCATE_VERSION
        || request.kind != Kind::Command
        || request.dry_run
        || request.target.node_id.is_some()
    {
        return Err(PreviewFailure::NotIssued(E::AdmInvalidParams));
    }

    if request.actor.permission != CONFISCATE_PERMISSION || request.risk_class != RiskClass::R4 {
        return Err(PreviewFailure::NotIssued(E::AdmForbidden));
    }
    let mut params = request.params.clone();
    let preview_digest = params
        .as_object_mut()
        .and_then(|object| object.remove("preview_digest"))
        .ok_or(PreviewFailure::NotIssued(E::AdmControlMissing))?;
    let params = ConfiscationParams::decode(&params).map_err(PreviewFailure::NotIssued)?;
    let (account, character, world) = (
        required_uuid(request.target.account_ref.as_deref())?,
        required_uuid(request.target.character_id.as_deref())?,
        required_uuid(request.target.world_id.as_deref())?,
    );
    required_uuid(Some(&request.admin_operation_id))?;
    let item = required_uuid(Some(&params.item_instance_id))?;
    required_uuid(Some(&params.line_id))?;

    // Keep the write and all its checks inside a savepoint in the enclosing
    // ledger transaction. A refusal never leaves a pending domain write.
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
        CONFISCATE_OPERATION,
        CONFISCATE_PERMISSION,
    )
    .await?;
    let character_locked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_roots WHERE character_id=$1 FOR UPDATE)",
    )
    .bind(character)
    .fetch_one(&mut *effect)
    .await?;
    if !character_locked {
        return Err(PreviewFailure::NotIssued(E::AdmTargetNotFound));
    }
    let _: Vec<Uuid> = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_instances i
          WHERE i.item_instance_id IN (
             SELECT b.item_instance_id FROM game_item_container_slots b
              WHERE b.character_id=$1 AND b.world_id=$2
             UNION ALL
             SELECT e.item_instance_id FROM game_item_container_slots b
               JOIN game_item_container_entries e ON e.parent_item_instance_id=b.item_instance_id
                 AND e.character_id=b.character_id AND e.world_id=b.world_id
              WHERE b.character_id=$1 AND b.world_id=$2
          ) ORDER BY i.item_instance_id LIMIT $3 FOR UPDATE OF i",
    )
    .bind(character)
    .bind(world)
    .bind(MAX_DIRECT_ENTRIES + 2)
    .fetch_all(&mut *effect)
    .await?;
    check_window(&mut effect, request).await?;
    let (owner, mut entries) =
        load_backpack(&mut effect, (account, character, world), item).await?;
    let preview = plan_confiscation(request, character, params, &owner, &entries)?;
    let digest = oteryn_admin_contracts::EffectPreview::new(
        request,
        oteryn_admin_contracts::ItemCorrectionPreviewImpact::CharacterItemConfiscate {
            projection: Box::new(preview.clone()),
        },
    )
    .and_then(|preview| preview.digest())
    .map_err(|_| PreviewFailure::ReadFailed)?;
    if preview_digest.as_str() != Some(digest.as_str()) {
        return Err(PreviewFailure::NotIssued(E::AdmPreviewStale));
    }
    let Some(index) = entries
        .iter()
        .position(|entry| entry.item == preview.item_instance_id)
    else {
        return Err(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch));
    };
    let entry = entries.remove(index);
    let inventory_revision = inventory_revision(&request.target, &owner, &entries)?;

    let returned: String = sqlx::query_scalar(
        "SELECT game_admin_item_confiscate_effect(
             $1,(q->>'admin_operation_id')::uuid,$2,(p->>'line_id')::uuid,$3,$4,$5,
             $6::text::numeric,$7,$8,$9,(p->>'expected_custody_revision')::numeric,
             (p->>'quantity')::bigint,p->>'item_definition_key',p->>'definition_revision',
             (p->>'provenance_ref')::uuid,(q->>'expires_at')::timestamptz)
         FROM (SELECT $10::jsonb AS q, $10::jsonb->'params' AS p) AS input",
    )
    .bind(issuer)
    .bind(binding)
    .bind(account)
    .bind(character)
    .bind(world)
    .bind(&owner.lease_generation)
    .bind(item)
    .bind(required_uuid(Some(&entry.parent))?)
    .bind(required_uuid(Some(&entry.placement_transaction))?)
    .bind(sqlx::types::Json(request))
    .fetch_one(&mut *effect)
    .await?;
    let status = match returned.as_str() {
        "ADM_FORBIDDEN" => Err(PreviewFailure::NotIssued(E::AdmForbidden)),
        "ADM_AGENT_SUPERSEDED" => Err(PreviewFailure::NotIssued(E::AdmAgentSuperseded)),
        "ADM_IDEMPOTENCY_CONFLICT" => Err(PreviewFailure::NotIssued(E::AdmIdempotencyConflict)),
        "ADM_EXPIRED" => Err(PreviewFailure::NotIssued(E::AdmExpired)),
        "ADM_TARGET_NOT_FOUND" => Err(PreviewFailure::NotIssued(E::AdmTargetNotFound)),
        "ADM_PREVIEW_STALE" => Err(PreviewFailure::NotIssued(E::AdmPreviewStale)),
        "ADM_LIMIT_EXCEEDED" => Err(PreviewFailure::NotIssued(E::AdmLimitExceeded)),
        "CORRECTION_ALREADY_APPLIED" => {
            Err(PreviewFailure::CustodyRefusal(C::CorrectionAlreadyApplied))
        }
        "ITEM_CUSTODY_MISMATCH" => Err(PreviewFailure::CustodyRefusal(C::ItemCustodyMismatch)),
        "ITEM_HELD_IN_ESCROW" => Err(PreviewFailure::CustodyRefusal(C::ItemHeldInEscrow)),
        "INVALID_ITEM_DEFINITION" => Err(PreviewFailure::CustodyRefusal(C::InvalidItemDefinition)),
        "PROVENANCE_UNVERIFIED" => Err(PreviewFailure::CustodyRefusal(C::ProvenanceUnverified)),
        revision if revision.parse::<u64>().is_ok() => Ok(returned),
        _ => Err(PreviewFailure::ReadFailed),
    }?;
    check_window(&mut effect, request).await?;
    effect.commit().await?;
    Ok(ConfiscationEffect {
        item_instance_id: preview.item_instance_id,
        quantity: preview.quantity,
        inventory_revision,
        custody_revision: status,
    })
}
