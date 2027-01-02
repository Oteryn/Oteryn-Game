//! Five explicit source movement IDs with new reference-only declarations.
//! All movement/event profiles are body-bound, including the protected identities.
use super::*;
#[path = "boss_movement_bindings_pin.rs"]
mod pin;

pub(super) fn qualified_records() -> Result<Vec<ItemProfileRecord>, ContentError> {
    let capture = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/boss-movement-item-profiles.json"
    );
    let packet = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/candidate-bindings/boss-movement-items-candidate.json"
    );
    if hex(sha256(capture)) != pin::CAPTURE_SHA256 || hex(sha256(packet)) != pin::PACKET_SHA256 {
        return Err(invalid("native movement Item source hash"));
    }
    let capture: serde_json::Value =
        serde_json::from_slice(capture).map_err(|_| invalid("native movement Item capture"))?;
    let packet: serde_json::Value = serde_json::from_slice(packet)
        .map_err(|_| invalid("native movement Item binding packet"))?;
    if capture["schema"] != "OTERYN_NATIVE_BOSS_MOVEMENT_ITEMS/v1"
        || packet["schema"] != "OTERYN_NATIVE_BOSS_MOVEMENT_BINDINGS/v1"
        || packet["source_revision"] != "201189f871d23597b82caf88fd611454a2ddefb8"
    {
        return Err(invalid("native movement Item source discriminator"));
    }
    let bindings: Vec<super::super::project::ProjectV2SourceIdentityBinding> =
        serde_json::from_value(packet["bindings"].clone())
            .map_err(|_| invalid("native movement Item exact bindings"))?;
    let items = movement_items()?;
    if bindings.len() != items.additions.len() {
        return Err(invalid("native movement Item binding bound"));
    }
    for (binding, id) in bindings.iter().zip(&items.additions) {
        if binding.external_id != *id
            || binding.source_key != "oteryn:source.crystalserver"
            || binding.source_revision != "201189f871d23597b82caf88fd611454a2ddefb8"
            || binding.identity_namespace != "ots/item_server_id"
            || binding.disposition != super::super::ProjectV2SourceIdentityDisposition::Exact
            || binding.target.family != ProjectV2Family::Item
            || binding.target.key != format!("oteryn:item.tibia.i{id}")
            || binding.target.revision != "definition-r1"
        {
            return Err(invalid("native movement Item source identity"));
        }
    }
    let records: Vec<ItemProfileRecord> = serde_json::from_value(capture["records"].clone())
        .map_err(|_| invalid("native movement Item source profiles"))?;
    if records.len() != items.records.len() {
        return Err(invalid("native movement Item complete closure"));
    }
    for (record, id) in records.iter().zip(&items.records) {
        use super::super::ReferenceItemField as F;
        let binding = &record.production_binding;
        let new = bindings.iter().find(|binding| binding.external_id == *id);
        if binding.external_id != *id
            || binding.disposition != super::super::ProjectV2SourceIdentityDisposition::Exact
            || binding.target.family != ProjectV2Family::Item
            || binding.target.key != format!("oteryn:item.tibia.i{id}")
            || binding.target.revision != "definition-r1"
            || new.is_some_and(|expected| expected != binding)
            || record.production_binding_qualification.as_ref() != new.map(|_| &packet)
            || record.production_definition.family != "Item"
            || record.production_definition.production_key != binding.target.key
            || record.production_definition.revision_ref != binding.target.revision
            || record.admission.materializable != (id != &items.reference_only)
            || (id == &items.reference_only && record.attributes.blocks_movement != Some(false))
            || record.admission.stack_class != NativeItemStackClass::NonStackable
            || record.admission.legal_destinations != [NativeItemDestination::Ground]
            || !matches!(&record.semantics.physical,F::Known(value)
                if value.weight==F::Known(0) && value.movable==F::Known(false) && value.pickupable==F::Known(false))
        {
            return Err(invalid("native movement Item closed Ground policy"));
        }
    }
    Ok(records)
}

/// Existing protected identities must compare exactly; only the separately
/// declared five genuinely new references may be inserted.
pub(super) fn admit_exact_bindings(
    admitted: &mut BTreeMap<String, crate::content::project::ProjectV2SourceIdentityBinding>,
    records: &[ItemProfileRecord],
) -> Result<(), ContentError> {
    let items = movement_items()?;
    for record in records {
        let binding = &record.production_binding;
        let added = items.additions.contains(&binding.external_id);
        if !added && items.records.contains(&binding.external_id) {
            if admitted.get(&binding.external_id) != Some(binding) {
                return Err(invalid("native movement protected Item binding changed"));
            }
        } else if added {
            if admitted
                .insert(binding.external_id.clone(), binding.clone())
                .is_some()
            {
                return Err(invalid("native movement new Item binding conflict"));
            }
        } else {
            return Err(invalid("native movement unregistered Item binding"));
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MovementItems {
    additions: [String; 5],
    records: [String; 15],
    reference_only: String,
}

static MOVEMENT_ITEMS: std::sync::LazyLock<Result<MovementItems, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/items/boss-movement.json"
        ))
    });

#[test]
fn movement_items_loads() -> Result<(), &'static serde_json::Error> {
    let data = MOVEMENT_ITEMS.as_ref()?;
    assert!(data.records.contains(&data.reference_only));
    assert!(data.additions.iter().all(|key| data.records.contains(key)));
    Ok(())
}

fn movement_items() -> Result<&'static MovementItems, ContentError> {
    MOVEMENT_ITEMS
        .as_ref()
        .map_err(|_| invalid("native movement Item identities"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn imports() -> Result<
        BTreeMap<String, crate::content::project::ProjectV2SourceIdentityBinding>,
        ContentError,
    > {
        let data: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../../../../imports/crystalserver/bindings/items.json"
        ))
        .map_err(|_| invalid("test protected imported Item bindings"))?;
        let rows: Vec<crate::content::project::ProjectV2SourceIdentityBinding> =
            serde_json::from_value(data["bindings"].clone())
                .map_err(|_| invalid("test exact Item binding records"))?;
        Ok(rows
            .into_iter()
            .map(|row| (row.external_id.clone(), row))
            .collect())
    }
    #[test]
    fn srx3_movement_binding_closure_reuses_exact_ten_and_only_inserts_five_without_factory()
    -> Result<(), ContentError> {
        let rows = qualified_records()?;
        assert_eq!(rows.len(), 15);
        let mut map = imports()?;
        let count = map.len();
        admit_exact_bindings(&mut map, &rows)?;
        assert_eq!(map.len(), count + 5);
        for row in rows {
            assert_eq!(
                map.get(&row.production_binding.external_id),
                Some(&row.production_binding)
            );
        }
        Ok(())
    }
    #[test]
    fn srx3_movement_binding_closure_rejects_changed_protected_and_duplicate_new_without_factory()
    -> Result<(), ContentError> {
        let rows = qualified_records()?;
        for id in [
            "6383", "20121", "23726", "23727", "23728", "25051", "33004", "37000", "43294", "43295",
        ] {
            let mut map = imports()?;
            let row = map
                .get_mut(id)
                .ok_or_else(|| invalid("test protected existing identity"))?;
            row.target.key = "oteryn:item.tibia.i100".into();
            assert!(
                admit_exact_bindings(&mut map, &rows).is_err(),
                "changed protected{id}"
            );
        }
        for id in ["43589", "43590", "42851", "42853", "43625"] {
            let mut map = imports()?;
            let row = rows
                .iter()
                .find(|row| row.production_binding.external_id == *id)
                .ok_or_else(|| invalid("test genuine new identity"))?;
            map.insert(id.into(), row.production_binding.clone());
            assert!(
                admit_exact_bindings(&mut map, &rows).is_err(),
                "duplicate new{id}"
            );
        }
        let mut unknown = rows[0].clone();
        unknown.production_binding.external_id = "99999".into();
        assert!(admit_exact_bindings(&mut imports()?, &[unknown]).is_err());
        Ok(())
    }
}
