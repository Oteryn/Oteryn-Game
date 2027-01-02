//! Public Item templates and inverse loot sources from the admitted content pin.

pub mod page_catalogue;

use crate::content::ReferenceItemField::Known;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_protocol_oteryn::inspection::catalogue::Query;
use oteryn_protocol_oteryn::inspection::{InspectedItem, Reply, catalogue as wire};
use std::collections::{BTreeMap, BTreeSet};

pub async fn inspect(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    query: Query,
) -> Option<Reply> {
    let runtime = owner.runtime.lock().await;
    if !oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current(
        &runtime, admitted,
    ) {
        return None;
    }
    let index = pinned_index(&runtime, owner.active_generation)?;
    drop(runtime);
    project(owner.active_generation?.native_gameplay()?, index, query)
}

pub fn native_category(record: &ItemProfileRecord) -> &str {
    record
        .authoring
        .taxonomy
        .as_ref()
        .map_or("Other", |taxonomy| taxonomy.primary.as_str())
}

pub fn name(record: &ItemProfileRecord) -> Option<&str> {
    let Known(presentation) = &record.semantics.presentation else {
        return None;
    };
    let Known(name) = &presentation.name else {
        return None;
    };
    Some(name)
}

pub fn records<'a>(
    native: &'a NativeGameplayState,
    index: &ItemDefinitionIndex,
) -> Vec<(u32, &'a ItemProfileRecord)> {
    let mut records: Vec<_> = native
        .item_profiles()
        .filter(|r| {
            r.admission.materializable && name(r).is_some_and(|name| !name.trim().is_empty())
        })
        .filter_map(|r| {
            let definition = &r.production_definition;
            Some((
                index
                    .definition_ref(
                        &definition.family,
                        &definition.production_key,
                        &definition.revision_ref,
                    )?
                    .get(),
                r,
            ))
        })
        .collect();
    records.sort_by_key(|(reference, _)| *reference);
    records
}

pub fn browse_category<'a>(record: &'a ItemProfileRecord, categories: &[&str]) -> &'a str {
    let category = native_category(record);
    if categories.binary_search(&category).is_ok() {
        category
    } else {
        "Other"
    }
}

fn add_visuals(item: &mut InspectedItem, record: &ItemProfileRecord) {
    use oteryn_protocol_oteryn::inspection::MAX_ATTRIBUTES;
    let appearance = crate::map::view::appearance_id(
        &record.production_definition.production_key,
        record.production_binding.external_id.parse().ok(),
    );
    if appearance != 0 && item.attributes.len() < MAX_ATTRIBUTES {
        item.attributes
            .push(("Appearance".into(), appearance.to_string()));
    }
    // A public template has no forged instance tier.
    if let Some(forge) = &record.authoring.forge
        && item.attributes.len() < MAX_ATTRIBUTES
    {
        item.attributes
            .push(("Maximum tier".into(), forge.max_tier.to_string()));
    }
}

pub(super) async fn detail(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    definition: &crate::durability::item_mint::TypedDefinitionRef,
) -> Option<InspectedItem> {
    let mut item = super::project(owner, 0, definition, 1, None).await?;
    let native = owner.active_generation?.native_gameplay()?;
    let record = native
        .item_policy(&definition.production_key, &definition.revision_ref)?
        .record();
    add_visuals(&mut item, record);
    if let Some(book) = owner.states.chat.npc_talk() {
        let mut places = BTreeMap::<String, BTreeSet<String>>::new();
        if let Some(map) = owner.bundle_map() {
            let table = &map.overlay.base().subareas;
            let sellers: BTreeSet<_> = book
                .keyed_entries()
                .filter(|(_, entry)| {
                    entry
                        .offers()
                        .iter()
                        .any(|o| o.item == record.authoring.item)
                })
                .map(|(key, _)| key)
                .collect();
            if !sellers.is_empty() && !table.runs.is_empty() {
                let locations: Vec<_> = owner
                    .root
                    .without_holder_reservation(owner.runtime.lock())
                    .await
                    .npc_atlas_positions()
                    .filter(|(key, _)| sellers.contains(*key))
                    .map(|(key, at)| (key.to_owned(), at))
                    .collect();
                for (key, at) in locations {
                    let (Ok(x), Ok(y), Ok(z)) = (
                        u16::try_from(at.x),
                        u16::try_from(at.y),
                        i8::try_from(at.floor),
                    ) else {
                        continue;
                    };
                    // The atlas uses positive global z, the bundle uses signed floors.
                    let Some((parent, area)) =
                        z.checked_neg().and_then(|floor| table.resolve(x, y, floor))
                    else {
                        continue;
                    };
                    let resolve = |id| {
                        table
                            .areas
                            .binary_search_by_key(&id, |a| a.id)
                            .ok()
                            .map(|i| &table.areas[i])
                    };
                    if let Some(place) = resolve(area) {
                        let name = resolve(parent)
                            .filter(|a| a.hometown && !place.hometown)
                            .unwrap_or(place);
                        places.entry(key).or_default().insert(name.name.clone());
                    }
                }
            }
        }
        add_merchants(native, book, record, &mut item, &places);
    }
    Some(item)
}

pub fn add_merchants(
    native: &NativeGameplayState,
    book: &oteryn_gameplay_npc::npc_talk::NpcTalkBook,
    record: &ItemProfileRecord,
    item: &mut InspectedItem,
    places: &BTreeMap<String, BTreeSet<String>>,
) {
    use crate::content::ProjectV2ServiceOfferDirection::{BuyFromPlayer, SellToPlayer};
    use oteryn_protocol_oteryn::inspection::{MAX_ATTRIBUTES, MAX_TEXT_BYTES};
    let mut quotes = BTreeSet::new();
    for (key, trader) in book.keyed_entries() {
        for offer in trader.offers() {
            if offer.item != record.authoring.item {
                continue;
            }
            let direction = match offer.direction {
                BuyFromPlayer => "buys",
                SellToPlayer => "sells",
            };
            let currency = offer.currency.as_ref().map_or("gold", |currency| {
                native
                    .item_policy(&currency.key, &currency.revision)
                    .and_then(|p| name(p.record()))
                    .unwrap_or(&currency.key)
            });
            let mut line = format!(
                "{} {direction} for {} {currency}",
                trader.name, offer.unit_price
            );
            if let Some(count) = offer.count.filter(|count| *count > 1) {
                line.push_str(&format!(" (count {count})"));
            }
            if let Some(subtype) = offer.sub_type {
                line.push_str(&format!(" (subtype {subtype})"));
            }
            if let Some(names) = places.get(key).filter(|names| !names.is_empty()) {
                for place in names {
                    quotes.insert(format!("{line} ({place})"));
                }
            } else {
                quotes.insert(line);
            }
        }
    }
    let mut lines = String::new();
    for quote in quotes {
        if quote.len() > MAX_TEXT_BYTES {
            continue;
        }
        if !lines.is_empty() && lines.len() + 2 + quote.len() > MAX_TEXT_BYTES {
            if item.attributes.len() >= MAX_ATTRIBUTES {
                return;
            }
            item.attributes
                .push(("NPC offers".into(), std::mem::take(&mut lines)));
        }
        if !lines.is_empty() {
            lines.push_str("\r\n");
        }
        lines.push_str(&quote);
    }
    if !lines.is_empty() && item.attributes.len() < MAX_ATTRIBUTES {
        item.attributes.push(("NPC offers".into(), lines));
    }
}

pub fn template(
    record: &ItemProfileRecord,
    reference: u32,
    category: &str,
) -> Option<InspectedItem> {
    let mut item = InspectedItem {
        slot: 0,
        definition_ref: reference,
        count: 1,
        tier: 0,
        name: name(record)?.into(),
        attributes: vec![("Category".into(), category.into())],
    };
    add_visuals(&mut item, record);
    Some(item)
}

pub fn project(
    native: &NativeGameplayState,
    index: &ItemDefinitionIndex,
    query: Query,
) -> Option<Reply> {
    let records = records(native, index);
    let mut items = Vec::new();
    match query {
        Query::Items {
            after,
            category: selected,
            alphabetical,
            ..
        } => {
            let mut categories: Vec<_> = records
                .iter()
                .map(|(_, r)| native_category(r))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if categories.iter().any(|name| name.contains('|')) {
                return None;
            }
            if categories.len() > wire::MAX_CATEGORIES {
                // The legacy numeric filter has 64 choices. Keep every item
                // browsable by folding excess taxonomy classes into Other.
                categories.retain(|name| *name != "Other");
                categories.truncate(wire::MAX_CATEGORIES - 1);
                categories.push("Other");
                categories.sort_unstable();
            }
            let category_text = categories.join("|");
            if category_text.len() > 1024 || usize::from(selected) > categories.len() {
                return None;
            }
            let selected = selected
                .checked_sub(1)
                .and_then(|i| categories.get(usize::from(i)));
            let search = wire::search(query).ok()?.to_lowercase();
            let mut matches = Vec::new();
            for (reference, record) in &records {
                if !alphabetical && *reference <= after
                    || selected
                        .is_some_and(|selected| *selected != browse_category(record, &categories))
                {
                    continue;
                }
                let normalized = name(record)?.to_lowercase();
                if normalized.contains(&search) {
                    matches.push((normalized, *reference, *record));
                    if !alphabetical
                        && matches.len() > oteryn_protocol_oteryn::inspection::MAX_ITEMS
                    {
                        break;
                    }
                }
            }
            if alphabetical {
                // A reference identifies the last (name, reference) key on this immutable pin.
                if after != 0 {
                    let cursor = matches.iter().find(|(_, id, _)| *id == after)?.0.clone();
                    matches.retain(|(name, id, _)| (name, *id) > (&cursor, after));
                }
                let order = |a: &(String, u32, &ItemProfileRecord),
                             b: &(String, u32, &ItemProfileRecord)| {
                    (&a.0, a.1).cmp(&(&b.0, b.1))
                };
                let limit = oteryn_protocol_oteryn::inspection::MAX_ITEMS;
                if matches.len() > limit {
                    matches.select_nth_unstable_by(limit, order);
                    matches.truncate(limit + 1);
                }
                matches.sort_unstable_by(order);
            }
            let more = matches.len() > oteryn_protocol_oteryn::inspection::MAX_ITEMS;
            matches.truncate(oteryn_protocol_oteryn::inspection::MAX_ITEMS);
            let next = more
                .then(|| matches.last().map(|(_, reference, _)| *reference))
                .flatten();
            for (_, reference, record) in matches {
                items.push(template(
                    record,
                    reference,
                    browse_category(record, &categories),
                )?);
            }
            if let Some(first) = items.first_mut() {
                first
                    .attributes
                    .push(("Catalogue categories".into(), category_text));
                if let Some(next) = next {
                    first
                        .attributes
                        .push(("Catalogue next".into(), next.to_string()));
                }
            }
        }
        Query::Drops { reference, after } => {
            let (_, record) = records.iter().find(|(id, _)| *id == reference)?;
            let mut item = template(record, reference, native_category(record))?;
            let races = oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::canonical_races()?;
            let mut sources = Vec::new();
            for (ordinal, race) in races.iter().enumerate().skip(usize::from(after)) {
                let Ok(row) = native.reward_table().row(race.key()) else {
                    continue;
                };
                if !drops(
                    &row.loot_table.entries,
                    &record.production_definition.production_key,
                ) {
                    continue;
                }
                let Some(policy) = native
                    .policies()
                    .policies()
                    .iter()
                    .find(|p| p.definition_key == race.key())
                else {
                    continue;
                };
                sources.push(((ordinal + 1) as u16, policy.display_name.as_str()));
                if sources.len() == 7 {
                    break;
                }
            }
            let more = sources.len() > 6;
            sources.truncate(6);
            if more && let Some((ordinal, _)) = sources.last() {
                item.attributes
                    .push(("Catalogue drop next".into(), ordinal.to_string()));
            }
            let sources = if sources.is_empty() {
                "No admitted creature drop sources".into()
            } else {
                sources
                    .iter()
                    .map(|(race, name)| format!("Race {race}: {name}"))
                    .collect::<Vec<_>>()
                    .join("\r\n")
            };
            item.attributes.push(("Drop sources".into(), sources));
            items.push(item);
        }
    }
    let reply = Reply {
        catalogue: None,
        status: 1,
        items,
        requests: Vec::new(),
    };
    oteryn_protocol_oteryn::inspection::encode_reply(&reply).ok()?;
    Some(reply)
}

pub fn drops(entries: &[crate::domain::loot_data::LootTableEntry], key: &str) -> bool {
    entries.iter().any(|entry| {
        entry.probability_ppm != Some(0)
            && (entry.item.production_key == key || drops(&entry.details.children, key))
    })
}
