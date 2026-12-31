//! Public Item templates and inverse loot sources from the admitted content pin.
use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::catalogue::{
    native_category, project, records,
};
use oteryn_protocol_oteryn::inspection::catalogue as wire;
use oteryn_protocol_oteryn::inspection::catalogue::Query;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn item_catalogue_projects_real_search_categories_and_inverse_loot()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let mut id = [1; 16];
                id[6] = 0x70;
                id[8] = 0x80;
                let world =
                    crate::foundation::WorldId::decode(&id).map_err(|e| format!("{e:?}"))?;
                let (controller, _) =
                    crate::content::native_gameplay::test_support::activated_with_loot_tables(
                        world, None,
                    );
                let native = controller
                    .active()
                    .and_then(|a| a.native_gameplay())
                    .ok_or("native fixture")?;
                let index = native.item_index().ok_or("item index")?;
                let page = project(
                    native,
                    index,
                    wire::items(0, 0, "").map_err(|e| format!("{e:?}"))?,
                )
                .ok_or("item page")?;
                assert!(!page.items.is_empty());
                let first = &page.items[0];
                let categories: Vec<_> = first
                    .attributes
                    .iter()
                    .find(|(key, _)| key == "Catalogue categories")
                    .ok_or("categories")?
                    .1
                    .split('|')
                    .collect();
                assert_eq!(categories.len(), wire::MAX_CATEGORIES);
                let (overflow_ref, _) = records(native, index)
                    .into_iter()
                    .find(|(_, record)| !categories.contains(&native_category(record)))
                    .ok_or("fixture must exercise category overflow")?;
                let other = u8::try_from(
                    categories
                        .iter()
                        .position(|name| *name == "Other")
                        .ok_or("Other category")?
                        + 1,
                )?;
                let overflow = project(
                    native,
                    index,
                    wire::items(overflow_ref - 1, other, "").map_err(|e| format!("{e:?}"))?,
                )
                .ok_or("overflow category page")?;
                assert_eq!(
                    overflow
                        .items
                        .first()
                        .ok_or("overflow item")?
                        .definition_ref,
                    overflow_ref
                );
                assert!(overflow.items.iter().all(|item| {
                    item.attributes
                        .iter()
                        .any(|(key, value)| key == "Category" && value == "Other")
                }));
                let searched = project(
                    native,
                    index,
                    wire::items(0, 0, &first.name).map_err(|e| format!("{e:?}"))?,
                )
                .ok_or("search")?;
                assert!(searched.items.iter().all(|item| {
                    item.name
                        .to_lowercase()
                        .contains(&first.name.to_lowercase())
                }));
                let gold = native
                    .item_policy_for_source_id(3031)
                    .ok_or("gold")?
                    .record();
                let reference = index
                    .definition_ref(
                        "Item",
                        &gold.production_definition.production_key,
                        &gold.production_definition.revision_ref,
                    )
                    .ok_or("gold reference")?;
                let reply = project(
                    native,
                    index,
                    Query::Drops {
                        reference: reference.get(),
                        after: 0,
                    },
                )
                .ok_or("gold drop sources")?;
                assert!(
                    reply.items[0]
                        .attributes
                        .iter()
                        .any(|(key, value)| key == "Drop sources" && value.contains("Race "))
                );
                Ok(())
            })?
            .join()
            .map_err(|_| "item catalogue test thread panicked")?
    }
}

#[path = "page_catalogue.rs"]
mod page_catalogue;
#[allow(unused_imports)]
pub(super) use page_catalogue::category;
pub(super) use page_catalogue::project_page;
