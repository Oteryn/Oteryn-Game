//! Advisory source selection reuses the existing fenced, complete carried tree.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use crate::domain::appearance::AppearanceContent;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct RewardFacts {
    pub quantities: BTreeMap<String, u64>,
    pub first_fish: Option<([u8; 16], BTreeMap<String, u64>)>,
    pub level: u32,
    pub cave_explorer_addons: Option<u8>,
}

pub(super) async fn read(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Option<RewardFacts> {
    // Caller drops the ChannelRuntime guard before this owner read.
    let inventory = admission
        .root
        .read_item_use_inventory(admission.character, admission.holder, command.item_fence?)
        .await
        .ok()?;
    let mut seen = BTreeSet::new();
    let mut quantities = BTreeMap::<String, u64>::new();
    let mut first_fish = None;
    for item in inventory
        .equipment
        .iter()
        .chain(inventory.backpack.iter().map(|bag| &bag.backpack))
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
        )
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
    {
        if seen.insert(item.item_instance_id) && item.definition.family == "Item" {
            if oteryn_gameplay_quests::quest::reward_callbacks::is_sinatuki_fish(
                &item.definition.production_key,
            ) && first_fish.is_none()
            {
                first_fish = Some((
                    item.item_instance_id,
                    BTreeMap::from([(
                        item.definition.production_key.clone(),
                        u64::from(item.quantity),
                    )]),
                ));
            }
            let quantity = quantities
                .entry(item.definition.production_key.clone())
                .or_default();
            *quantity = quantity.checked_add(u64::from(item.quantity))?;
        }
    }
    // Level eligibility belongs to progression and does not require a vocation
    // or any spell-specific vitals. The quest writer rechecks it under Root.
    let progression = admission
        .root
        .read_character_progression(admission.character, command.item_fence?.character_id)
        .await
        .ok()??;
    let commander = if let Some(npc) = admission.states.chat.engaged(command.game_session_id) {
        admission.runtime.lock().await.npc_key(npc) == Some("oteryn:npc.gnommander")
    } else {
        false
    };
    let cave_explorer_addons = if commander {
        let (_, content) = admission.appearance_context()?;
        let fence = super::super::character_gameplay_fence::current(
            admission,
            command.game_session_id,
            false,
        )
        .await?;
        let state = admission
            .root
            .read_current_character_appearance_state(
                admission.character,
                admission.holder,
                fence,
                content.earned_grant_keys(),
            )
            .await
            .ok()?;
        let look = match state.sex {
            crate::domain::appearance::Sex::Female => 575,
            crate::domain::appearance::Sex::Male => 574,
        };
        crate::durability::character_appearance::npc_outfits::snapshot(&content, &state.earned)
            .get(&look)
            .copied()
    } else {
        None
    };
    Some(RewardFacts {
        cave_explorer_addons,
        quantities,
        first_fish,
        level: progression.level,
    })
}
