//! The checks of an item use that changes only its user: the slot in which the item is worn and
//! the wait since the last committed use. The receipt of that use is the only record of the wait.
use super::{
    ActionPlan, ConsumeTransformResult, CurrentCharacterItemFence, DurabilityError, UseDisposition,
};
use oteryn_gameplay_items::novelty_items::PersonalUse;
use serde_json::{Value, json};
use sqlx::Row;

/// A refusal with the text that its user reads. Nothing is written.
fn refused_saying(disposition: UseDisposition, text: Option<&str>) -> ConsumeTransformResult {
    ConsumeTransformResult {
        effects: text.map_or_else(|| json!({}), |text| json!({ "refusal": text })),
        ..ConsumeTransformResult::refused(disposition)
    }
}

/// None when the use may go on. The caller holds the Character root lock, so two commands of one
/// Character cannot both find the wait over. `slot` is the equipment slot of the item.
pub(super) async fn refusal(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    source: [u8; 16],
    plan: &ActionPlan,
    slot: Option<&str>,
) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
    if let Some(personal) = plan.effects.get("personal") {
        let personal: PersonalUse = serde_json::from_value(personal.clone())
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if let Some(text) = personal.refused_at(slot.and_then(|slot| slot.parse().ok())) {
            return Ok(Some(refused_saying(UseDisposition::NotPossible, text)));
        }
        if let Some(cooldown) = &personal.cooldown {
            // The committed use says how long it rests, a curse longer than a cure.
            let waiting: Option<bool> = sqlx::query_scalar(
                "SELECT occurred_at+(effects->'personal'->'cooldown'->>'duration_ms')::bigint
                     >(extract(epoch FROM clock_timestamp())*1000)::bigint
                 FROM game_item_consume_transform_records
                 WHERE character_id=encode($1,'hex')::uuid
                   AND effects->'personal'->'cooldown'->>'key'=$2
                 ORDER BY receipt_sequence DESC LIMIT 1",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(&cooldown.key)
            .fetch_optional(&mut ***tx)
            .await?;
            if waiting == Some(true) {
                return Ok(Some(refused_saying(
                    UseDisposition::Exhausted,
                    cooldown.waiting.as_deref(),
                )));
            }
        }
    }
    if !plan.consume_source && plan.recipe.starts_with("oteryn:novelty-") {
        // The receipt of a kept item admits only a plain one: a doll that counts down or a card
        // with a text is refused here and not by the database.
        let plain: bool = sqlx::query(
            "SELECT NOT EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id=v.id)
                AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id=v.id)
                AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=v.id)
                AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id=v.id) AS plain
             FROM (SELECT encode($1,'hex')::uuid AS id) v",
        )
        .bind(source.as_slice())
        .fetch_one(&mut ***tx)
        .await?
        .try_get("plain")?;
        if !plain {
            return Ok(Some(refused_saying(UseDisposition::NotPossible, None)));
        }
    }
    Ok(None)
}
