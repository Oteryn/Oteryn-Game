//! Audited consumption of one plain item in the caller's fenced transaction.
use super::{ItemCraftRequest, audit, scope_of};
use crate::durability::DurabilityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::foundation::CommandRef;
use serde_json::Value;
use sqlx::Row;

pub(in crate::durability) async fn burn_one(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    intent: Vec<u8>,
    content_digest: [u8; 32],
    item: &str,
    recipe: &str,
) -> Result<bool, DurabilityError> {
    let (world, _) =
        scope_of(&fence.item_fence()).map_err(|_| DurabilityError::InvalidStoredState)?;
    // A partly used item is no plain input for the craft admission, so an unused one pays.
    // A nested source records the character's root backpack as its parent, which the
    // craft admission (0881 nested arm) compares with game_item_container_slots; the
    // immediate bag stays in event_source_location. The slot row is keyed by character.
    let source = sqlx::query("SELECT to_jsonb(i) AS before,uuid_send(i.item_instance_id) AS source,uuid_send(CASE WHEN c.kind='nested' THEN b.item_instance_id ELSE e.parent_item_instance_id END) AS parent,coalesce(e.placement_ordinal,n.placement_ordinal)::text AS ordinal,CASE WHEN c.kind='nested' THEN to_jsonb(n) ELSE NULL END AS nested_source FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item AND i.world_id=encode($2,'hex')::uuid LEFT JOIN game_item_container_entries e ON c.kind='container' AND e.item_instance_id=i.item_instance_id LEFT JOIN game_item_nested_entries n ON c.kind='nested' AND n.item_instance_id=i.item_instance_id LEFT JOIN game_item_container_slots b ON c.kind='nested' AND b.character_id=encode($1,'hex')::uuid AND b.world_id=encode($2,'hex')::uuid WHERE c.kind IN ('container','nested') AND (c.kind='container' OR b.item_instance_id IS NOT NULL) AND i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=$3 AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states t WHERE t.item_instance_id=i.item_instance_id) ORDER BY i.item_instance_id LIMIT 1 FOR UPDATE OF i")
        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(item).fetch_optional(&mut ***tx).await?;
    let Some(source) = source else {
        return Ok(false);
    };
    let before: Value = source.try_get("before")?;
    let source_id: [u8; 16] = source
        .try_get::<Vec<u8>, _>("source")?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let parent: Vec<u8> = source.try_get("parent")?;
    let ordinal: String = source.try_get("ordinal")?;
    let nested: Option<Value> = source.try_get("nested_source")?;
    let (transaction,event,occurred):(String,String,i64) = sqlx::query_as("SELECT game_character_uuid_v7()::text,game_character_uuid_v7()::text,(extract(epoch FROM clock_timestamp())*1000)::bigint").fetch_one(&mut ***tx).await?;
    let craft = ItemCraftRequest {
        command,
        source: source_id,
        tool: None,
        ingredient: None,
        station: None,
        intent,
        gathering: None,
        enchanting: None,
    };
    let envelope = audit::encode(
        fence.item_fence(),
        &craft,
        recipe,
        content_digest,
        &before,
        &[],
        &transaction,
        &event,
        occurred,
        tx.tuple().tuple(),
    )?;
    sqlx::query("INSERT INTO game_item_craft_records(transaction_id,event_id,game_session_id,command_id,character_id,world_id,intent,recipe,source_item_instance_id,parent_item_instance_id,source_ordinal,before_item,outputs,occurred_at,envelope_sha256,event_source_location) VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,$4::text::numeric,encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7,$8,encode($9,'hex')::uuid,encode($10,'hex')::uuid,$11::text::numeric,$12,'[]'::jsonb,$13,sha256($14),$15)")
        .bind(&transaction).bind(&event).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&craft.intent).bind(recipe).bind(source_id.as_slice()).bind(&parent).bind(&ordinal).bind(&before).bind(occurred).bind(&envelope).bind(&nested).execute(&mut ***tx).await?;
    sqlx::query("UPDATE game_item_instances SET quantity=quantity-1,lifecycle=CASE WHEN quantity=1 THEN 2 ELSE 1 END,last_transaction_id=$2::uuid WHERE item_instance_id=encode($1,'hex')::uuid").bind(source_id.as_slice()).bind(&transaction).execute(&mut ***tx).await?;
    if before["quantity"] == 1 {
        let delete = if nested.is_some() {
            "DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid"
        } else {
            "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid"
        };
        sqlx::query(delete)
            .bind(source_id.as_slice())
            .execute(&mut ***tx)
            .await?;
    }
    outbox(tx, &event, &transaction, &source_id, occurred, &envelope).await?;
    Ok(true)
}

async fn outbox(
    tx: &mut Type2Transaction<'_>,
    event: &str,
    transaction: &str,
    item: &[u8],
    occurred: i64,
    envelope: &[u8],
) -> Result<(), DurabilityError> {
    let tuple = tx.tuple().tuple();
    sqlx::query("INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state) VALUES($1::uuid,$2::uuid,1,1,2,$3,$4,encode($5,'hex')::uuid,$6,$6+$7,$8,sha256($8),1)").bind(event).bind(transaction).bind(i64::from(tuple.schema_revision())).bind(tuple.retention_profile_id()).bind(item).bind(occurred).bind(crate::durability::item_mint_audit::AUDIT_RETENTION_P90D_MS).bind(envelope).execute(&mut ***tx).await?;
    Ok(())
}
