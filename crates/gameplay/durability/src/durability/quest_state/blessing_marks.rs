//! A route purchase may mark several destinations in one character revision.
use super::{StoredResult, map_marks};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_gameplay_quests::quest::{
    map_marks::NPC_RULE_CROSS,
    npc_rules::{NpcRuleEffect, NpcRulePosition},
    reward_callbacks::RewardCallback,
};

pub(in crate::durability) async fn record(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    callback: &RewardCallback,
    revision: u64,
) -> StoredResult<()> {
    let Some(purchase) = &callback.blessing_purchase else {
        return Err(super::DurabilityError::InvalidStoredState);
    };
    let effects: Vec<_> = callback
        .map_mark
        .iter()
        .chain(&purchase.additional_map_marks)
        .map(|mark| NpcRuleEffect::MapMark {
            position: NpcRulePosition {
                x: i32::from(mark.position.x),
                y: i32::from(mark.position.y),
                floor: i16::from(mark.position.floor),
            },
            mark: NPC_RULE_CROSS,
            text: mark.text.clone(),
        })
        .collect();
    map_marks::record_rule(
        tx,
        fence,
        &callback.key,
        &callback.quest,
        &effects,
        revision,
    )
    .await
}
