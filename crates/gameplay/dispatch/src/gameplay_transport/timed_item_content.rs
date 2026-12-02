//! Read timed values and paired forms only from the admitted native generation.
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{
    ReferenceItemField, ReferenceItemSemantics, ReferenceItemTarget, ReferenceTemporalMode,
    ReferenceTransformKind,
};
use crate::domain::timed_item_host::resolve_timed_definition;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_state::{TimedDefinitionFacts, TimedExpiryTarget};

/// I05 keeps these effects closed until invisibility/regeneration are hosted.
/// Crystal 201189f items.xml:6917,6948,7468 supplies their physical identities;
/// E12 admitting those identities for Trader custody cannot activate equipment.
pub(super) fn unhosted_equipment_effect(production_key: &str) -> bool {
    matches!(
        production_key,
        "oteryn:item.tibia.i3049"
            | "oteryn:item.tibia.i3052"
            | "oteryn:item.tibia.i3089"
            | "oteryn:item.tibia.i3098"
    )
}

fn typed(target: &ReferenceItemTarget) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: target.key.clone(),
        revision_ref: target.revision.clone(),
    }
}
fn transform(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
    kind: ReferenceTransformKind,
) -> Option<TypedDefinitionRef> {
    let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
    let ReferenceItemField::Known(transforms) = &policy.record().semantics.use_transform else {
        return None;
    };
    transforms.targets.iter().find_map(|entry| {
        if entry.kind != kind {
            return None;
        }
        match &entry.target {
            ReferenceItemField::Known(target) => Some(typed(target)),
            _ => None,
        }
    })
}

pub(super) fn has_equip_target(semantics: &ReferenceItemSemantics) -> bool {
    matches!(&semantics.use_transform, ReferenceItemField::Known(transforms)
        if transforms.targets.iter().any(|entry| entry.kind == ReferenceTransformKind::Equip
            && matches!(entry.target, ReferenceItemField::Known(_))))
}

/// Equipped forms are resolved from the same admitted pair as their timed budget.
/// Custody retains the base definition and instance; the active form is a worn view.
pub(super) fn equipped_definition(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<TypedDefinitionRef> {
    if unhosted_equipment_effect(&definition.production_key) {
        return None;
    }
    let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
    if has_equip_target(&policy.record().semantics) {
        let active = transform(native, definition, ReferenceTransformKind::Equip)?;
        if native
            .item_policy(&active.production_key, &active.revision_ref)
            .is_some()
            && facts(native, definition).is_some()
        {
            return Some(active);
        }
        Some(definition.clone())
    } else {
        Some(definition.clone())
    }
}

/// Inactive equip forms take their full values from the admitted paired active definition.
pub(super) fn facts(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<(TimedDefinitionFacts, Option<TimedExpiryTarget>)> {
    if unhosted_equipment_effect(&definition.production_key) {
        return None;
    }
    let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
    if matches!(&policy.record().semantics.temporal, ReferenceItemField::Known(temporal)
        if temporal.consumption_mode == ReferenceItemField::Known(ReferenceTemporalMode::DurableAbsoluteDeadline))
    {
        return None;
    }
    let reference =
        ReferenceItemTarget::new(&definition.production_key, &definition.revision_ref).ok()?;
    let resolved = resolve_timed_definition(&reference, &policy.record().semantics).ok()?;
    let resolved = match resolved {
        Some(resolved) => resolved,
        None => {
            let active = transform(native, definition, ReferenceTransformKind::Equip)?;
            let policy = native.item_policy(&active.production_key, &active.revision_ref)?;
            resolve_timed_definition(
                &ReferenceItemTarget::new(&active.production_key, &active.revision_ref).ok()?,
                &policy.record().semantics,
            )
            .ok()??
        }
    };
    let target = resolved.decay_target.map(|target| {
        let definition = typed(&target);
        let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
        let full = resolve_timed_definition(&target, &policy.record().semantics)
            .ok()?
            .map(|t| t.full);
        Some(TimedExpiryTarget {
            definition,
            full,
            lit_continuous: false,
        })
    });
    let target = match target {
        None => None,
        Some(Some(target)) => Some(target),
        Some(None) => return None,
    };
    Some((
        TimedDefinitionFacts {
            definition: definition.clone(),
            full: resolved.full,
            lit_continuous: false,
        },
        target,
    ))
}

pub(super) fn supported(active: Option<&crate::content::ActiveGeneration>) -> bool {
    let Some(native) = active.and_then(|active| active.native_gameplay()) else {
        return false;
    };
    let Some(index) = native.item_index() else {
        return false;
    };
    ["oteryn:item.tibia.i3081", "oteryn:item.tibia.i6529"]
        .iter()
        .all(|key| {
            let Some(revision) = index.revision(key) else {
                return false;
            };
            facts(
                native,
                &TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: (*key).into(),
                    revision_ref: revision.into(),
                },
            )
            .is_some()
        })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "timed_item_content_crystal_parity_tests.rs"]
mod crystal_parity_tests;
