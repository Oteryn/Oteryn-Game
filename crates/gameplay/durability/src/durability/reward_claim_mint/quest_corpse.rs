//! Corpse sampling joins immutable native race provenance to the tool MINT.
use super::QuestCarriedUse;
use super::quest_creature::QuestCreatureUseProof;
use crate::durability::{
    DurabilityError,
    character_progression::CurrentCharacterGameplayFence,
    quest_state::{QuestCause, QuestTransitionRequest},
    spell_owner_commit::SpellLanePermit,
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
use sqlx::Row;

#[allow(clippy::too_many_arguments)]
pub(super) async fn record(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    callback: &RewardCallback,
    carried: &QuestCarriedUse,
    proof: &QuestCreatureUseProof<'_>,
    permit: &SpellLanePermit,
    native: &NativeGameplayState,
) -> Result<bool, DurabilityError> {
    let Some(spec) = &callback.corpse_target else {
        return Ok(true);
    };
    permit.check_scope(fence.runtime_scope)?;
    let Some((corpse, position, _)) = proof.corpse() else {
        return Ok(false);
    };
    let Some(species) = &callback.creature_target else {
        return Ok(false);
    };
    let QuestCause::Command(command) = request.cause else {
        return Ok(false);
    };
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    let key = format!("oteryn:item.tibia.i{}", spec.appearance);
    let Some(revision) = native.item_index().and_then(|index| index.revision(&key)) else {
        return Ok(false);
    };
    // Match the Ground writer's lock order and reread custody under both locks.
    let locked = sqlx::query("SELECT item_instance_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1 FOR UPDATE")
        .bind(corpse.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    if locked.is_none() || !spec.accepts_body(corpse) {
        return Ok(false);
    }
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || encode($2,'hex'),33))",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .execute(&mut **tx)
    .await?;
    let row=sqlx::query("SELECT to_jsonb(i) AS item,to_jsonb(g) AS ground,g.spatial_position FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id) JOIN game_corpse_source_races p USING(item_instance_id) JOIN game_item_mint_receipts r ON r.transaction_id=p.mint_transaction_id AND r.item_instance_id=i.item_instance_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND g.channel_id=encode($3,'hex')::uuid AND g.runtime_scope_ownership_generation=$4::text::numeric AND i.lifecycle=1 AND i.quantity=1 AND i.definition_family='Item' AND i.definition_production_key=$5 AND i.definition_revision_ref=$6 AND p.race_key=$7 AND i.minted_transaction_id=p.mint_transaction_id AND r.loot_purpose_key='CORPSE_MATERIALIZATION' AND floor(extract(epoch FROM statement_timestamp())*1000)::bigint-r.materialized_at >= $9 AND (NOT $8 OR EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules stage WHERE stage.item_instance_id=i.item_instance_id AND stage.source_transaction_id=r.transaction_id AND stage.source_ordinal=0 AND stage.definition_production_key=$5 AND stage.definition_revision=$6 AND stage.target_family='Item' AND stage.expires_at_unix_ms>floor(extract(epoch FROM statement_timestamp())*1000)::bigint AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts done WHERE done.item_instance_id=stage.item_instance_id AND done.source_stage=stage.source_stage)))")
        .bind(corpse.as_slice()).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(&key).bind(revision).bind(species)
        .bind(spec.advance_decay).bind(i64::from(spec.minimum_age_ms.unwrap_or_default()))
        .fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(false) };
    let cell = crate::durability::spell_items_abi::decode_ground_cell(
        &row.try_get::<Vec<u8>, _>("spatial_position")?,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    if position[0].abs_diff(cell.x) > 1
        || position[1].abs_diff(cell.y) > 1
        || position[2] != -cell.z
    {
        return Ok(false);
    }
    let before: serde_json::Value = row.try_get("item")?;
    let ground: serde_json::Value = row.try_get("ground")?;
    Ok(sqlx::query("INSERT INTO game_quest_corpse_samples(character_id,cause_id,cause_ordinal,transition_key,world_id,channel_id,scope_generation,corpse_item,source_item,appearance,maximum_age_ms,actor_position,before_item,before_ground,ingress,decay_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10,$11,$12,$13,$14,$15,CASE WHEN $16 THEN game_character_uuid_v7() END) ON CONFLICT DO NOTHING")
        .bind(fence.character_id.as_bytes().as_slice()).bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string()).bind(&callback.key).bind(world_id.as_bytes().as_slice())
        .bind(channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string())
        .bind(corpse.as_slice()).bind(carried.source.as_slice()).bind(i64::from(spec.appearance))
        .bind(i32::try_from(spec.maximum_age_ms).map_err(|_|DurabilityError::InvalidStoredState)?)
        .bind(serde_json::json!(position)).bind(before).bind(ground).bind(&carried.intent).bind(spec.advance_decay)
        .execute(&mut **tx).await?.rows_affected()==1)
}

/// Lock the same corpse custody as sampling, then replace exactly the bound
/// instance. The reward source and its MINT must finish in the caller's transaction.
#[allow(clippy::too_many_arguments, reason = "binds the fenced quest, selected tool and corpse proof")]
pub(super) async fn transform(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    command: crate::foundation::CommandRef,
    callback: &RewardCallback,
    carried: &QuestCarriedUse,
    proof: &QuestCreatureUseProof<'_>,
    permit: &SpellLanePermit,
    native: &NativeGameplayState,
) -> Result<Option<u8>, DurabilityError> {
    let (Some(spec), Some(rule), Some((corpse, actor_at, _)), Some(race)) = (
        callback.corpse_target.as_ref(),
        callback.corpse_transform(),
        proof.corpse(),
        callback.creature_target.as_deref(),
    ) else {
        return Ok(None);
    };
    permit.check_scope(fence.runtime_scope)?;
    let crate::foundation::RuntimeScopeRefV1::Channel { world_id, channel_id } = fence.runtime_scope else {
        return Ok(None);
    };
    let Some(index) = native.item_index() else {
        return Ok(None);
    };
    let expected = format!("oteryn:item.tibia.i{}", spec.appearance);
    let replacement = format!("oteryn:item.tibia.i{}", rule.replacement);
    let (Some(revision), Some(replacement_revision)) = (index.revision(&expected), index.revision(&replacement)) else {
        return Ok(None);
    };
    let next = native.item_policy(&expected, revision)
        .and_then(|policy| crate::durability::spell_items_abi::QualifiedItemDefinition::from_native_policy(policy).ok())
        .and_then(|definition| definition.decay)
        .and_then(|decay| decay.target);
    if next.is_none_or(|definition| {
        definition.family != "Item"
            || definition.production_key != replacement
            || definition.revision_ref != replacement_revision
    }) {
        return Ok(None);
    }
    let corpse = sqlx::types::Uuid::from_bytes(corpse);
    let locked = sqlx::query_scalar::<_, sqlx::types::Uuid>(
        "SELECT item_instance_id FROM game_item_instances WHERE item_instance_id=$1 AND lifecycle=1
         AND definition_production_key=$2 AND definition_revision_ref=$3 FOR UPDATE",
    )
    .bind(corpse).bind(&expected).bind(revision).fetch_optional(&mut **tx).await?;
    if locked.is_none() {
        return Ok(None);
    }
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || encode($2,'hex'),33))",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .execute(&mut **tx)
    .await?;
    let row = sqlx::query(
        "SELECT to_jsonb(i) AS item,to_jsonb(g) AS ground,g.spatial_position
         FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id)
         JOIN game_corpse_source_races p USING(item_instance_id)
         JOIN game_item_mint_receipts m ON m.transaction_id=p.mint_transaction_id AND m.item_instance_id=i.item_instance_id
         WHERE i.item_instance_id=$1 AND i.world_id=$2 AND g.channel_id=$3
           AND g.runtime_scope_ownership_generation=$4::text::numeric
           AND i.lifecycle=1 AND i.quantity=1 AND i.definition_family='Item'
           AND i.minted_transaction_id=p.mint_transaction_id AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
           AND (p.race_key=$5 OR p.race_key=ANY($6))
           AND floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-m.occurred_at BETWEEN $10 AND $7
           AND (NOT EXISTS (SELECT 1 FROM game_spell_field_temporal_schedules t WHERE t.item_instance_id=i.item_instance_id)
             OR EXISTS (SELECT 1 FROM game_spell_field_temporal_schedules t
                 WHERE t.item_instance_id=i.item_instance_id AND t.source_transaction_id=i.minted_transaction_id
                   AND (t.definition_family,t.definition_production_key,t.definition_revision)
                     =(i.definition_family,i.definition_production_key,i.definition_revision_ref)
                   AND (t.target_family,t.target_production_key,t.target_revision)=('Item',$8,$9)
                   AND t.expires_at_unix_ms>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint))",
    )
    .bind(corpse)
    .bind(sqlx::types::Uuid::from_bytes(*world_id.as_bytes()))
    .bind(sqlx::types::Uuid::from_bytes(*channel_id.as_bytes()))
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(race)
    .bind(&rule.alternate_races)
    .bind(i64::from(spec.maximum_age_ms)-1)
    .bind(&replacement)
    .bind(replacement_revision)
    .bind(i64::from(spec.minimum_age_ms.unwrap_or_default()))
    .fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(None) };
    let cell = crate::durability::spell_items_abi::decode_ground_cell(
        &row.try_get::<Vec<u8>, _>("spatial_position")?,
    ).map_err(|_| DurabilityError::InvalidStoredState)?;
    if actor_at[0].abs_diff(cell.x)>1 || actor_at[1].abs_diff(cell.y)>1 || actor_at[2]!=-cell.z {
        return Ok(None);
    }
    let ingress = serde_json::to_vec(&serde_json::json!({"carried_use": carried}))
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let (transaction, draw): (sqlx::types::Uuid, i16) = sqlx::query_as(
        "INSERT INTO game_quest_corpse_transforms(transaction_id,character_id,cause_id,cause_ordinal,transition_key,
           corpse_item,item_instance_id,before_item,before_ground,replacement,replacement_revision,percentile,actor_position,proof)
         VALUES(game_character_uuid_v7(),$1,$2,$3::text::numeric,$4,$5,$6,$7,$8,$9,$10,floor(random()*100)::smallint,$11,$12)
         RETURNING transaction_id,percentile",
    )
    .bind(sqlx::types::Uuid::from_bytes(*fence.character_id.as_bytes()))
    .bind(sqlx::types::Uuid::from_bytes(*command.game_session_id().as_bytes()))
    .bind(command.command_id().get().to_string())
    .bind(&callback.key)
    .bind(corpse)
    .bind(sqlx::types::Uuid::from_bytes(carried.source))
    .bind(row.try_get::<serde_json::Value, _>("item")?)
    .bind(row.try_get::<serde_json::Value, _>("ground")?)
    .bind(&replacement)
    .bind(replacement_revision)
    .bind(serde_json::json!(actor_at))
    .bind(ingress)
    .fetch_one(&mut **tx).await?;
    let changed = sqlx::query(
        "UPDATE game_item_instances SET definition_production_key=$2,definition_revision_ref=$3,last_transaction_id=$4
         WHERE item_instance_id=$1",
    )
    .bind(corpse).bind(replacement).bind(replacement_revision).bind(transaction).execute(&mut **tx).await?;
    if changed.rows_affected()!=1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let draw = u8::try_from(draw).map_err(|_| DurabilityError::InvalidStoredState)?;
    proof.stage_corpse_outcome(draw, cell)?;
    Ok(Some(draw))
}
