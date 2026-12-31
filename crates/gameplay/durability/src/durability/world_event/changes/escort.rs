//! An escort changes World state in the same transaction as its Quest receipt.
use super::*;
use crate::durability::{
    character_progression::CurrentCharacterGameplayFence,
    quest_state::{QuestCause, QuestTransitionRequest},
    reward_claim_mint::QuestCarriedUse,
};
use oteryn_gameplay_world_change::escort::{EscortState, NOODLES_CHANGE};
use sqlx::types::Uuid;

pub const COLLAR: &str = "oteryn:quest-reward/worldchg-m31/noodles_is_gone/collar";
pub const CLAIM: &str = "oteryn:quest-reward/worldchg-m31/noodles_is_gone/escort";
pub const RETURN: &str = "oteryn:quest-reward/worldchg-m31/noodles_is_gone/return";

pub(in crate::durability::world_event) async fn state(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    change: &str,
) -> Result<EscortState, DurabilityError> {
    let row: Option<(bool, Uuid)> = sqlx::query_as(
        "SELECT returned,character_id FROM game_world_change_escort_actions
         WHERE world_id=$1 AND reset_epoch=$2::text::numeric AND change_key=$3
         ORDER BY returned DESC LIMIT 1",
    )
    .bind(Uuid::from_bytes(*world.as_bytes()))
    .bind(epoch.to_string())
    .bind(change)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(match row {
        None => EscortState::Available,
        Some((false, character)) => EscortState::Following(*character.as_bytes()),
        Some((true, _)) => EscortState::Returned,
    })
}

pub(super) async fn settles(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<bool, DurabilityError> {
    let Some(previous) = epoch.checked_sub(1) else {
        return Ok(false);
    };
    Ok(state(tx, world, previous, NOODLES_CHANGE)
        .await?
        .settles_next_save())
}

/// This runs after the Quest writer locks the current Character and verifies the selected
/// proof. The World key serializes contenders across Channels. A later value refusal
/// rolls the action back along with any Quest or reward rows.
pub(crate) async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    epoch: u64,
    carried: Option<&QuestCarriedUse>,
) -> Result<bool, DurabilityError> {
    let QuestCause::Command(command) = request.cause else {
        return Ok(false);
    };
    let world = fence.runtime_scope.world_id();
    if !super::load(tx, world, epoch)
        .await?
        .is_some_and(|day| day.noodles_anchor.is_some())
    {
        return Ok(false);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:world-escort:'||$1::uuid::text||':'||$2,0))")
        .bind(Uuid::from_bytes(*world.as_bytes())).bind(NOODLES_CHANGE).execute(&mut **tx).await?;
    let mut state = state(tx, world, epoch, NOODLES_CHANGE).await?;
    let character = *fence.character_id.as_bytes();
    let (returned, retained) = match request.transition_key.as_str() {
        COLLAR => return Ok(state == EscortState::Available),
        CLAIM if carried.is_some() && state.claim(character) => (false, carried),
        RETURN if state.return_by(character) => (true, None),
        _ => return Ok(false),
    };
    let proof = retained
        .map(|carried| serde_json::to_vec(&serde_json::json!({"carried_use": carried})))
        .transpose()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "INSERT INTO game_world_change_escort_actions
           (world_id,reset_epoch,change_key,returned,character_id,cause_id,cause_ordinal,
            transition_key,item_instance_id,proof)
         VALUES ($1,$2::text::numeric,$3,$4,$5,$6,$7::text::numeric,$8,$9,$10)",
    )
    .bind(Uuid::from_bytes(*world.as_bytes()))
    .bind(epoch.to_string())
    .bind(NOODLES_CHANGE)
    .bind(returned)
    .bind(Uuid::from_bytes(character))
    .bind(Uuid::from_bytes(*command.game_session_id().as_bytes()))
    .bind(command.command_id().get().to_string())
    .bind(&request.transition_key)
    .bind(retained.map(|carried| Uuid::from_bytes(carried.source)))
    .bind(proof)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}
