//! Tereban's fixed eight materials and final cape use the existing item audit
//! and quest-XP obligation owners in the source NPC receipt transaction.
use super::*;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_transfer::scope_of;
use oteryn_gameplay_quests::quest::npc_rules::{NpcItemKey, NpcRuleEffect};

const BURN: &str = "oteryn:npc-handoff.father-material";

pub(super) fn owns(request: &NpcProgramRequest) -> bool {
    request.npc == HANDOFFS.tereban
        && request
            .transition_key
            .starts_with("oteryn:quest-npc/a_father_s_burden_quest/tereban_functions/")
        && (request.transition_key.ends_with("-deliver")
            || request.transition_key.ends_with("/mission-complete"))
}

// Preview can propose a branch, never authorize consumption. The transaction
// reevaluates that same source programme with the locked carried inventory.
pub(super) fn optimistic_inventory() -> NpcInventorySnapshot {
    NpcInventorySnapshot {
        items: HANDOFFS
            .materials
            .into_iter()
            .map(|number| {
                (
                    NpcItemKey {
                        item: format!("oteryn:item.tibia.i{number}"),
                        subtype: None,
                    },
                    1,
                )
            })
            .collect(),
        ..NpcInventorySnapshot::default()
    }
}

pub(super) async fn inventory(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
) -> StoredResult<NpcInventorySnapshot> {
    let keys = HANDOFFS
        .materials
        .map(|number| format!("oteryn:item.tibia.i{number}"));
    inventory_for(tx, fence, &keys).await
}

pub(super) async fn inventory_for(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    keys: &[String],
) -> StoredResult<NpcInventorySnapshot> {
    let (world, _) =
        scope_of(&fence.item_fence()).map_err(|_| DurabilityError::InvalidStoredState)?;
    let rows = sqlx::query("SELECT i.definition_production_key,i.quantity,(SELECT f.fluid_subtype FROM game_item_fluid_states f WHERE f.item_instance_id=i.item_instance_id) AS fluid_subtype FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=ANY($3) ORDER BY i.item_instance_id LIMIT 501")
        .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(keys).fetch_all(&mut **tx).await?;
    if rows.len() > 500 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut inventory = NpcInventorySnapshot::default();
    for row in rows {
        let count = u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let key = NpcItemKey {
            item: row.try_get("definition_production_key")?,
            subtype: row.try_get::<Option<i16>, _>("fluid_subtype")?.map(u16::try_from).transpose().map_err(|_| DurabilityError::InvalidStoredState)?,
        };
        let total = inventory.items.entry(key).or_default();
        *total = total
            .checked_add(count)
            .ok_or(DurabilityError::InvalidStoredState)?;
    }
    Ok(inventory)
}

pub(super) fn experience(plan: &NpcRulePlan) -> StoredResult<i64> {
    let amounts = plan
        .effects
        .iter()
        .filter_map(|effect| match effect {
            NpcRuleEffect::Experience { amount } => Some(*amount),
            _ => None,
        })
        .collect::<Vec<_>>();
    match amounts.as_slice() {
        [amount] if *amount == HANDOFFS.delivery_xp as u64 => Ok(HANDOFFS.delivery_xp),
        [amount] if *amount == HANDOFFS.completion_xp as u64 => Ok(HANDOFFS.completion_xp),
        _ => Err(DurabilityError::InvalidStoredState),
    }
}

pub(super) async fn apply<C: ItemLoopContent>(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    request: &NpcProgramRequest,
    plan: &NpcRulePlan,
    content: &C,
    node: &NodeIncarnationProof,
) -> StoredResult<bool> {
    let takes = plan
        .effects
        .iter()
        .filter_map(|effect| match effect {
            NpcRuleEffect::TakeItem {
                item,
                count: 1,
                subtype: None,
                optional: false,
            } => Some(item.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let gives = plan
        .effects
        .iter()
        .filter_map(|effect| match effect {
            NpcRuleEffect::GiveItem {
                item,
                count,
                subtype: None,
            } => Some((item.as_str(), *count)),
            _ => None,
        })
        .collect::<Vec<_>>();
    if request.transition_key.ends_with("/mission-complete") {
        let &[(cape, 1), payout] = gives.as_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if !takes.is_empty()
            || cape != HANDOFFS.cape
            || experience(plan)? != HANDOFFS.completion_xp
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        return match crate::durability::reward_claim_mint::fathers_burden::claim(
            tx,
            node,
            fence.item_fence(),
            request.command,
            content,
            payout,
        )
        .await?
        {
            Ok(()) => Ok(true),
            Err(crate::durability::reward_claim_mint::RewardClaimMintError::Refused(_)) => {
                Ok(false)
            }
            Err(_) => Err(DurabilityError::InvalidStoredState),
        };
    }
    if takes.len() != 1
        || !gives.is_empty()
        || experience(plan)? != HANDOFFS.delivery_xp
        || !HANDOFFS
            .materials
            .iter()
            .any(|number| takes[0] == format!("oteryn:item.tibia.i{number}"))
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    burn(tx, fence, request, content, takes[0], BURN).await
}

pub(super) async fn burn<C: ItemLoopContent>(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    request: &NpcProgramRequest,
    content: &C,
    item: &str,
    recipe: &str,
) -> StoredResult<bool> {
    crate::durability::item_craft::carried_debit::burn_one(
        tx,
        fence,
        request.command,
        request.binding(fence.character_id).to_vec(),
        content.loop_content_digest(),
        item,
        recipe,
    )
    .await
}
