//! An addon and its equipped inputs settle with the native quest receipt.
use super::*;
use sqlx::{Postgres, Transaction, types::Uuid};

pub(super) async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    reward: &KillOutfitReward,
    source: &QualifiedDeath,
) -> StoredResult<bool> {
    let (occurrence, ordinal) = request.cause.key();
    if ordinal != 0 || source.outfit.as_ref() != Some(&reward.outfit) {
        return Ok(false);
    }
    let character = Uuid::from_bytes(*fence.character_id.as_bytes());
    let mut inputs = Vec::new();
    if !reward.consume_equipped.is_empty() {
        let Some((revision, items)) = &source.equipment else {
            return Ok(false);
        };
        let current: Option<String> = sqlx::query_scalar(
            "SELECT revision::text FROM game_character_equipment_state WHERE character_id=$1 FOR UPDATE",
        )
        .bind(character)
        .fetch_optional(&mut **tx)
        .await?;
        if current.as_deref() != Some(&revision.to_string())
            || items.len() != reward.consume_equipped.len()
        {
            return Ok(false);
        }
        let ids: Vec<_> = items
            .iter()
            .map(|item| Uuid::from_bytes(item.item_instance_id))
            .collect();
        let world = Uuid::from_bytes(*fence.runtime_scope.world_id().as_bytes());
        // The locked Character root and equipment epoch serialize slot moves.
        // The runtime role takes row locks on the ItemInstances it will retire.
        let rows = sqlx::query(
            "SELECT i.item_instance_id,s.slot,i.definition_production_key,i.definition_revision_ref,
                    i.state_revision::text,to_jsonb(i) AS item,to_jsonb(s) AS location
               FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id)
              WHERE s.character_id=$1 AND s.world_id=$2 AND i.world_id=$2
                AND i.item_instance_id=ANY($3) AND i.lifecycle=1 AND i.quantity=1 AND i.definition_family='Item'
                AND NOT EXISTS(SELECT 1 FROM game_item_keys k WHERE k.item_instance_id=i.item_instance_id)
                AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states t WHERE t.item_instance_id=i.item_instance_id)
                AND NOT EXISTS(SELECT 1 FROM game_item_texts t WHERE t.item_instance_id=i.item_instance_id)
                AND NOT EXISTS(SELECT 1 FROM game_item_imbuements b WHERE b.item_instance_id=i.item_instance_id)
                AND NOT EXISTS(SELECT 1 FROM game_item_container_entries c WHERE c.parent_item_instance_id=i.item_instance_id)
                AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries n WHERE n.parent_item_instance_id=i.item_instance_id)
              ORDER BY i.item_instance_id FOR UPDATE OF i",
        )
        .bind(character)
        .bind(world)
        .bind(&ids)
        .fetch_all(&mut **tx)
        .await?;
        for row in rows {
            let id: Uuid = row.try_get("item_instance_id")?;
            let slot: i16 = row.try_get("slot")?;
            let definition: String = row.try_get("definition_production_key")?;
            let definition_revision: String = row.try_get("definition_revision_ref")?;
            let state_revision: String = row.try_get("state_revision")?;
            if !items.iter().any(|item| {
                item.item_instance_id == *id.as_bytes()
                    && i16::from(item.slot) == slot
                    && item.definition.production_key == definition
                    && item.definition.revision_ref == definition_revision
                    && item.state_revision.to_string() == state_revision
            }) || !reward
                .consume_equipped
                .iter()
                .any(|input| i16::from(input.slot) == slot && input.item == definition)
            {
                return Ok(false);
            }
            inputs.push((
                id,
                row.try_get::<serde_json::Value, _>("item")?,
                row.try_get::<serde_json::Value, _>("location")?,
            ));
        }
        if inputs.len() != items.len() {
            return Ok(false);
        }
    }
    let grants =
        super::super::super::character_appearance::quest_grants::grant_qualified_outfit_targets(
            tx,
            fence.character_id,
            &occurrence,
            &reward.outfit,
            false,
        )
        .await?;
    if grants.is_empty() {
        return Ok(false);
    }
    if let Some((revision, _)) = &source.equipment
        && !inputs.is_empty()
    {
        let transaction: Uuid = sqlx::query_scalar("SELECT game_character_uuid_v7()")
            .fetch_one(&mut **tx)
            .await?;
        let proof = serde_json::to_vec(&serde_json::json!({
            "kill_outfit": reward, "grant": grants[0], "equipment_revision": revision
        }))
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        let hash = Sha256::digest(&proof).to_vec();
        let mut ids = Vec::with_capacity(inputs.len());
        for (id, item, location) in inputs {
            sqlx::query(
                "INSERT INTO game_quest_callback_consumptions
                (transaction_id,item_instance_id,character_id,cause_id,cause_ordinal,transition_key,
                 before_item,before_location,quantity,proof,proof_sha256,location_kind)
                VALUES($1,$2,$3,$4,0,$5,$6,$7,1,$8,$9,'equipment')",
            )
            .bind(transaction)
            .bind(id)
            .bind(character)
            .bind(Uuid::from_bytes(occurrence))
            .bind(&request.transition_key)
            .bind(item)
            .bind(location)
            .bind(&proof)
            .bind(&hash)
            .execute(&mut **tx)
            .await?;
            ids.push(id);
        }
        let retired = sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=$1 WHERE item_instance_id=ANY($2)")
            .bind(transaction).bind(&ids).execute(&mut **tx).await?.rows_affected();
        let removed = sqlx::query("DELETE FROM game_character_equipment_slots WHERE character_id=$1 AND item_instance_id=ANY($2)")
            .bind(character).bind(&ids).execute(&mut **tx).await?.rows_affected();
        if retired != ids.len() as u64 || removed != retired {
            return Err(DurabilityError::InvalidStoredState);
        }
        sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1,last_transaction_id=$1 WHERE character_id=$2")
            .bind(transaction).bind(character).execute(&mut **tx).await?;
    }
    Ok(true)
}
