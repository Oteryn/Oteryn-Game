//! Resolve view metadata exclusively from the active item pin and admitted trader book.
use crate::content::{ReferenceItemField::Known, native_gameplay::NativeGameplayState};
use crate::durability::character_stash::StashCatalogueEntry;
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_protocol_oteryn::stash::StashFilter;
use std::collections::BTreeSet;

pub(in crate::gameplay_transport) fn catalogue(
    native: &NativeGameplayState,
    traders: Option<&NpcTalkBook>,
    filter: &StashFilter,
) -> Vec<StashCatalogueEntry> {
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
    let materials = match category.trim_start_matches('!') {
        "delivery" | "imbuement" => Some(SupplyMaterials::catalogues()),
        _ => None,
    };
    native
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
            let special_category = materials.and_then(|sets| sets.matches(&category, key));
            let matched = (name.to_lowercase().contains(&search)
                || key.to_lowercase().contains(&search))
                && (category.is_empty()
                    || special_category.unwrap_or_else(|| {
                        categories.iter().any(|value| value.contains(&category))
                    }))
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
        .collect()
}

struct SupplyMaterials {
    delivery: BTreeSet<String>,
    imbuement: BTreeSet<&'static str>,
}

impl SupplyMaterials {
    fn catalogues() -> &'static Self {
        static MATERIALS: std::sync::OnceLock<SupplyMaterials> = std::sync::OnceLock::new();
        MATERIALS.get_or_init(Self::from_catalogues)
    }

    fn from_catalogues() -> Self {
        use oteryn_gameplay_items::imbuement::IMBUEMENT_RECIPES;
        use oteryn_gameplay_quests::quest::task_board::full::DELIVERY_ITEMS;

        Self {
            delivery: DELIVERY_ITEMS
                .iter()
                .map(|entry| format!("oteryn:item.tibia.i{}", entry.item_id))
                .collect(),
            imbuement: IMBUEMENT_RECIPES
                .iter()
                .flat_map(|recipe| recipe.materials.iter().map(|(key, _)| *key))
                .collect(),
        }
    }

    fn matches(&self, category: &str, key: &str) -> Option<bool> {
        let (category, exclude) = match category.strip_prefix('!') {
            Some(category) => (category, true),
            None => (category, false),
        };
        let member = match category {
            "delivery" => self.delivery.contains(key),
            "imbuement" => self.imbuement.contains(key),
            _ => return None,
        };
        Some(member != exclude)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supply_categories_use_delivery_and_imbuement_catalogues() {
        let materials = SupplyMaterials::from_catalogues();
        let delivery = "oteryn:item.tibia.i811";
        let imbuement = "oteryn:item.tibia.i11444";
        for (category, item) in [("delivery", delivery), ("imbuement", imbuement)] {
            assert_eq!(materials.matches(category, item), Some(true));
            assert_eq!(
                materials.matches(&format!("!{category}"), item),
                Some(false)
            );
            assert_eq!(
                materials.matches(category, "oteryn:item.tibia.i0"),
                Some(false)
            );
        }
        assert_eq!(materials.matches("rune", imbuement), None);
    }
}
