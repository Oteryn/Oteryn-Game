//! Carried travel item custody and payment in the travel receipt transaction.
use crate::durability::DurabilityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_craft::carried_debit;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::foundation::CommandRef;

pub(super) const REDEEM: &str = "oteryn:npc-handoff.targuna-sail-pass";

pub(super) async fn carried(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    item: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1
            FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) carried
            JOIN game_item_instances item ON item.item_instance_id=carried.item
            WHERE carried.kind IN ('container','nested') AND item.lifecycle=1
              AND item.definition_family='Item' AND item.definition_production_key=$3
              AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states t
                              WHERE t.item_instance_id=item.item_instance_id))",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(item)
    .fetch_one(&mut ***tx)
    .await?)
}

pub(super) async fn redeem(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    content_digest: [u8; 32],
    binding: &[u8],
    payment: (&str, &str),
) -> Result<bool, DurabilityError> {
    carried_debit::burn_one(
        tx,
        fence,
        command,
        binding.to_vec(),
        content_digest,
        payment.0,
        payment.1,
    )
    .await
}
