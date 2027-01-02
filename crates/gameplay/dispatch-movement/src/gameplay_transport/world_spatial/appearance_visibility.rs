//! Read actors already selected by the existing interest/visibility owner.

use crate::gameplay_transport::world_spatial::SessionVisibility;
use oteryn_protocol_oteryn::world_spatial_entities::{EntityKind, WorldSpatialEntity};

impl SessionVisibility {
    pub fn appearance_actors(&self, forge: bool) -> Vec<WorldSpatialEntity> {
        self.entities
            .values()
            .filter(|e| {
                e.kind == EntityKind::Player
                    || e.kind == EntityKind::Npc
                    || (forge && e.kind == EntityKind::Creature)
            })
            .copied()
            .collect()
    }
}
