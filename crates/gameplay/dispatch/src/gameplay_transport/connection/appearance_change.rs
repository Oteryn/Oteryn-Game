//! One observer connection's appearance dictionary. Never part of resume continuity.
#[cfg(test)]
mod hireling_tests;
mod mapping_refresh;
use super::*;
use oteryn_protocol_oteryn::appearance as wire;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use std::collections::BTreeMap;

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
    revision: u64,
    high_water: u32,
    catalogue: Option<wire::Catalogue>,
    bindings: BTreeMap<WireEntityRef, wire::Binding>,
    /// Actual Hirelings selected by the scoped House view; static NPCs stay unchanged.
    hirelings: std::collections::BTreeSet<WireEntityRef>,
    snapshot: Option<std::sync::Arc<[u8]>>,
}
impl SessionAppearance {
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
    ) -> Result<(u32, Vec<u8>), AdmissionRefusal> {
        let mut item_view = item_view;
        let mut snapshot = note_none(
            view.snapshot(channel, &mut |entities| {
                attach_spatial_handles(item_view.as_deref_mut(), entities)
            })
            .ok(),
            "mappings",
        )
        .ok_or(AdmissionRefusal::Rejected)?;
        if self.selected {
            self.select_hirelings(channel);
            let mut players = self.players(&snapshot.entities);
            let observed = Box::pin(authority.retry_join_observation(
                admitted.game_session_id,
                async || {
                    use crate::gameplay_transport::appearance_change::observation::ObservationError;
                    authority
                        .appearance_observation_projected_result(
                            actor,
                            admitted.game_session_id,
                            self.empty_outfit,
                            players.clone(),
                        )
                        .await
                        .map_err(|error| match error {
                            ObservationError::HolderBusy | ObservationError::RespawnPending => {
                                AdmissionRefusal::Unavailable
                            }
                            ObservationError::Unavailable => AdmissionRefusal::Rejected,
                        })
                },
            ))
            .await;
            let observation = match observed {
                Ok(observation) => observation,
                Err(AdmissionRefusal::Unavailable) => {
                    let catalogue = note_none(authority.appearance_fallback_catalogue(), "content")
                        .ok_or(AdmissionRefusal::Rejected)?;
                    // The negotiated client requires its appearance domain and a binding for
                    // each player. Publish placeholders which the first successful read can
                    // replace without resetting the dictionary or granting any cosmetics.
                    let bindings = players
                        .iter()
                        .map(|&entity| wire::Binding {
                            context: catalogue.context,
                            appearance_ref: 1,
                            entity,
                            root_revision: 1,
                            condition_revision: 0,
                            owner_time_us: 0,
                            look: wire::Look::EmptyOutfit,
                            selection_revision: None,
                            forge_stacks: None,
                        })
                        .collect();
                    super::super::appearance_change::observation::Observation {
                        catalogue,
                        bindings,
                        skipped: Vec::new(),
                    }
                }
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
                .ok_or(AdmissionRefusal::Rejected)?;
            }
            note_none(self.upserts(observation, &players), "mappings")
                .ok_or(AdmissionRefusal::Rejected)?;
            note_none(self.attach(&mut snapshot.entities), "attach")
                .ok_or(AdmissionRefusal::Rejected)?;
            let payload = note_none(
                wire::Snapshot {
                    catalogue: note_none(self.catalogue.clone(), "encode")
                        .ok_or(AdmissionRefusal::Rejected)?,
                    bindings: self.bindings.values().cloned().collect(),
                    high_water: self.high_water,
                }
                .encode()
                .ok(),
                "encode",
            )
            .ok_or(AdmissionRefusal::Rejected)?;
            self.snapshot = Some(payload.into());
            self.revision = 1;
        }
        note_none(
            encode_visibility_snapshot_lit(
                admitted.continuity.selected_capabilities.as_slice(),
                &snapshot,
                view.lights(),
            )
            .ok(),
            "encode",
        )
        .ok_or(AdmissionRefusal::Rejected)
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
            EntityFields::selected(selected.as_slice()),
        )
        .ok()?;
        let appearance = wire::Snapshot::decode(state.appearances.snapshot.as_deref()?).ok()?;
        Some((state, spatial.0.entities, appearance.bindings))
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
                true,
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
                        EntityFields::selected(selected.as_slice()),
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

pub(super) fn result(result: wire::ChangeResult) -> Option<(CommandStatus, Vec<u8>)> {
    Some((
        if matches!(result, wire::ChangeResult::Committed(_)) {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        result.encode().ok()?,
    ))
}
