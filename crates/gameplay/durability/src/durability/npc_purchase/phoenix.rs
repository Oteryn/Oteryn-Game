//! Kawill's free preparation shares the admitted Character fence and replay key.
use super::*;
use crate::durability::npc_trade::PURCHASE_RULES;

pub(super) async fn prepare(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    request: &NpcPurchaseRequest,
    binding: &[u8],
) -> Result<PurchaseOutcome, DurabilityError> {
    if request.npc_key != PURCHASE_RULES.phoenix_npc {
        return Ok(PurchaseOutcome::Refused(PurchaseRefusal::NotEligible));
    }
    let prepared: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_phoenix_prerequisites WHERE character_id=encode($1,'hex')::uuid AND active)")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
    if prepared && request.quest_stage.is_none() {
        return Ok(PurchaseOutcome::Refused(PurchaseRefusal::AlreadyHeld));
    }
    receipt::insert_stage(tx, fence, request, binding).await?;
    if !prepared {
        sqlx::query("INSERT INTO game_character_phoenix_prerequisites(character_id,grant_occurrence_id,active) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,true) ON CONFLICT(character_id) DO UPDATE SET grant_occurrence_id=EXCLUDED.grant_occurrence_id,active=true,consumed_by_purchase=NULL")
        .bind(fence.character_id.as_bytes().as_slice()).bind(request.occurrence.as_slice()).execute(&mut ***tx).await?;
    }
    let receipt = load_by_command(tx, fence.character_id, request.command)
        .await?
        .ok_or(DurabilityError::InvalidStoredState)?
        .1;
    Ok(PurchaseOutcome::Committed(receipt))
}
