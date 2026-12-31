//! Physical supplies share the production row and quest receipt with the batch.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::ItemOnTarget;

pub fn tools() -> [&'static ItemOnTarget; 2] {
    [&VINTAGE.sugar, &VINTAGE.water]
}

pub fn supply_action(appearance: u16, item: &str) -> Option<Action> {
    if !VINTAGE.vat_appearances.contains(&appearance) {
        return None;
    }
    if item == VINTAGE.sugar.item {
        Some(Action::Sugar)
    } else if item == VINTAGE.water.item {
        Some(Action::Water)
    } else {
        None
    }
}

/// Fandom Sugar: the east pile dispenses only one carried portion at a time.
pub(crate) async fn can_collect(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    epoch: u64,
    quest: &str,
    item: &str,
) -> Result<bool, DurabilityError> {
    if quest != QUEST || item != VINTAGE.sugar.item {
        return Ok(true);
    }
    let world = fence.runtime_scope.world_id();
    let Some(window) = window(tx, world, epoch).await? else {
        return Ok(false);
    };
    if carried(tx, fence, item, 1).await? {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_world_production_actions
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND cycle=$3
           AND character_id=encode($4,'hex')::uuid AND action='join')",
    )
    .bind(world.as_bytes().as_slice())
    .bind(EVENT)
    .bind(window.cycle)
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

pub(super) async fn pour(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    input: &Handover,
) -> Result<bool, DurabilityError> {
    let Source::Supply { selected_item, .. } = input.source else {
        return Ok(false);
    };
    quest_world_callback::carried_pour::empty(
        tx,
        fence,
        input.command,
        selected_item,
        &VINTAGE.water,
    )
    .await
}
