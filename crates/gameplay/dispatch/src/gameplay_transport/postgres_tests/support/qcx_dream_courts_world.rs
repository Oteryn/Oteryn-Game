//! Retained Dream Courts map regions shared by the Dream Courts PostgreSQL cases.
use super::TestResult;
use super::fixture::{debug, id};

// Compile the retained repository regions without injecting chest UIDs or appearances.
pub(super) fn retained_world(
    chest: (u16, u16, i8),
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle_compiler::{bundle, compile, source};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let project = source::project_regions(&root, &[(chest.0 / 256, chest.1 / 256)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let (_, mut pins) = crate::map::boot::tests::bundle();
    let identity = oteryn_world_bundle::bundle::read(&crate::map::boot::tests::bundle().0)?
        .manifest
        .identity;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity,
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &registry,
    )?;
    pins.digest = compiled.digest;
    let base = crate::map::load(&compiled.bytes, &pins).map_err(debug)?;
    for (dx, dy) in [
        (-1, 0),
        (0, 1),
        (1, 0),
        (0, -1),
        (-1, 1),
        (1, 1),
        (-1, -1),
        (1, -1),
    ] {
        let start = crate::map::overlay::TilePos {
            x: u16::try_from(i32::from(chest.0) + dx)?,
            y: u16::try_from(i32::from(chest.1) + dy)?,
            floor: chest.2,
        };
        if !base
            .tile(start.x, start.y, start.floor)
            .is_some_and(|tile| tile.walkable())
        {
            continue;
        }
        match crate::map::boot::boot(
            &compiled.bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins.clone(),
                start,
            },
            crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
            crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
            |key| {
                use crate::content::{ReferenceItemField, ReferenceItemType};
                let index = native.item_index()?;
                let revision = index.revision(key)?;
                let reference = index.definition_ref("Item", key, revision)?;
                let profile = native
                    .item_policy(key, revision)
                    .map(|policy| policy.record());
                let pickupable = profile.is_some_and(|profile| {
                    matches!(
                    &profile.semantics.physical, ReferenceItemField::Known(physical)
                    if physical.pickupable == ReferenceItemField::Known(true))
                });
                let door = profile.is_some_and(|profile| matches!(
                    &profile.semantics.classification, ReferenceItemField::Known(classification)
                    if classification.item_type == ReferenceItemField::Known(ReferenceItemType::Door)));
                let attributes = profile.map(|profile| &profile.attributes);
                Some(crate::map::facts::ItemDefinition {
                    reference,
                    pickupable,
                    door,
                    solid: attributes.and_then(|a| a.blocks_movement),
                    blocks_projectile: attributes.and_then(|a| a.blocks_projectile).unwrap_or(true),
                })
            },
        ) {
            Ok(world) => return Ok(world),
            Err(crate::map::boot::BootRefusal::StartNotEnterable) => continue,
            Err(error) => return Err(debug(error)),
        }
    }
    Err("source chest has no enterable adjacent tile".into())
}
