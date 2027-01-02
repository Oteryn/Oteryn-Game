//! Native Use floor outputs share the Quest receipt and Ground custody transaction.
use super::QuestWorldToolContext;
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::{
    DurabilityError,
    character_progression::CurrentCharacterGameplayFence,
    ground_cell_limit::{GroundCellAdmissionError, check_ground_cell_root_insert_with_recovery},
    item_craft::audit,
    item_mint::{GroundPlacement, TypedDefinitionRef, uuid_text},
    item_mint_audit::{AUDIT_RETENTION_P90D_MS, SelectedType2Tuple},
    map_item_mint_audit::map_item_spatial_position,
    quest_state::{QuestCause, QuestTransitionRequest},
    runtime_scope_assignment::NodeIncarnationProof,
    spell_item_transaction::SpellItemError,
    spell_owner_commit::SpellLanePermit,
};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use sqlx::{Postgres, Transaction};

#[allow(
    clippy::too_many_arguments,
    reason = "the Ground writer uses the original fenced Quest transaction"
)]
pub(in crate::durability) async fn write(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    recovery: &CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    callback: &Callback,
    context: &QuestWorldToolContext,
    native: &NativeGameplayState,
    tuple: SelectedType2Tuple,
) -> Result<bool, DurabilityError> {
    let (
        Some(item),
        QuestCause::Use(command),
        RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        },
    ) = (
        &callback.effects.floor_reward,
        request.cause,
        fence.runtime_scope,
    )
    else {
        return Ok(false);
    };
    let revision = format!(
        "sha256:{}",
        native
            .source_digest()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    if context.content_revision != revision {
        return Ok(false);
    }
    let Some(item_revision) = native.item_index().and_then(|index| index.revision(item)) else {
        return Ok(false);
    };
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: item.clone(),
        revision_ref: item_revision.into(),
    };
    if oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts(native, &definition)
        .is_err()
        || oteryn_gameplay_items::item_ref_admission::generation_item_facts(native, &definition)
            .is_err()
    {
        return Ok(false);
    }

    let Some(position) = (if callback.effects.floor_reward_at_actor {
        context.floor_reward_position
    } else {
        callback
            .selector
            .native
            .as_ref()
            .map(|source| source.position)
    }) else {
        return Ok(false);
    };
    let ground = GroundPlacement {
        spatial_position: map_item_spatial_position(position.x, position.y, position.floor),
        corpse_ref: b"quest-floor-reward-v1".to_vec(),
        map_revision: context.map_revision.clone(),
        content_revision: revision,
        native_room_placement_context: context.placement_context.clone(),
    };
    let (transaction, event, instance, occurred): (String, String, String, i64) = sqlx::query_as(
        "SELECT game_character_uuid_v7()::text, game_character_uuid_v7()::text, game_character_uuid_v7()::text,
                floor(extract(epoch FROM statement_timestamp())*1000)::bigint",
    ).fetch_one(&mut **tx).await?;
    match check_ground_cell_root_insert_with_recovery(
        tx,
        permit,
        recovery,
        node,
        (fence.runtime_scope, fence.scope_ownership_generation.get()),
        &ground,
        &uuid_text(&instance)?,
    )
    .await
    {
        Ok(()) => {}
        Err(GroundCellAdmissionError::Source(SpellItemError::Database(error))) => {
            return Err(error.into());
        }
        Err(GroundCellAdmissionError::Source(SpellItemError::Durability(error))) => {
            return Err(error);
        }
        Err(_) => return Ok(false),
    }
    let proof = serde_json::json!({
        "recipe": callback.key, "character": fence.character_id.as_bytes(),
        "scope_generation": fence.scope_ownership_generation.get(),
        "content_digest": native.source_digest(),
        "outputs": [{"item": instance, "key": item, "revision": item_revision, "count": 1,
                     "position": ground.spatial_position}]
    });
    let envelope = audit::encode_proof(
        fence.item_fence(),
        command,
        serde_json::to_vec(&proof).map_err(|_| DurabilityError::InvalidStoredState)?,
        &transaction,
        &event,
        occurred,
        tuple.tuple(),
    )?;
    sqlx::query("INSERT INTO game_quest_floor_rewards(transaction_id,event_id,item_instance_id,character_id,game_session_id,command_id,transition_key,world_id,channel_id,scope_generation,position,map_revision,content_revision,frame,item_key,item_revision,occurred_at,envelope_sha256)
        VALUES($1::uuid,$2::uuid,$3::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric,$7,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10::text::numeric,$11,$12,$13,$14,$15,$16,$17,sha256($18))")
        .bind(&transaction).bind(&event).bind(&instance).bind(fence.character_id.as_bytes().as_slice())
        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string())
        .bind(&callback.key).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(&ground.spatial_position)
        .bind(&ground.map_revision).bind(&ground.content_revision).bind(&ground.native_room_placement_context)
        .bind(item).bind(item_revision).bind(occurred).bind(&envelope).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES($1::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,$5::uuid)")
        .bind(&instance).bind(world_id.as_bytes().as_slice()).bind(item).bind(item_revision).bind(&transaction)
        .execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context)
        VALUES($1::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,$7,$8,$9)")
        .bind(&instance).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(&ground.spatial_position)
        .bind(&ground.corpse_ref).bind(&ground.map_revision).bind(&ground.content_revision)
        .bind(&ground.native_room_placement_context).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state)
        VALUES($1::uuid,$2::uuid,1,1,2,$3,$4,$5::uuid,$6,$6+$7,$8,sha256($8),1)")
        .bind(&event).bind(&transaction).bind(i64::from(tuple.schema_revision())).bind(tuple.retention_profile_id())
        .bind(&instance).bind(occurred).bind(AUDIT_RETENTION_P90D_MS).bind(&envelope)
        .execute(&mut **tx).await?;
    Ok(true)
}
