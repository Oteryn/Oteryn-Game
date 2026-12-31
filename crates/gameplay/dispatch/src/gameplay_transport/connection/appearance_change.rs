//! One observer connection's appearance dictionary. Never part of resume continuity.
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod hireling_tests;
mod mapping_refresh;
use super::*;
use crate::gameplay_transport::appearance_change::observation::ObservationError;
use oteryn_protocol_oteryn::appearance as wire;
use oteryn_protocol_oteryn::appearance::content_revision as revision_wire;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use std::collections::BTreeMap;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::appearance_change::result;

// Leave time in the join window to assemble and transmit the snapshot, or
// fall back to deferred appearance if checkout stays busy.
const JOIN_APPEARANCE_WINDOW: std::time::Duration = std::time::Duration::from_secs(3);

fn note_none<T>(value: Option<T>, class: &'static str) -> Option<T> {
    if value.is_none() {
        crate::gameplay_transport::operator_event(&format!(
            "event=appearance_initial_failed class={class}"
        ));
    }
    value
}

#[derive(Clone, Default)]
pub(super) struct SessionAppearance {
    selected: bool,
    item_view: bool,
    forge: bool,
    empty_outfit: bool,
    /// Capability 804 was selected.
    sends_content_revision: bool,
    /// The revision of the content that the catalogue was built from.
    content_revision: String,
    revision: u64,
    high_water: u32,
    catalogue: Option<wire::Catalogue>,
    bindings: BTreeMap<WireEntityRef, wire::Binding>,
    /// Actual Hirelings selected by the scoped House view; static NPCs stay unchanged.
    hirelings: std::collections::BTreeSet<WireEntityRef>,
    snapshot: Option<std::sync::Arc<[u8]>>,
    content_revision_snapshot: Option<std::sync::Arc<[u8]>>,
    /// Refreshes in a row whose reads did not all end in time.
    slow_refreshes: u8,
}
/// The view may stay unchanged for this many slow refreshes before the session ends.
const SLOW_REFRESH_LIMIT: u8 = 5;
impl SessionAppearance {
    /// Defers one slow refresh. Storage that stays slow fails the observer like any lost read.
    fn defer_slow_refresh(&mut self) -> ObservationError {
        self.slow_refreshes = self.slow_refreshes.saturating_add(1);
        crate::gameplay_transport::operator_event(&format!(
            "event=appearance_refresh_slow count={} limit={SLOW_REFRESH_LIMIT}",
            self.slow_refreshes,
        ));
        if self.slow_refreshes < SLOW_REFRESH_LIMIT {
            ObservationError::HolderBusy
        } else {
            ObservationError::Unavailable
        }
    }
    fn select_hirelings(&mut self, channel: &ChannelEntities) {
        self.hirelings = channel
            .entities
            .iter()
            .filter(|entity| entity.kind == VisibleKind::Hireling)
            .map(|entity| WireEntityRef {
                identity: entity.identity,
                generation: entity.generation,
            })
            .collect();
    }
    pub(super) fn new(selected: SelectedCapabilities) -> Self {
        Self {
            selected: selected.contains(wire::CAPABILITY_APPEARANCE_V1),
            item_view: selected.contains(CAPABILITY_ITEM_VIEW_MOVE_V1),
            forge: selected.contains(wire::CAPABILITY_FORGE_CREATURE_V1),
            empty_outfit: selected.contains(wire::CAPABILITY_EMPTY_OUTFIT_V1),
            sends_content_revision: selected
                .contains(revision_wire::CAPABILITY_APPEARANCE_CONTENT_REVISION_V1),
            ..Self::default()
        }
    }
    fn players(
        &self,
        entities: &[oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity],
    ) -> Vec<WireEntityRef> {
        entities
            .iter()
            .filter(|e| {
                e.kind == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Player
                    || self.hirelings.contains(&e.entity)
                    || (self.forge
                        && e.kind
                            == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Creature)
            })
            .map(|e| e.entity)
            .collect()
    }
    fn upserts(
        &mut self,
        observation: super::super::appearance_change::observation::Observation,
        players: &[WireEntityRef],
    ) -> Option<Vec<wire::Binding>> {
        if observation
            .bindings
            .iter()
            .map(|b| b.entity)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != players.len()
            || observation.bindings.len() != players.len()
            || observation.bindings.iter().any(|b| {
                !players.contains(&b.entity)
                    || b.context != observation.catalogue.context
                    || (!self.item_view && matches!(b.look, wire::Look::Item { .. }))
            })
        {
            return None;
        }
        if self
            .catalogue
            .as_ref()
            .is_some_and(|c| c.context != observation.catalogue.context)
        {
            return None;
        }
        let mut upserts = Vec::new();
        for mut binding in observation.bindings {
            binding.appearance_ref = match self.bindings.get(&binding.entity) {
                Some(prior) => prior.appearance_ref,
                None => {
                    self.high_water = self.high_water.checked_add(1)?;
                    self.high_water
                }
            };
            if !self.forge {
                binding.forge_stacks = None;
            }
            let unchanged = self.bindings.get(&binding.entity).is_some_and(|prior| {
                prior.root_revision == binding.root_revision
                    && prior.condition_revision == binding.condition_revision
                    && prior.look == binding.look
                    && prior.selection_revision == binding.selection_revision
                    && prior.forge_stacks == binding.forge_stacks
            });
            if !unchanged {
                self.bindings.insert(binding.entity, binding.clone());
                upserts.push(binding);
            }
        }
        self.catalogue = Some(observation.catalogue);
        self.content_revision = observation.content_revision;
        upserts.sort_by_key(|b| b.entity);
        Some(upserts)
    }
    fn attach(
        &self,
        entities: &mut [oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity],
    ) -> Option<()> {
        for entity in entities {
            if entity.kind == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Player
                || self.hirelings.contains(&entity.entity)
                || (self.forge
                    && entity.kind
                        == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Creature)
            {
                let reference = self.bindings.get(&entity.entity)?.appearance_ref;
                let (oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::Actor { appearance_ref, .. } | oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::ActorWithIcons { appearance_ref, .. }) = &mut entity.detail
                else {
                    return None;
                };
                *appearance_ref = reference;
            }
        }
        Some(())
    }
    pub(super) async fn initial<A: FreshAdmissionAuthority>(
        &mut self,
        authority: &A,
        actor: ExactActorRef,
        admitted: &AdmittedSession,
        view: &mut SessionVisibility,
        channel: &ChannelEntities,
        item_view: Option<&mut SessionItemView>,
    ) -> Result<(u32, Vec<u8>), ObservationError> {
        use super::super::appearance_change::observation::with_join_deadline;
        let mut item_view = item_view;
        let mut snapshot = note_none(
            view.snapshot(channel, &mut |entities| {
                attach_spatial_handles(item_view.as_deref_mut(), entities)
            })
            .ok(),
            "mappings",
        )
        .ok_or(ObservationError::Unavailable)?;
        if self.selected {
            self.select_hirelings(channel);
            let mut players = self.players(&snapshot.entities);
            let projected = authority.appearance_observation_projected_result(
                actor,
                admitted.game_session_id,
                self.empty_outfit,
                players.clone(),
                false,
            );
            let deadline = tokio::time::Instant::now() + JOIN_APPEARANCE_WINDOW;
            let projected = Box::pin(projected);
            // The window that ends over the read is a busy database too: the join goes on with
            // the deferred looks, and the live refresh brings the rest.
            let projected = with_join_deadline(deadline, projected)
                .await
                .unwrap_or(Err(ObservationError::HolderBusy));
            let observation = match projected {
                Ok(observation) => observation,
                Err(ObservationError::HolderBusy) => authority
                    .deferred_appearance(self.empty_outfit, &players)
                    .ok_or(ObservationError::HolderBusy)?,
                Err(error) => return Err(error),
            };
            players.retain(|entity| !observation.skipped.contains(entity));
            if !observation.skipped.is_empty() {
                let mut channel = channel.clone();
                channel.entities.retain(|entity| {
                    !observation.skipped.contains(&WireEntityRef {
                        identity: entity.identity,
                        generation: entity.generation,
                    })
                });
                snapshot = note_none(
                    view.snapshot(&channel, &mut |entities| {
                        attach_spatial_handles(item_view.as_deref_mut(), entities)
                    })
                    .ok(),
                    "mappings",
                )
                .ok_or(ObservationError::Unavailable)?;
            }
            note_none(self.upserts(observation, &players), "mappings")
                .ok_or(ObservationError::Unavailable)?;
            note_none(self.attach(&mut snapshot.entities), "attach")
                .ok_or(ObservationError::Unavailable)?;
            let catalogue =
                note_none(self.catalogue.clone(), "encode").ok_or(ObservationError::Unavailable)?;
            if self.sends_content_revision {
                let payload = note_none(
                    revision_wire::ContentRevision {
                        context: catalogue.context,
                        content_revision: self.content_revision.clone(),
                    }
                    .encode()
                    .ok(),
                    "encode",
                )
                .ok_or(ObservationError::Unavailable)?;
                self.content_revision_snapshot = Some(payload.into());
            }
            let payload = note_none(
                wire::Snapshot {
                    catalogue,
                    bindings: self.bindings.values().cloned().collect(),
                    high_water: self.high_water,
                }
                .encode()
                .ok(),
                "encode",
            )
            .ok_or(ObservationError::Unavailable)?;
            self.snapshot = Some(payload.into());
            self.revision = 1;
        }
        note_none(
            encode_visibility_snapshot_lit(
                &admitted.continuity.selected_capabilities.to_vec(),
                &snapshot,
                view.lights(),
            )
            .ok(),
            "encode",
        )
        .ok_or(ObservationError::Unavailable)
    }
    pub(super) fn domain<'a>(&'a self, domains: &mut Vec<DomainSnapshot<'a>>) {
        if let Some(payload) = &self.snapshot {
            domains.insert(
                0,
                DomainSnapshot {
                    domain_id: wire::STATE_DOMAIN_APPEARANCE,
                    revision: self.revision,
                    snapshot_type: wire::SNAPSHOT_TYPE_APPEARANCE,
                    payload,
                },
            );
            if let Some(payload) = &self.content_revision_snapshot {
                domains.insert(
                    1,
                    DomainSnapshot {
                        domain_id: revision_wire::STATE_DOMAIN_APPEARANCE_CONTENT_REVISION,
                        revision: self.revision,
                        snapshot_type: revision_wire::SNAPSHOT_TYPE_APPEARANCE_CONTENT_REVISION_V1,
                        payload,
                    },
                );
            }
        }
    }
}

pub(in crate::gameplay_transport) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    payload: &[u8],
) -> Option<wire::ChangeResult> {
    let change = match wire::Change::decode(payload) {
        Ok(change) => change,
        Err(_) => return Some(wire::ChangeResult::Rejected),
    };
    authority.appearance_change(actor, command, change).await
}

#[cfg(test)]
pub(in crate::gameplay_transport) struct RegressionAppearanceWire {
    appearances: SessionAppearance,
    view: SessionVisibility,
    admitted: AdmittedSession,
    cursor: (u64, u64),
}

#[cfg(test)]
impl RegressionAppearanceWire {
    pub(in crate::gameplay_transport) async fn initial(
        authority: &impl FreshAdmissionAuthority,
        admitted: AdmittedSession,
    ) -> Option<(Self, Vec<WorldSpatialEntity>, Vec<wire::Binding>)> {
        use oteryn_protocol_oteryn::world_spatial_entities::*;
        let actor = admitted.runtime_actor?;
        let selected = admitted.continuity.selected_capabilities;
        let channel = authority
            .observe_projected_entities(actor, selected)
            .await
            .ok()?;
        let mut state = Self {
            appearances: SessionAppearance::new(selected),
            view: SessionVisibility::default(),
            admitted,
            cursor: (admitted.continuity.server_sequence, 1),
        };
        let (kind, spatial) = state
            .appearances
            .initial(authority, actor, &admitted, &mut state.view, &channel, None)
            .await
            .ok()?;
        if kind != SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2 {
            return None;
        }
        let spatial = decode_world_spatial_entities_snapshot_with_fields(
            &spatial,
            EntityFields::selected(&selected.to_vec()),
        )
        .ok()?;
        let appearance = wire::Snapshot::decode(state.appearances.snapshot.as_deref()?).ok()?;
        Some((state, spatial.0.entities, appearance.bindings))
    }

    /// The content revision that the join snapshot carries, if it carries one.
    pub(in crate::gameplay_transport) fn content_revision(
        &self,
    ) -> Option<revision_wire::ContentRevision> {
        let mut domains = Vec::new();
        self.appearances.domain(&mut domains);
        let domain = domains.iter().find(|domain| {
            domain.domain_id == revision_wire::STATE_DOMAIN_APPEARANCE_CONTENT_REVISION
        })?;
        revision_wire::ContentRevision::decode(domain.payload).ok()
    }

    pub(in crate::gameplay_transport) async fn refresh(
        &mut self,
        authority: &impl FreshAdmissionAuthority,
    ) -> Option<(Vec<WorldSpatialEntity>, Vec<wire::Binding>)> {
        use oteryn_protocol_oteryn::world_spatial_entities::*;
        let actor = self.admitted.runtime_actor?;
        let selected = self.admitted.continuity.selected_capabilities;
        let channel = authority
            .observe_projected_entities(actor, selected)
            .await
            .ok()?;
        let mut stream = Vec::new();
        self.cursor = self
            .appearances
            .refresh_result(
                &mut stream,
                authority,
                actor,
                &mut self.admitted,
                &mut self.view,
                &channel,
                None,
                self.cursor,
                (true, false),
            )
            .await
            .ok()?;
        let mut peer = stream.as_slice();
        let mut upserts = Vec::new();
        while !peer.is_empty() {
            let frame = read_frame(&mut peer).await.ok()?;
            let envelope = decode_wire_envelope(&frame).ok()?;
            let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).ok()?;
            match (delta.domain_id, delta.delta_type) {
                (wire::STATE_DOMAIN_APPEARANCE, wire::DELTA_TYPE_APPEARANCE_MAPPINGS) => {
                    upserts.extend(wire::Mappings::decode(delta.payload).ok()?.upserts);
                }
                (STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2) => {
                    let spatial = decode_world_spatial_entities_delta_with_fields(
                        delta.payload,
                        EntityFields::selected(&selected.to_vec()),
                    )
                    .ok()?
                    .0;
                    return Some((spatial.update, upserts));
                }
                _ => {}
            }
        }
        None
    }
}
