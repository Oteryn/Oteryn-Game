//! Resolve view metadata exclusively from the active item pin and admitted trader book.
use crate::content::{ReferenceItemField::Known, native_gameplay::NativeGameplayState};
use crate::durability::character_stash::{StashBrowseCatalogue, StashCatalogueEntry};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_items::imbuement::IMBUEMENT_RECIPES;
use oteryn_gameplay_quests::quest::task_board::full::DELIVERY_ITEMS;
use oteryn_protocol_oteryn::stash::StashFilter;
use std::{collections::BTreeSet, sync::OnceLock};

pub(in crate::gameplay_transport) fn catalogue<'a>(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{
        ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection,
        native_gameplay::{NativeGameplayInput, compile_native_gameplay, decode},
    };
    use crate::gameplay_transport::npc_talk::NpcTalkEntry;

    #[test]
    fn supply_categories_combine_with_search_trader_and_exclusions()
    -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                exercise_catalogue().map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "stash catalogue test panicked")??;
        Ok(())
    }

    fn exercise_catalogue() -> Result<(), Box<dyn std::error::Error>> {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let mut input = NativeGameplayInput::from_manifest(&manifest)?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let native =
            decode(&compile_native_gameplay(room.compiled(), &input)?.server_artifact)?.state;

        let ingredients: BTreeSet<_> = IMBUEMENT_RECIPES
            .iter()
            .flat_map(|recipe| recipe.materials.iter().map(|(key, _)| *key))
            .collect();
        let delivery = DELIVERY_ITEMS
            .iter()
            .filter_map(|item| native.item_policy_for_source_id(u32::from(item.item_id)))
            .map(|policy| policy.record())
            .find(|item| !ingredients.contains(item.production_definition.production_key.as_str()))
            .ok_or("delivery-only item")?;
        let delivered_keys: BTreeSet<_> = DELIVERY_ITEMS
            .iter()
            .filter_map(|item| native.item_policy_for_source_id(u32::from(item.item_id)))
            .map(|policy| {
                policy
                    .record()
                    .production_definition
                    .production_key
                    .as_str()
            })
            .collect();
        let imbuement = native
            .item_profiles()
            .find(|item| {
                let key = item.production_definition.production_key.as_str();
                ingredients.contains(key) && !delivered_keys.contains(key)
            })
            .ok_or("imbuement-only item")?;

        let book = NpcTalkBook::default().with(
            "npc.test",
            NpcTalkEntry::new("Sam", None).with_offers(
                [delivery, imbuement]
                    .into_iter()
                    .map(|item| ProjectV2ServiceOffer {
                        item: item.authoring.item.clone(),
                        direction: ProjectV2ServiceOfferDirection::BuyFromPlayer,
                        unit_price: 1,
                        currency: None,
                        count: None,
                        sub_type: None,
                        parity_pending: false,
                    })
                    .collect(),
            ),
        );
        for (category, item, other) in [
            ("delivery", delivery, "imbuement"),
            ("imbuement", imbuement, "delivery"),
        ] {
            let key = &item.production_definition.production_key;
            for (category, search, trader, expected) in [
                (category.to_uppercase(), key.as_str(), "SAM", true),
                (category.into(), "absent search", "Sam", false),
                (category.into(), key, "absent trader", false),
                (format!("!{category}"), key, "Sam", false),
                (format!("!{other}"), key, "Sam", true),
                (format!("{category};!{other}"), key, "Sam", true),
                (format!("{category};!{category}"), key, "Sam", false),
                ("!delivery;!imbuement".into(), key, "Sam", false),
            ] {
                let filter = StashFilter {
                    category,
                    search: search.into(),
                    trader: trader.into(),
                    ..Default::default()
                };
                let rows = catalogue(&native, Some(&book), &filter).entries;
                assert_eq!(
                    rows.iter().filter(|entry| entry.matched).count(),
                    usize::from(expected),
                    "{filter:?}"
                );
                assert_eq!(
                    rows.iter().any(|entry| entry.key == *key && entry.matched),
                    expected,
                    "{filter:?}"
                );
            }
        }
        let rune = native
            .item_profiles()
            .find(|record| {
                matches!(&record.semantics.classification, Known(classification)
                    if classification.item_type == Known(crate::content::ReferenceItemType::Rune))
                    && !delivered_keys
                        .contains(record.production_definition.production_key.as_str())
            })
            .ok_or("rune outside the delivery list")?;
        let rune_filter = StashFilter {
            category: "rune ;!delivery".into(),
            search: rune.production_definition.production_key.clone(),
            ..Default::default()
        };
        let resolved = catalogue(&native, None, &rune_filter);
        assert!(!resolved.key_fallback);
        assert!(resolved.entries.iter().any(|entry| {
            entry.key == rune.production_definition.production_key && entry.matched
        }));

        let historical = catalogue(
            &native,
            None,
            &StashFilter {
                category: " !delivery ; !imbuement ".into(),
                search: "ITEM.039".into(),
                ..Default::default()
            },
        );
        assert!(historical.key_fallback);
        assert_eq!(
            historical.excluded_keys,
            delivered_keys.union(&ingredients).copied().collect()
        );
        assert!(!historical.excluded_keys.contains("item.039"));
        Ok(())
    }
}
