//! Carried item payments share the consume receipt and the World reset transaction fence.
use super::*;
use crate::durability::world_event::changes::{self, ContributionWrite};
use oteryn_gameplay_world_change::owner::{ContributionKind, contribution_for_npc};

pub(super) const RECIPE: &str = "oteryn:world-change.contribution";

#[derive(Debug, Clone)]
pub struct WorldContributionContext {
    pub npc_key: String,
    pub expected_epoch: u64,
}

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "uses the existing item transaction authority inputs"
    )]
    pub async fn consume_world_contribution<C: ItemLoopContent>(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        context: &WorldContributionContext,
        probe: bool,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            probe,
            None,
            ActionContext::WorldContribution(context),
            None,
        )
        .await
    }
}

pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    definition: &TypedDefinitionRef,
    source: &sqlx::postgres::PgRow,
    context: &WorldContributionContext,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
) -> Result<Option<ActionPlan>, DurabilityError> {
    let Some(binding) = contribution_for_npc(&context.npc_key) else {
        return Ok(None);
    };
    if request.target.is_some()
        || definition.family != "Item"
        || definition.production_key != binding.item
        || !matches!(source.try_get::<i32, _>("custody")?, 1 | 4)
    {
        return Ok(None);
    }

    let world = fence.runtime_scope.world_id();
    let epoch = context.expected_epoch;
    if changes::load(tx, world, epoch).await?.is_none() {
        return Ok(None);
    }
    let carried = u32::try_from(source.try_get::<i64, _>("quantity")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let previous = if binding.resource == ContributionKind::Coal {
        changes::contributions::ship_stock(tx, world, epoch).await?
    } else {
        changes::tally(tx, world, epoch, binding.resource).await?
    };
    let accepted = binding.accepted(previous, carried.min(100));
    if accepted == 0 {
        return Ok(None);
    }
    let operation: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
        .fetch_one(&mut ***tx)
        .await?;
    let id = super::super::item_mint::uuid_text(&operation)?;
    let ContributionWrite::Applied(after) =
        changes::contribute(tx, recovery, world, epoch, id, binding.resource, accepted).await?
    else {
        return Err(DurabilityError::InvalidStoredState);
    };

    Ok(Some(ActionPlan {
        recipe: RECIPE.into(),
        outputs: Vec::new(),
        consume_source: true,
        source_count: accepted,
        extra_inputs: Vec::new(),
        effects: json!({
            "kind": "world_contribution",
            "npc_key": context.npc_key,
            "reset_epoch": epoch.to_string(),
            "operation": operation,
            "resource": binding.resource.key(),
            "item": binding.item,
            "accepted": accepted,
            "after": after,
            "funding": previous + u64::from(accepted),
        }),
    }))
}
