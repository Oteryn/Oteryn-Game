//! Connection-local appearance presentation. VIS-2 alone owns visibility.
mod item_dictionary;
mod mapping_reducer;
use super::*;
pub use item_dictionary::AppearanceItemDictionary;
use oteryn_protocol_oteryn::appearance as wire;
pub use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use std::collections::BTreeMap;
pub use wire::Look;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppearanceUpdate {
    Mappings(wire::Mappings),
    Catalogue(wire::Catalogue),
}
#[derive(Debug, Clone)]
pub(crate) struct AppearanceState {
    revision: u64,
    high_water: u32,
    catalogue: wire::Catalogue,
    items: Option<item_dictionary::ItemDictionary>,
    bindings: BTreeMap<world_spatial_entities::EntityRef, wire::Binding>,
}
fn invalid() -> SessionError {
    SessionError::Protocol(FoundationProtocolError::MalformedEnvelope)
}
fn codec(_: wire::AppearanceError) -> SessionError {
    invalid()
}

pub(crate) fn from_snapshots(
    selected: &[u32],
    snapshots: &[GatedSnapshot],
    generation: [u8; 32],
    items: Option<AppearanceItemDictionary<'_>>,
) -> Result<Option<AppearanceState>, SessionError> {
    if !selected.contains(&wire::CAPABILITY_APPEARANCE_V1) {
        return Ok(None);
    }
    let domain = snapshots
        .iter()
        .find(|s| s.domain_id == wire::STATE_DOMAIN_APPEARANCE)
        .ok_or(SessionError::MissingDomain(wire::STATE_DOMAIN_APPEARANCE))?;
    if domain.snapshot_type != wire::SNAPSHOT_TYPE_APPEARANCE || domain.revision == 0 {
        return Err(invalid());
    }
    let snapshot = wire::Snapshot::decode(&domain.payload).map_err(codec)?;
    if snapshot.catalogue.context.content_generation != generation {
        return Err(invalid());
    }
    let state = AppearanceState {
        items: item_dictionary::admit(items, generation)?,
        revision: domain.revision,
        high_water: snapshot.high_water,
        catalogue: snapshot.catalogue,
        bindings: snapshot
            .bindings
            .into_iter()
            .map(|b| (b.entity, b))
            .collect(),
    };
    state.validate_looks(selected.contains(&CAPABILITY_ITEM_VIEW_MOVE_V1))?;
    Ok(Some(state))
}
pub(crate) fn validate_entities(
    state: Option<&AppearanceState>,
    entities: Option<&WorldEntities>,
) -> Result<(), SessionError> {
    if let Some(state) = state {
        let entities = entities.ok_or_else(invalid)?;
        for entity in entities
            .entities
            .values()
            .filter(|e| e.kind == world_spatial_entities::EntityKind::Player)
        {
            let appearance_ref = match entity.detail {
                world_spatial_entities::EntityDetail::Actor { appearance_ref, .. }
                | world_spatial_entities::EntityDetail::ActorWithIcons { appearance_ref, .. } => {
                    appearance_ref
                }
                _ => return Err(invalid()),
            };
            state
                .resolve(entity.entity, appearance_ref)
                .ok_or_else(invalid)?;
        }
    }
    Ok(())
}
pub(crate) fn validate_result(
    command: u32,
    result: &GatedCommandResult,
) -> Result<(), SessionError> {
    if command == wire::COMMAND_TYPE_APPEARANCE_CHANGE {
        let disposition = wire::ChangeResult::decode(&result.payload).map_err(codec)?;
        let accepted = matches!(disposition, wire::ChangeResult::Committed(_));
        if accepted != (result.status == CommandStatus::Accepted) {
            return Err(invalid());
        }
    }
    Ok(())
}
impl AppearanceState {
    fn binding(
        &self,
        entity: world_spatial_entities::EntityRef,
        reference: u32,
    ) -> Option<&wire::Binding> {
        self.bindings
            .get(&entity)
            .filter(|binding| binding.appearance_ref == reference)
    }

    fn forge_marker(&self, entity: &WorldSpatialEntity) -> Option<u8> {
        if entity.kind != world_spatial_entities::EntityKind::Creature {
            return None;
        }
        let binding = self.bindings.get(&entity.entity)?;
        match entity.detail {
            world_spatial_entities::EntityDetail::Actor { appearance_ref, .. }
                if appearance_ref == binding.appearance_ref =>
            {
                binding.forge_stacks
            }
            _ => None,
        }
    }

    pub(crate) fn resolve(
        &self,
        entity: world_spatial_entities::EntityRef,
        reference: u32,
    ) -> Option<&wire::Look> {
        self.binding(entity, reference).map(|binding| &binding.look)
    }
}

impl<S: SessionStream> Session<S> {
    pub(crate) fn appearance_delta(
        &mut self,
        sequence: u64,
        delta: oteryn_protocol_oteryn::StateDeltaView<'_>,
    ) -> Result<SessionEvent, SessionError> {
        if !self.is_selected(wire::CAPABILITY_APPEARANCE_V1) {
            return Err(SessionError::UnselectedDomain {
                domain_id: wire::STATE_DOMAIN_APPEARANCE,
            });
        }
        let mut state = self.appearance.clone().ok_or_else(invalid)?;
        let value = state.apply(
            delta.base_revision,
            delta.new_revision,
            delta.delta_type,
            delta.payload,
            self.is_selected(CAPABILITY_ITEM_VIEW_MOVE_V1),
        )?;
        validate_entities(Some(&state), self.entities.as_ref())?;
        self.appearance = Some(state);
        replay_capture::retain_delta(&mut self.replay.appearance_deltas, sequence, &delta);
        if self.capture_appearance_catalogue && matches!(&value, AppearanceUpdate::Catalogue(_)) {
            self.capture_appearance_catalogue = false;
            self.captured_appearance_catalogue = Some(crate::GatedDelta {
                server_sequence: sequence,
                base_revision: delta.base_revision,
                new_revision: delta.new_revision,
                payload: delta.payload.to_vec(),
            });
        }
        Ok(SessionEvent::Appearance(AppliedDelta {
            server_sequence: sequence,
            base_revision: delta.base_revision,
            new_revision: delta.new_revision,
            value,
        }))
    }
}

#[cfg(test)]
mod mapping_tests;

/// Connection-local, visibility-filtered presentation. A missing look is not a guessed outfit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleAppearance {
    pub entity: WorldSpatialEntity,
    pub look: Option<wire::Look>,
    /// Server-reported (light level, indexed colour), absent when unlit.
    pub light: Option<(u8, u8)>,
    /// Negotiated forge marker: 1..=5 influenced stacks; 15 fiendish.
    pub forge_stacks: Option<u8>,
}

impl<S: SessionStream> Session<S> {
    /// Record the next validated catalogue delta with its original wire payload.
    pub fn capture_next_appearance_catalogue(&mut self) {
        self.captured_appearance_catalogue = None;
        self.capture_appearance_catalogue = true;
    }

    pub fn take_captured_appearance_catalogue(&mut self) -> Option<crate::GatedDelta> {
        self.captured_appearance_catalogue.take()
    }

    /// Resolve only the exact visible incarnation and dictionary reference.
    pub fn visible_appearances(&self) -> Vec<VisibleAppearance> {
        self.entities
            .as_ref()
            .into_iter()
            .flat_map(WorldEntities::iter)
            .map(|entity| VisibleAppearance {
                entity: *entity,
                forge_stacks: self
                    .is_selected(wire::CAPABILITY_FORGE_CREATURE_V1)
                    .then(|| self.appearance.as_ref()?.forge_marker(entity))
                    .flatten(),
                light: self
                    .entities
                    .as_ref()
                    .and_then(|stored| stored.lights.get(&entity.entity.identity))
                    .map(|light| (light.level, light.color)),
                look: match entity.detail {
                    world_spatial_entities::EntityDetail::Actor { appearance_ref, .. }
                    | world_spatial_entities::EntityDetail::ActorWithIcons {
                        appearance_ref, ..
                    } => self
                        .appearance
                        .as_ref()
                        .and_then(|state| state.resolve(entity.entity, appearance_ref))
                        .cloned(),
                    _ => None,
                },
            })
            .collect()
    }
}
pub(crate) fn item_references(state: &AppearanceState) -> Option<Vec<u32>> {
    state.items.as_ref().map(|items| items.references())
}
