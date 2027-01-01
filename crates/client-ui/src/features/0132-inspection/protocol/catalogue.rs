use super::{InspectedItem, Panel, Reply, Request};
use oteryn_client_runtime::discovery::inspection::catalogue::Query;
/// Items one browse keeps while the player scrolls; the server sends them ten at a time.
const MAX_ITEMS: usize = 2050;
fn value<'a>(item: Option<&'a InspectedItem>, key: &str) -> Result<Option<&'a str>, &'static str> {
    let mut values = item
        .into_iter()
        .flat_map(|item| &item.attributes)
        .filter(|(name, _)| name == key);
    let result = values.next().map(|(_, value)| value.as_str());
    if values.next().is_some() {
        return Err("Duplicate catalogue metadata");
    }
    Ok(result)
}
pub(super) fn apply(panel: &mut Panel, reply: &mut Reply) -> Result<(), &'static str> {
    if matches!(
        panel.last_request,
        Some(Request::CatalogueQuery(Query::Items { .. }))
    ) {
        panel.catalogue_query = None;
        panel.catalogue_page = None;
        panel.clear_sources();
    }
    match panel.last_request {
        Some(Request::CatalogueQuery(
            query @ Query::Items {
                after,
                category,
                alphabetical,
                ..
            },
        )) => {
            let next: Option<u32> = value(reply.items.first(), "Catalogue next")?
                .map(str::parse)
                .transpose()
                .map_err(|_| "Invalid catalogue cursor")?;
            let categories: Vec<String> = value(reply.items.first(), "Catalogue categories")?
                .map(|names| names.split('|').map(str::to_owned).collect())
                .unwrap_or_else(|| panel.catalogue_query_categories.clone());
            if categories.len() > 64
                || categories
                    .iter()
                    .any(|name| name.is_empty() || name.len() > 128)
                || categories.windows(2).any(|w| w[0] >= w[1])
                || usize::from(category) > categories.len()
            {
                return Err("Invalid catalogue categories");
            }
            let key = |item: &InspectedItem| (item.name.to_lowercase(), item.definition_ref);
            let invalid = if alphabetical {
                let mut previous = if after == 0 {
                    None
                } else {
                    Some(key(panel
                        .catalogue
                        .get(&after)
                        .ok_or("Unknown catalogue cursor")?))
                };
                let mut seen = std::collections::BTreeSet::new();
                reply.items.iter().any(|item| {
                    let current = key(item);
                    let invalid = item.definition_ref == after
                        || !seen.insert(item.definition_ref)
                        || previous.as_ref().is_some_and(|prev| prev >= &current);
                    previous = Some(current);
                    invalid
                })
            } else {
                reply.items.iter().any(|item| item.definition_ref <= after)
                    || reply
                        .items
                        .windows(2)
                        .any(|w| w[0].definition_ref >= w[1].definition_ref)
            };
            if invalid
                || next.is_some_and(|n| {
                    reply
                        .items
                        .last()
                        .is_none_or(|item| item.definition_ref != n)
                })
            {
                return Err("Invalid catalogue page order");
            }
            panel.catalogue_items_query = Some(query);
            panel.catalogue_loaded = true;
            panel.catalogue_query_categories = categories;
            panel.catalogue_next = next;
            // A later page joins the rows the player has scrolled through.
            if after == 0 {
                panel.catalogue.clear();
                panel.catalogue_cut = false;
                panel.catalogue_drop_next = None;
                panel.catalogue_market = None;
                panel.catalogue_definition = reply
                    .items
                    .first()
                    .map_or_else(String::new, |item| item.definition_ref.to_string());
            }
        }
        Some(Request::CatalogueQuery(Query::Drops { reference, after })) => {
            if reply.items.len() != 1 || reply.items[0].definition_ref != reference {
                return Err("Mismatched drop sources");
            }
            let next: Option<u16> = value(reply.items.first(), "Catalogue drop next")?
                .map(str::parse)
                .transpose()
                .map_err(|_| "Invalid drop source cursor")?;
            if next.is_some_and(|n| n <= after || n > 1024) {
                return Err("Invalid drop source page order");
            }
            panel.catalogue_drop_next = next;
            panel.catalogue_definition = reference.to_string();
        }
        Some(Request::Catalogue(reference)) => {
            let [item] = reply.items.as_slice() else {
                return Err("Invalid catalogue detail reply");
            };
            if item.definition_ref != reference {
                return Err("Mismatched catalogue item");
            }
            panel
                .inspected_items
                .retain(|seen| seen.definition_ref != reference);
            if panel.inspected_items.len()
                == oteryn_client_runtime::weapon_proficiency::PROFICIENCY_CATALOGUE_PAGE_SIZE
            {
                panel.inspected_items.pop_front();
            }
            panel.inspected_items.push_back(item.clone());
            panel.catalogue_definition = reference.to_string();
            panel.catalogue_drop_next = None;
        }
        _ => return Ok(()),
    }
    let browse = matches!(
        panel.last_request,
        Some(Request::CatalogueQuery(Query::Items { .. }))
    );
    for item in &mut reply.items {
        if !item
            .attributes
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("category"))
            && let Some(category) = panel
                .catalogue
                .get(&item.definition_ref)
                .and_then(|cached| {
                    cached
                        .attributes
                        .iter()
                        .find(|(key, _)| key.eq_ignore_ascii_case("category"))
                })
        {
            item.attributes.push(category.clone());
        }

        item.attributes.retain(|(key, _)| {
            !matches!(
                key.as_str(),
                "Catalogue next" | "Catalogue categories" | "Catalogue drop next"
            )
        });
        if panel.catalogue.contains_key(&item.definition_ref) || panel.catalogue.len() < MAX_ITEMS {
            if matches!(
                panel.last_request,
                Some(Request::CatalogueQuery(Query::Drops { .. }))
            ) && let Some(cached) = panel.catalogue.get_mut(&item.definition_ref)
            {
                cached.attributes.retain(|(key, _)| key != "Drop sources");
                cached.attributes.extend(
                    item.attributes
                        .iter()
                        .filter(|(key, _)| key == "Drop sources")
                        .cloned(),
                );
            } else {
                panel.catalogue.insert(item.definition_ref, item.clone());
            }
        } else if browse {
            panel.catalogue_cut = true;
        }
    }
    if browse && panel.catalogue.len() >= MAX_ITEMS && panel.catalogue_next.take().is_some() {
        panel.catalogue_cut = true;
    }
    Ok(())
}
