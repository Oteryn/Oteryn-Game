//! A failed delivery answers from the same snapshot used to plan the turn-in.
use super::{NpcInventorySnapshot, NpcRule, NpcRuleEffect, NpcRuleError, item_count};

pub(super) fn resolve<'a>(
    rule: &'a NpcRule,
    effects: &'a [NpcRuleEffect],
    reply: &'a [String],
    inventory: &NpcInventorySnapshot,
) -> Result<(&'a [NpcRuleEffect], &'a [String]), NpcRuleError> {
    // Only a standalone delivery can take this branch. Keep its closing topic
    // and discard all successful effects before staging any item or track write.
    if !rule.completes
        && !rule.continue_matching
        && !rule.inventory_failure_reply.is_empty()
        && let [
            NpcRuleEffect::TakeItem {
                item,
                count,
                subtype,
                optional: false,
            },
            ..,
            topic @ NpcRuleEffect::SetTopic { .. },
        ] = effects
        && item_count(inventory, item, *subtype)? < u64::from(*count)
    {
        return Ok((std::slice::from_ref(topic), &rule.inventory_failure_reply));
    }
    Ok((effects, reply))
}
