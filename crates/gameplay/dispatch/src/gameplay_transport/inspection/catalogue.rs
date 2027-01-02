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
                let mut expected = records(native, index).into_iter().map(|(id, item)| {
                    (oteryn_gameplay_dispatch_items::gameplay_transport::inspection::catalogue::name(item).unwrap_or_default().to_lowercase(),id)
                }).collect::<Vec<_>>();
                expected.sort_unstable();
                let mut cursor = 0;
                for chunk in expected.chunks(oteryn_protocol_oteryn::inspection::MAX_ITEMS).take(2) {
                    let sorted = project(native, index, wire::ordered_items(cursor, 0, "", true).map_err(|e| format!("{e:?}"))?).ok_or("sorted")?;
                    let actual = sorted.items.iter().map(|item| (item.name.to_lowercase(), item.definition_ref)).collect::<Vec<_>>();
                    assert_eq!(actual, chunk);
                    cursor = chunk.last().ok_or("page")?.1;
                }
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
                assert!(reply.items[0].attributes.contains(&("Appearance".into(), "3031".into())));
                assert!(
                    reply.items[0]
                        .attributes
                        .iter()
                        .any(|(key, value)| key == "Drop sources" && value.contains("Race "))
                );
                use crate::content::{ProjectV2ServiceOffer, ProjectV2ServiceOfferDirection};
                use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
                let buy = ProjectV2ServiceOffer {
                    item: gold.authoring.item.clone(),
                    direction: ProjectV2ServiceOfferDirection::BuyFromPlayer,
                    unit_price: 25,
                    count: Some(5),
                    sub_type: None,
                    currency: None,
                    parity_pending: false,
                };
                let sell = ProjectV2ServiceOffer {
                    direction: ProjectV2ServiceOfferDirection::SellToPlayer,
                    unit_price: 8,
                    count: None,
                    ..buy.clone()
                };
                let book = NpcTalkBook::default()
                    .with("npc.b", NpcTalkEntry::new("Bob", None).with_offers(vec![sell]))
                    .with("npc.a", NpcTalkEntry::new("Amy", None).with_offers(vec![buy]));
                let mut detail = reply.items[0].clone();
                let places = [("npc.a".into(), ["Thais".into(), "Carlin".into()].into())].into();
                oteryn_gameplay_dispatch_items::gameplay_transport::inspection::catalogue::add_merchants(native, &book, gold, &mut detail, &places);
                assert!(detail.attributes.contains(&("NPC offers".into(), "Amy buys for 25 gold (count 5) (Carlin)\r\nAmy buys for 25 gold (count 5) (Thais)\r\nBob sells for 8 gold".into())));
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
