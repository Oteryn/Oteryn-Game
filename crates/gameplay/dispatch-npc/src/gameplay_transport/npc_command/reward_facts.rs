//! Advisory source selection reuses the existing fenced, complete carried tree.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::{NpcReadRefusal, npc_read_attempt, read_npc_progression};
use crate::durability::item_use::ItemUseError;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct RewardFacts {
    pub equipped: BTreeSet<String>,
    pub quantities: BTreeMap<String, u64>,
    pub first_fish: Option<([u8; 16], BTreeMap<String, u64>)>,
    pub level: u32,
    pub mounts: BTreeMap<String, bool>,
    pub cave_explorer_addons: Option<u8>,
}

pub(super) async fn read<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
) -> Result<RewardFacts, NpcReadRefusal> {
    // Caller drops the ChannelRuntime guard before this owner read.
    let fence = command.item_fence.ok_or(NpcReadRefusal::Stale)?;
    let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
    let inventory = budget
        .retry_command_guard(async || {
            npc_read_attempt(
                admission
                    .root
                    .read_item_use_inventory(admission.character, admission.holder, fence)
                    .await,
                |error| match error {
                    ItemUseError::Unavailable(error) => Some(error),
                    _ => None,
                },
            )
        })
        .await
        .map_err(NpcReadRefusal::Durability)?
        .map_err(|error| match error {
            ItemUseError::AuthorityRejected => NpcReadRefusal::Stale,
            ItemUseError::Unavailable(error) => NpcReadRefusal::Durability(error),
            _ => NpcReadRefusal::Unavailable,
        })?;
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
            *quantity = quantity
                .checked_add(u64::from(item.quantity))
                .ok_or(NpcReadRefusal::Unavailable)?;
        }
    }
    // Level eligibility belongs to progression and does not require a vocation
    // or any spell-specific vitals. The quest writer rechecks it under Root.
    let progression = read_npc_progression(admission, fence.character_id, &budget).await?;
    let commander = if let Some(npc) = admission.host.chat().engaged(command.game_session_id) {
        admission.runtime.lock().await.npc_key(npc) == Some(CAVE_EXPLORER.commander)
    } else {
        false
    };
    let cave_explorer_addons = if commander {
        let (outfits, sex) = super::catalogue::read_appearance(admission, command, &budget).await?;
        let look = match sex {
            crate::domain::appearance::Sex::Female => CAVE_EXPLORER.female,
            crate::domain::appearance::Sex::Male => CAVE_EXPLORER.male,
        };
        outfits.get(&look).copied()
    } else {
        None
    };
    let mounts = super::reward_callbacks::read_mounts(admission, command, &budget).await?;
    Ok(RewardFacts {
        mounts,
        equipped: inventory
            .equipment
            .iter()
            .map(|i| i.definition.production_key.clone())
            .collect(),
        cave_explorer_addons,
        quantities,
        first_fish,
        level: progression.level,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CaveExplorer<'a> {
    commander: &'a str,
    female: u16,
    male: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CAVE_EXPLORER: std::sync::LazyLock<CaveExplorer<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/cave-explorer.json"
    ))
    .expect("invalid cave-explorer content")
});

#[test]
fn loads_cave_explorer() {
    assert!(CAVE_EXPLORER.female != CAVE_EXPLORER.male);
}
