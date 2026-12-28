//! PARITY-ITEM-TRANSFORMS-1: fixed, unbound map furniture rotates through ordinary USE.
//! Durable instances and house interiors remain with their existing custody owners.

use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceTransformKind};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapTargetRefusal, MapViewSource, resolve_map_target,
};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub struct BaseRotation {
    pub key: u64,
    pub before: view::EntryFacts,
    pub after: view::EntryFacts,
}

pub fn explicit_rotation_plan(
    map: &BundleMap,
    native: &NativeGameplayState,
    generation: [u8; 32],
    reset_epoch: u64,
    actor: TilePos,
    target: &WorldObjectTarget,
) -> Result<BaseRotation, UseDisposition> {
    if target.placement.get(..32) != Some(map.overlay.base().digest().as_slice()) {
        return Err(UseDisposition::StaleState);
    }
    let key = target
        .placement
        .get(32..40)
        .and_then(|key| key.try_into().ok())
        .map(u64::from_be_bytes)
        .ok_or(UseDisposition::StaleState)?;
    if view::placement_of(key).is_some_and(|(pos, _)| map.facts.house_tile(pos)) {
        return Err(UseDisposition::Locked);
    }
    plan_rotation(map, native, generation, reset_epoch, actor, target, true)
        .unwrap_or(Err(UseDisposition::NothingToUse))
}

/// Called under the Channel runtime lock, after current session/death and world-action gates.
/// `None` leaves ordinary doors and unsupported objects to their existing route.
#[cfg(any(test, feature = "test-support"))]
pub fn rotate(
    map: &BundleMap,
    native: &NativeGameplayState,
    generation: [u8; 32],
    actor: TilePos,
    target: &WorldObjectTarget,
) -> Option<UseDisposition> {
    Some(
        match plan_rotation(map, native, generation, 0, actor, target, false)? {
            Ok(rotation) => map.facts.rotate_base(
                rotation.key,
                target.expected_revision,
                rotation.before,
                rotation.after,
            ),
            Err(reason) => reason,
        },
    )
}

pub fn plan_rotation(
    map: &BundleMap,
    native: &NativeGameplayState,
    generation: [u8; 32],
    reset_epoch: u64,
    actor: TilePos,
    target: &WorldObjectTarget,
    explicit: bool,
) -> Option<Result<BaseRotation, UseDisposition>> {
    let facts = map.facts.pinned();
    let source = MapViewSource {
        overlay: &map.overlay,
        facts: &facts,
        content_generation: generation,
        reset_epoch,
    };
    let resolved = match resolve_map_target(&source, target, |_| None::<()>) {
        Ok(resolved) => resolved,
        Err(MapTargetRefusal::StateRevisionMismatch) => {
            return Some(Err(UseDisposition::StaleState));
        }
        Err(MapTargetRefusal::Use(disposition)) => return Some(Err(disposition)),
    };
    let tile = view::compose_tile(&map.overlay, &facts, resolved.pos).ok()??;
    let before = tile
        .entries
        .iter()
        .find(|entry| entry.source.key() == view::MapEntryKey::Base(resolved.placement_key))?
        .facts;
    let MapDefinition::Item(reference) = before.definition else {
        return None;
    };
    let index = native.item_index()?;
    let definition =
        oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
            index, reference,
        )?;
    let policy = native
        .item_policy(&definition.production_key, &definition.revision_ref)?
        .record();
    let successor;
    let (key, revision) = if explicit {
        successor = crate::durability::item_rotate::rotation_successor(native, &definition)?;
        (
            successor.production_key.as_str(),
            successor.revision_ref.as_str(),
        )
    } else {
        let ReferenceItemField::Known(transforms) = &policy.semantics.use_transform else {
            return None;
        };
        let to = transforms
            .targets
            .iter()
            .find(|entry| entry.kind == ReferenceTransformKind::Rotate)?;
        let ReferenceItemField::Known(to) = &to.target else {
            return None;
        };
        (to.key.as_str(), to.revision.as_str())
    };
    if !oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable(actor, resolved.pos)
    {
        return Some(Err(UseDisposition::TooFar));
    }
    let output = native.item_policy(key, revision)?.record();
    // Rotation in this slice preserves every collision fact. Containers, beds, doors, floor
    // changes and other special types need their own owner and cannot be used as furniture.
    let plain = |record: &crate::content::native_gameplay::ItemProfileRecord| {
        matches!(&record.semantics.classification, ReferenceItemField::Known(classification)
            if classification.item_type == ReferenceItemField::NotApplicable)
            && matches!(&record.semantics.physical, ReferenceItemField::Known(physical)
                if physical.pickupable == ReferenceItemField::Known(false))
            && matches!(&record.semantics.stack, ReferenceItemField::Known(stack)
                if stack.stackable == ReferenceItemField::Known(false))
            && record.semantics.container == ReferenceItemField::NotApplicable
            && record.semantics.charges == ReferenceItemField::NotApplicable
            && record.semantics.temporal == ReferenceItemField::NotApplicable
    };
    if facts.house_tile(resolved.pos)
        || before.bound
        || !plain(policy)
        || !plain(output)
        || policy.attributes.blocks_movement.is_none()
        || policy.attributes.blocks_movement != output.attributes.blocks_movement
        || policy.attributes.blocks_projectile.is_none()
        || policy.attributes.blocks_projectile != output.attributes.blocks_projectile
        || policy.attributes.has_height != output.attributes.has_height
        || crate::map::floor::palette_mask(oteryn_world_bundle::bundle::Family::Item, key) != 0
    {
        return Some(Err(UseDisposition::NothingToUse));
    }
    let after = view::EntryFacts {
        definition: MapDefinition::Item(index.definition_ref("Item", key, revision)?),
        appearance_id: view::appearance_id(key, None),
        ..before
    };
    Some(Ok(BaseRotation {
        key: resolved.placement_key,
        before,
        after,
    }))
}
