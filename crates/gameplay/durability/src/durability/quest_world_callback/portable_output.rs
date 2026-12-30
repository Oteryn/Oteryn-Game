//! Portable output of a paid scene shares the Ground offering and Quest receipt transaction.
use super::*;
use crate::durability::{
    ground_cell_limit::{self, GroundCellAdmissionError},
    item_loop_move::{ITEM_LOOP_CHANNEL_DROPS_MAX, ITEM_LOOP_DROP_REF_PREFIX},
    item_mint::{GroundPlacement, TypedDefinitionRef, uuid_text},
    runtime_scope_assignment::NodeIncarnationProof,
};
use oteryn_gameplay_content::content::ReferenceItemField;
use oteryn_gameplay_content::content::native_gameplay::{
    NativeGameplayState, NativeItemDestination,
};
use oteryn_gameplay_quests::quest::world_callbacks::SceneEdit;
use sqlx::{Postgres, Transaction};

pub(super) mod dispenser;

pub(super) struct PortableOutput {
    quantity: i32,
    item: String,
    definition: TypedDefinitionRef,
    ground: GroundPlacement,
}

pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    native: &NativeGameplayState,
    edit: &SceneEdit,
    input: &Input,
    context: &QuestWorldToolContext,
) -> Result<Option<PortableOutput>, DurabilityError> {
    let Some(id) = edit.create else {
        return Ok(None);
    };
    if input.kind != "ground" || input.count != 1 {
        return Ok(None);
    }
    prepare_stack(tx, native, id, edit.position, 1, context).await
}

async fn prepare_stack(
    tx: &mut Transaction<'_, Postgres>,
    native: &NativeGameplayState,
    id: u16,
    at: oteryn_gameplay_quests::quest::world_callbacks::Position,
    quantity: u16,
    context: &QuestWorldToolContext,
) -> Result<Option<PortableOutput>, DurabilityError> {
    let Some(policy) = native.item_policy_for_source_id(u32::from(id)) else {
        return Ok(None);
    };
    let policy = policy.record();
    if policy.production_definition.family != "Item"
        || quantity == 0
        || (quantity > 1
            && !matches!(&policy.semantics.stack, ReferenceItemField::Known(stack)
            if stack.stackable == ReferenceItemField::Known(true)
                && matches!(stack.stack_max,ReferenceItemField::Known(max) if max >= quantity)))
        || !policy.admission.materializable
        || !matches!(&policy.semantics.physical, ReferenceItemField::Known(physical)
            if physical.pickupable == ReferenceItemField::Known(true)
                && physical.movable == ReferenceItemField::Known(true))
        || !policy
            .admission
            .legal_destinations
            .contains(&NativeItemDestination::Ground)
        || !policy
            .admission
            .legal_destinations
            .contains(&NativeItemDestination::CharacterInventory)
        || context.content_revision
            != format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            )
    {
        return Ok(None);
    }
    let item: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
        .fetch_one(&mut **tx)
        .await?;
    let mut corpse_ref = ITEM_LOOP_DROP_REF_PREFIX.to_vec();
    corpse_ref.extend_from_slice(&uuid_text(&item)?);
    let spatial_position =
        super::super::map_item_mint_audit::map_item_spatial_position(at.x, at.y, at.floor);
    Ok(Some(PortableOutput {
        quantity: i32::from(quantity),
        item,
        definition: TypedDefinitionRef {
            family: policy.production_definition.family.clone(),
            production_key: policy.production_definition.production_key.clone(),
            revision_ref: policy.production_definition.revision_ref.clone(),
        },
        ground: GroundPlacement {
            spatial_position,
            corpse_ref,
            map_revision: context.map_revision.clone(),
            content_revision: context.content_revision.clone(),
            native_room_placement_context: context.placement_context.clone(),
        },
    }))
}

impl PortableOutput {
    pub(super) fn proof(&self) -> serde_json::Value {
        serde_json::json!({
            "item": self.item,
            "definition": self.definition.production_key,
            "revision": self.definition.revision_ref,
        })
    }

    pub(super) async fn write(
        self,
        tx: &mut Transaction<'_, Postgres>,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        (recovery, node): (
            &crate::character_recovery_fence::CharacterRecoveryFenceV1,
            &NodeIncarnationProof,
        ),
        transaction: &str,
    ) -> Result<bool, DurabilityError> {
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Ok(false);
        };
        match ground_cell_limit::check_ground_cell_root_insert_with_recovery(
            tx,
            permit,
            recovery,
            node,
            (fence.runtime_scope, fence.scope_ownership_generation.get()),
            &self.ground,
            &uuid_text(&self.item)?,
        )
        .await
        {
            Ok(()) => {}
            Err(GroundCellAdmissionError::Limit(_)) => return Ok(false),
            Err(error) => return Err(ground_cell_limit::source_error(error.into_spell_error())),
        }
        let world = world_id.as_bytes().as_slice();
        let channel = channel_id.as_bytes().as_slice();
        sqlx::query(
            "INSERT INTO game_item_loop_drop_channels(world_id,channel_id,scope_kind) \
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1) \
             ON CONFLICT(world_id,channel_id) DO UPDATE SET world_id=EXCLUDED.world_id",
        )
        .bind(world)
        .bind(channel)
        .execute(&mut **tx)
        .await?;
        let full: bool = sqlx::query_scalar(
            "SELECT count(*) >= $3 FROM (SELECT 1 FROM game_item_ground_locations \
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid \
               AND game_item_loop_drop_ref(corpse_ref) LIMIT $3) bounded",
        )
        .bind(world)
        .bind(channel)
        .bind(ITEM_LOOP_CHANNEL_DROPS_MAX)
        .fetch_one(&mut **tx)
        .await?;
        if full {
            return Ok(false);
        }

        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key, \
                 definition_revision_ref,quantity,lifecycle,minted_transaction_id) \
             VALUES($1::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$6,1,$5::uuid)",
        ).bind(&self.item).bind(world).bind(&self.definition.production_key)
            .bind(&self.definition.revision_ref).bind(transaction).bind(self.quantity).execute(&mut **tx).await?;
        let ground = self.ground;
        sqlx::query(
            "INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation, \
                 spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context) \
             VALUES($1::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,$7,$8,$9)",
        ).bind(&self.item).bind(world).bind(channel).bind(fence.scope_ownership_generation.get().to_string())
            .bind(ground.spatial_position).bind(ground.corpse_ref).bind(ground.map_revision)
            .bind(ground.content_revision).bind(ground.native_room_placement_context).execute(&mut **tx).await?;
        Ok(true)
    }
}
