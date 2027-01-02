//! Crystal201189f data-global/scripts/systems/hazard_primal.lua:23-81:
//! a pod is a real, immovable, scope-ephemeral Item until stepped on or hatched.
//! Source geometry remains the qualified Source world; no BundleMap, durable
//! Ground mint, ItemInstance or new wire capability is manufactured here.

use crate::content::ReferenceItemField;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::map::facts::BundleFacts;
use crate::map::overlay::TilePos;
use crate::map::view::EntryFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::primal_pods::POD_RULES;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_volatile_items::{
    Binding, SourceVolatileProjection,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::ChannelEntity;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use std::sync::Arc;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub fn source_projection_binding(&self, runtime: &ChannelRuntimeV1) -> Option<Binding> {
        if !matches!(
            self.movement_cells.index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Source(_)
        ) {
            return None;
        }
        let binding = Binding::current(runtime)?;
        let scope = self.movement_cells.scope();
        if scope.world_id != binding.scope.world_id() || scope.generation_digest != binding.server {
            return None;
        }
        oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
            runtime,
            self.active_generation,
        )?;
        Some(binding)
    }

    pub fn source_volatile_projection(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Arc<SourceVolatileProjection>> {
        let binding = self.source_projection_binding(runtime)?;
        let index =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                runtime,
                self.active_generation,
            )?;
        let revision =
            index.revision(crate::content::bosses::activity_template::primal::PRIMAL_POD)?;
        let native = self.active_generation?.native_gameplay()?;
        let profile = native
            .item_policy(
                crate::content::bosses::activity_template::primal::PRIMAL_POD,
                revision,
            )?
            .record();
        let ReferenceItemField::Known(physical) = &profile.semantics.physical else {
            return None;
        };
        // XML items.xml:71991 names the pod; its pinned appearances.dat39176
        // unmove/avoid flags make it immovable but walkable (the step-in owner
        // must still run). Require actual admitted native facts, never defaults.
        if physical.movable != ReferenceItemField::Known(false)
            || physical.pickupable != ReferenceItemField::Known(false)
            || profile.attributes.blocks_movement != Some(false)
            || profile.attributes.blocks_projectile != Some(false)
        {
            return None;
        }
        let facts = EntryFacts {
            definition: MapDefinition::Item(index.definition_ref(
                "Item",
                crate::content::bosses::activity_template::primal::PRIMAL_POD,
                revision,
            )?),
            terrain_kind: None,
            appearance_id: POD_RULES.pod,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let mut current = self.states.source_volatile_items.0.lock().ok()?;
        if let Some(value) = current.as_ref().filter(|value| value.binding == binding) {
            return Some(Arc::clone(value));
        }
        let value = Arc::new(SourceVolatileProjection {
            binding,
            facts: BundleFacts::for_volatile_item(facts)?,
        });
        *current = Some(Arc::clone(&value));
        Some(value)
    }

    pub fn source_volatile_entities(&self, runtime: &ChannelRuntimeV1) -> Vec<ChannelEntity> {
        let Some(binding) = self.source_projection_binding(runtime) else {
            return Vec::new();
        };
        self.states
            .source_volatile_items
            .0
            .lock()
            .ok()
            .and_then(|value| {
                value
                    .as_ref()
                    .filter(|value| value.binding == binding)
                    .map(|value| value.entities())
            })
            .unwrap_or_default()
    }

    pub fn source_volatile_effects(&self, after: u64) -> Vec<(u64, TilePos, u16)> {
        let Ok(runtime) = self.runtime.try_lock() else {
            return Vec::new();
        };
        let Some(binding) = self.source_projection_binding(&runtime) else {
            return Vec::new();
        };
        self.states
            .source_volatile_items
            .0
            .lock()
            .ok()
            .and_then(|value| {
                value
                    .as_ref()
                    .filter(|value| value.binding == binding)
                    .map(|value| value.facts.movement_effects_since(after))
            })
            .unwrap_or_default()
    }
}
