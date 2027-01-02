//! Core part of `gameplay_transport::source_volatile_items`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::primal_pods::POD_RULES;
use super::world_spatial::ActorPosition;
use super::world_spatial::ChannelEntity;
use super::world_spatial::VisibleKind;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::foundation::RuntimeScopeRefV1;
use crate::map::facts::BundleFacts;
use crate::map::overlay::TilePos;
use crate::map::view::EntrySource;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use sha2::Digest;
use sha2::Sha256;
use std::sync::Arc;
use std::sync::Mutex;

/// Expected physical projection identity only. This never proves a current
/// actor, session, assignment or content activation: each producer checks its
/// actual runtime owner before using it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    pub server: [u8; 32],
    pub frame: [u8; 32],
    pub map: [u8; 32],
}

impl Binding {
    pub fn current(runtime: &ChannelRuntimeV1) -> Option<Self> {
        runtime.owner_fence().ok()?;
        let pin = runtime.content_pin();
        Some(Self {
            scope: runtime.binding().runtime_scope(),
            generation: runtime.binding().scope_generation().get(),
            server: pin.server_artifact_digest(),
            frame: pin.frame_binding_digest(),
            map: runtime.map_revision_digest(),
        })
    }
    pub fn identity(self, entry: u64) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(b"oteryn:source-volatile-item:v1");
        hash.update(self.scope.world_id().as_bytes());
        match self.scope {
            RuntimeScopeRefV1::Channel { channel_id, .. } => {
                hash.update([1]);
                hash.update(channel_id.as_bytes());
            }
            RuntimeScopeRefV1::Instance { instance_id, .. } => {
                hash.update([2]);
                hash.update(instance_id);
            }
        }
        hash.update(self.generation.to_be_bytes());
        for digest in [self.server, self.frame, self.map] {
            hash.update(digest);
        }
        hash.update(entry.to_be_bytes());
        let digest = hash.finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        id
    }
}

#[derive(Default)]
pub struct SourceVolatileItems(pub Mutex<Option<Arc<SourceVolatileProjection>>>);

/// A retained handle owns its exact old physical projection as well as its
/// binding. Cleanup of a replaced owner can never remove the same numeric entry
/// from a new scope/generation's independent volatile facts.
pub struct SourceVolatileProjection {
    pub binding: Binding,
    pub facts: BundleFacts,
}

pub fn tile(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(position.x).ok()?,
        y: u16::try_from(position.y).ok()?,
        floor: i8::try_from(position.floor.checked_neg()?).ok()?,
    })
}

impl SourceVolatileProjection {
    pub fn remove_pod(&self, position: MovementLocalPosition, key: u64) -> bool {
        tile(position).is_some_and(|pos| self.facts.remove_movement_item(pos, key, POD_RULES.pod))
    }

    pub fn entities(&self) -> Vec<ChannelEntity> {
        self.facts
            .movement_item_entries()
            .into_iter()
            .filter_map(|(pos, entry)| {
                let EntrySource::Added(id) = entry.source else {
                    return None;
                };
                let MapDefinition::Item(item_definition_ref) = entry.facts.definition else {
                    return None;
                };
                Some(ChannelEntity {
                    motion: None,
                    display_name: None,
                    source_icons: oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                    health_percent: 100,
                    direction: StepDirection::South,
                    kind: VisibleKind::GroundItem {
                        item_definition_ref,
                    },
                    identity: self.binding.identity(id.get()),
                    generation: 0,
                    position: ActorPosition {
                        x: i32::from(pos.x),
                        y: i32::from(pos.y),
                        floor: -i16::from(pos.floor),
                    },
                    revision: 1,
                })
            })
            .collect()
    }
}
