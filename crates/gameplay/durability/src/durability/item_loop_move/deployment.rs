//! Direct movement of a calibrated instrument. Moving a parent never visits its contents.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, survey::deployable};

pub(super) fn ground_key(key: String) -> String {
    deployable(&key)
        .and_then(|tool| tool.active_item.clone())
        .unwrap_or(key)
}

/// The transaction decides whether a move breaks one of these, so no move of it is shown first.
pub(super) fn fragile(definition: &TypedDefinitionRef) -> bool {
    let key = definition.production_key.as_str();
    key == crate::durability::quest_world_callback::QUEST_ITEMS.fragile_single_issue
        || deployable(key).is_some()
        || oteryn_gameplay_quests::quest::reward_callbacks::breaks_on_drop(
            key,
            &definition.revision_ref,
        )
}

pub(super) async fn breaks(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    key: &str,
    target: &Target,
) -> LoopResult<bool> {
    if key == crate::durability::quest_world_callback::QUEST_ITEMS.fragile_single_issue {
        return Ok(matches!(
            target,
            Target::Ground(_) | Target::Container { .. }
        ));
    }
    let Some(tool) = deployable(key) else {
        return Ok(false);
    };
    let Target::Ground(ground) = target else {
        return Ok(matches!(target, Target::Container { .. }));
    };
    let cell = crate::durability::spell_items_abi::decode_ground_cell(&ground.spatial_position)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let position = Position {
        x: cell
            .x
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        y: cell
            .y
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        floor: cell
            .z
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    };
    let target: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 FOR UPDATE",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&tool.target_track)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(!target.is_some_and(|value| tool.detects(value, position)))
}
