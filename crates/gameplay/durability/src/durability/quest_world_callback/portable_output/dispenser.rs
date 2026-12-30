//! Ground stacks from one committed stroke share the character receipt. Each
//! stack has a distinct mint identity and is movable through ordinary MOVE.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::Offering;

pub(in super::super) async fn dispense(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    fence: CurrentCharacterGameplayFence,
    request: &crate::durability::quest_state::QuestTransitionRequest,
    outputs: &[Offering],
    source: (&QuestWorldToolContext, &NativeGameplayState),
    guard: (
        &crate::character_recovery_fence::CharacterRecoveryFenceV1,
        &NodeIncarnationProof,
    ),
) -> Result<bool, DurabilityError> {
    let crate::durability::quest_state::QuestCause::Use(command) = request.cause else {
        return Ok(false);
    };
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    let (context, native) = source;
    let count = i16::try_from(outputs.len()).map_err(|_| DurabilityError::InvalidStoredState)?;
    for (index, output) in outputs.iter().enumerate() {
        let Some(id) = output
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|i| i.parse::<u16>().ok())
        else {
            return Ok(false);
        };
        let Some(stack) =
            prepare_stack(tx, native, id, output.position, output.count, context).await?
        else {
            return Ok(false);
        };
        if stack.definition.production_key != output.item {
            return Ok(false);
        }
        let transaction:String=sqlx::query_scalar(
            "INSERT INTO game_quest_ground_outputs(character_id,cause_id,cause_ordinal,transition_key, \
              output_index,output_count,transaction_id,item_instance_id,world_id,channel_id,ownership_generation, \
              spatial_position,map_revision,content_revision,placement_context,definition_key,definition_revision,quantity) \
              VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,$5,$6,game_character_uuid_v7(), \
              $7::uuid,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10::text::numeric,$11,$12,$13,$14,$15,$16,$17) \
              RETURNING transaction_id::text"
        ).bind(fence.character_id.as_bytes().as_slice()).bind(command.game_session_id().as_bytes().as_slice())
          .bind(command.command_id().get().to_string()).bind(&request.transition_key)
          .bind(i16::try_from(index+1).map_err(|_|DurabilityError::InvalidStoredState)?).bind(count)
          .bind(&stack.item).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
          .bind(fence.scope_ownership_generation.get().to_string()).bind(&stack.ground.spatial_position)
          .bind(&stack.ground.map_revision).bind(&stack.ground.content_revision).bind(&stack.ground.native_room_placement_context)
          .bind(&stack.definition.production_key).bind(&stack.definition.revision_ref).bind(stack.quantity)
          .fetch_one(&mut **tx).await?;
        if !stack.write(tx, permit, fence, guard, &transaction).await? {
            return Ok(false);
        }
    }
    Ok(true)
}
