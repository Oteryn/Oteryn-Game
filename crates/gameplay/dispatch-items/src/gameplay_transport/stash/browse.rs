//! Resolve view metadata exclusively from the active item pin and admitted trader book.

use crate::content::ReferenceItemField::Known;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_stash::{StashBrowseCatalogue, StashCatalogueEntry};
use oteryn_gameplay_items::imbuement::IMBUEMENT_RECIPES;
use oteryn_gameplay_npc::npc_talk::NpcTalkBook;
use oteryn_gameplay_quests::quest::task_board::full::DELIVERY_ITEMS;
use oteryn_protocol_oteryn::stash::StashFilter;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub fn catalogue<'a>(
    native: &'a NativeGameplayState,
    traders: Option<&NpcTalkBook>,
    filter: &StashFilter,
) -> StashBrowseCatalogue<'a> {
    let trader = filter.trader.trim().to_lowercase();
    let traded: BTreeSet<_> = traders
        .into_iter()
        .flat_map(|book| book.entries())
        .filter(|entry| entry.name.to_lowercase().contains(&trader))
        .flat_map(|entry| entry.offers())
        .filter(|offer| {
            offer.direction == crate::content::ProjectV2ServiceOfferDirection::BuyFromPlayer
        })
        .map(|offer| (offer.item.key.as_str(), offer.item.revision.as_str()))
        .collect();
    let search = filter.search.trim().to_lowercase();
    let category = filter.category.trim().to_lowercase();
    let mut category = category.as_str();
    let mut exclude_delivery = false;
    let mut exclude_imbuement = false;
    loop {
        let (base, exclusion) = category.rsplit_once(';').unwrap_or(("", category));
        match exclusion.trim() {
            "!delivery" => exclude_delivery = true,
            "!imbuement" => exclude_imbuement = true,
            _ => break,
        }
        category = base.trim();
    }
    let delivery: BTreeSet<_> = if category == "delivery" || exclude_delivery {
        DELIVERY_ITEMS
            .iter()
            .filter_map(|entry| native.item_policy_for_source_id(u32::from(entry.item_id)))
            .map(|policy| {
                policy
                    .record()
                    .production_definition
                    .production_key
                    .as_str()
            })
            .collect()
    } else {
        BTreeSet::new()
    };
    static IMBUEMENT: OnceLock<BTreeSet<&'static str>> = OnceLock::new();
    let imbuement = (category == "imbuement" || exclude_imbuement).then(|| {
        IMBUEMENT.get_or_init(|| {
            IMBUEMENT_RECIPES
                .iter()
                .flat_map(|recipe| recipe.materials.iter().map(|(key, _)| *key))
                .collect()
        })
    });
    let mut excluded_keys = BTreeSet::new();
    if exclude_delivery {
        excluded_keys.extend(delivery.iter().copied());
    }
    if exclude_imbuement && let Some(ingredients) = imbuement {
        excluded_keys.extend(ingredients.iter().copied());
    }
    let entries = native
        .item_profiles()
        .map(|record| {
            let key = &record.production_definition.production_key;
            let revision = &record.production_definition.revision_ref;
            let name = match &record.semantics.presentation {
                Known(presentation) => match &presentation.name {
                    Known(name) => name.clone(),
                    _ => key.clone(),
                },
                _ => key.clone(),
            };
            let mut categories = vec!["other".to_owned()];
            if let Known(classification) = &record.semantics.classification
                && let Known(kind) = &classification.item_type
            {
                categories.push(format!("{kind:?}").to_lowercase());
            }
            if let Known(weapon) = &record.semantics.weapon
                && let Known(kind) = &weapon.weapon_type
            {
                categories.push(format!("{kind:?}").to_lowercase());
            }
            if let Known(equipment) = &record.semantics.equipment
                && let Known(patterns) = &equipment.patterns
            {
                for pattern in patterns {
                    if let Known(slot) = &pattern.primary_slot {
                        categories.push(format!("{slot:?}").to_lowercase());
                    }
                }
            }
            if matches!(
                &record.semantics.consumption,
                Known(crate::content::ReferenceItemConsumption::Potion(_))
            ) {
                categories.push("potions".into());
            }
            if matches!(
                &record.semantics.consumption,
                Known(crate::content::ReferenceItemConsumption::Food(_))
            ) {
                categories.push("food".into());
            }
            if categories.len() > 1 {
                categories.remove(0);
            }
            let is_delivery = delivery.contains(key.as_str());
            let is_imbuement = imbuement.is_some_and(|items| items.contains(key.as_str()));
            let category_matches = match category {
                "" => true,
                "delivery" => is_delivery,
                "imbuement" => is_imbuement,
                ordinary => categories.iter().any(|value| value.contains(ordinary)),
            };
            let matched = category_matches
                && !excluded_keys.contains(key.as_str())
                && (name.to_lowercase().contains(&search) || key.to_lowercase().contains(&search))
                && (trader.is_empty()
                    || traded.contains(&(
                        record.authoring.item.key.as_str(),
                        record.authoring.item.revision.as_str(),
                    ))
                    || traded.contains(&(key.as_str(), revision.as_str())));
            StashCatalogueEntry {
                key: key.clone(),
                revision: revision.clone(),
                name,
                matched,
            }
        })
        .collect();
    StashBrowseCatalogue {
        entries,
        excluded_keys,
        key_fallback: category.is_empty() && trader.is_empty(),
    }
}
