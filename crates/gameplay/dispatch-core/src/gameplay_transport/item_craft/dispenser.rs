//! Core part of `gameplay_transport::item_craft::dispenser`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::MapFacts;
use super::*;
use crate::durability::item_loop_move::LoopGround;
use crate::durability::map_item_mint::MAP_DISPENSER_KEY;
use crate::durability::map_item_mint::MapItemMintRequest;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::world_map::MapHandleTarget;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::gameplay_transport::world_map::resolve_map_handle;
use crate::gameplay_transport::world_map::resolve_map_target;
use oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts;

impl AdmissionOwners<'_, '_, '_> {
    pub fn map_cask_request(
        &self,
        runtime: &ChannelRuntimeV1,
        intent: &UseIntent,
        target: Option<ItemKey>,
        command: CommandRef,
    ) -> Option<(MapItemMintRequest, MovementLocalPosition)> {
        let map = self.bundle_map()?;
        let native = self.active_generation?.native_gameplay()?;
        let index = pinned_index(runtime, self.active_generation)?;
        let base = map.overlay.base();
        let facts = map.facts.pinned();
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation: runtime.content_pin().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let (pos, placement_key) = match (&intent.use_with_map_item, target) {
            (Some(MapUseTarget::Object(target)), None) => {
                let selected = resolve_map_target(&source, target, |_| None::<()>).ok()?;
                (selected.pos, selected.placement_key)
            }
            (Some(MapUseTarget::Item(_)), Some(key @ ItemKey::MapBase { .. })) => {
                let MapHandleTarget::Base {
                    pos, placement_key, ..
                } = resolve_map_handle(&source, key).ok()?
                else {
                    return None;
                };
                (pos, placement_key)
            }
            _ => return None,
        };
        if facts.object_revision(placement_key) != 0
            || map.facts.terrain_tool_action(placement_key) != Some(None)
            || !map.facts.captured_map_children(placement_key)?.is_empty()
        {
            return None;
        }
        let tile = view::compose_tile(&map.overlay, &facts, pos).ok()??;
        let entry = tile
            .entries
            .iter()
            .find(|entry| entry.source.key() == MapEntryKey::Base(placement_key))?;
        let MapDefinition::Item(reference) = entry.facts.definition else {
            return None;
        };
        let definition = crate::gameplay_transport::item_look::typed_definition(index, reference)?;
        if definition.production_key != MAP_DISPENSER_KEY
            || entry.facts.bound
            || entry.facts.count != 1
            || entry.facts.pickupable
            || entry.facts.sub_type != 0
        {
            return None;
        }
        // The map-mint owner carries the exact definition, so qualify only a cask
        // that uses the admitted definition's starting charge count.
        use crate::content::ReferenceItemField::Known;
        let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
        let Known(charges) = &policy.record().semantics.charges else {
            return None;
        };
        let Known(initial) = charges.count else {
            return None;
        };
        if initial == 0 || initial > u32::from(u16::MAX) {
            return None;
        }
        let position = MovementLocalPosition {
            x: i32::from(pos.x),
            y: i32::from(pos.y),
            floor: -i16::from(pos.floor),
        };
        let room = self.rooms().gate_ground_item_action()?;
        LoopGround::from_native_owner(
            room,
            runtime,
            position,
            &crate::map::overlay::map_revision(base),
        )
        .ok()?;
        let mint = MapItemMintRequest {
            command,
            base_bundle_digest: base.digest(),
            placement_key,
            reset_epoch: self.reset_epoch,
            item: generation_ground_item_facts(native, &definition).ok()?,
            quantity: 1,
            key_number: None,
            flat_crate: None,
            content_revision: crate::durability::map_item_mint_audit::map_revision_of(
                &native.source_digest(),
            ),
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        };
        Some((mint, position))
    }
}
