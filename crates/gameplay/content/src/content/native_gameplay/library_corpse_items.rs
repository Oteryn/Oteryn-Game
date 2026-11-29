//! Crystal's corpse chains for the two audited rooms and their physical helpers.
use super::*;

const SOURCE: &[u8] =
    include_bytes!("../../../../../../content/items/definitions/library-corpse-profiles.json");
const ROOTS: &[&str] = &["6023", "12336", "26133", "28601", "36843"];

pub(super) fn qualified_records() -> Result<Vec<ItemProfileRecord>, ContentError> {
    decode(SOURCE)
}

fn decode(source: &[u8]) -> Result<Vec<ItemProfileRecord>, ContentError> {
    let capture: ItemProfilesDocument =
        serde_json::from_slice(source).map_err(|_| invalid("library corpse source records"))?;
    if capture.schema != "OTERYN_NATIVE_ITEM_PROFILES/v1" {
        return Err(invalid("library corpse source schema"));
    }
    Ok(capture.records)
}

pub(super) fn merge(
    base: Option<PinnedGameplayBytes>,
    supplement: Option<PinnedGameplayBytes>,
    item_keys: Option<&PinnedGameplayBytes>,
) -> Result<Option<PinnedGameplayBytes>, ContentError> {
    let Some(supplement) = supplement else {
        return Ok(base);
    };
    let item_keys =
        item_keys.ok_or_else(|| invalid("library corpses require Item keys and loot"))?;
    let base = base.ok_or_else(|| invalid("library corpses require the native Item provider"))?;
    let records = decode(&supplement.bytes)?;
    let keys = super::super::item_ref::ItemDefinitionIndex::decode(&item_keys.bytes)?;
    // Provision only existing identities in an Item and loot generation. The
    // composed rows become part of the existing issued Item provider digest.
    if records.iter().any(|row| {
        let definition = &row.production_definition;
        keys.revision(&definition.production_key) != Some(definition.revision_ref.as_str())
    }) {
        return Err(invalid("library corpse Item identity"));
    }
    let mut profiles: ItemProfilesDocument =
        serde_json::from_slice(&base.bytes).map_err(|_| invalid("library corpse provider"))?;
    for row in records {
        if let Some(existing) = profiles
            .records
            .iter()
            .find(|existing| existing.production_definition == row.production_definition)
        {
            if existing != &row {
                return Err(invalid("library corpse Item definition collision"));
            }
        } else {
            profiles.records.push(row);
        }
    }
    if profiles.records.len() > MAX_ITEM_RECORDS {
        return Err(invalid("library corpse Item count"));
    }
    pin_composed_item_profiles(&profiles).map(Some)
}

pub(super) fn apply_loot_facts(
    loot: &mut super::super::creature_reward::LootTablesSection,
    items: &ItemProfilesDocument,
) {
    use super::super::ReferenceItemField as F;
    for profile in items
        .records
        .iter()
        .filter(|row| ROOTS.contains(&row.production_binding.external_id.as_str()))
    {
        let (F::Known(container), definition) =
            (&profile.semantics.container, &profile.production_definition)
        else {
            continue;
        };
        let F::Known(capacity) = container.capacity else {
            continue;
        };
        if let Some(facts) = loot.items.iter_mut().find(|facts| {
            facts.item.family == definition.family
                && facts.item.key == definition.production_key
                && facts.item.revision == definition.revision_ref
        }) {
            facts.materializable = profile.admission.materializable;
            facts.container_capacity = Some(u32::from(capacity));
        }
    }
}
