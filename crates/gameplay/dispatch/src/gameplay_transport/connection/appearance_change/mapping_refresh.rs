//! Stage mapping, stationary VIS-2 updates and retirements before consuming cursors.
use super::*;
use crate::gameplay_transport::appearance_change::observation::Observation;
use crate::gameplay_transport::appearance_change::observation::ObservationError::{
    self, HolderBusy, Unavailable,
};
use crate::gameplay_transport::tcp_tls::queue_frame as write_frame;
use oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntitiesDelta;

/// How far one refresh came; only a refresh in [`Stage::Write`] sent anything.
#[derive(Clone, Copy, Debug)]
enum Stage {
    Compose,
    Read,
    Write,
}

impl SessionAppearance {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport::connection) async fn refresh_result<
        S: AsyncWrite + Unpin,
        A: FreshAdmissionAuthority,
    >(
        &mut self,
        stream: &mut S,
        authority: &A,
        actor: ExactActorRef,
        admitted: &mut AdmittedSession,
        view: &mut SessionVisibility,
        channel: &ChannelEntities,
        items: Option<&mut SessionItemView>,
        cursor: (u64, u64),
        (moved, periodic): (bool, bool),
    ) -> Result<(u64, u64), ObservationError> {
        let mut stage = Stage::Compose;
        let result = Box::pin(self.refresh_staged(
            stream,
            authority,
            actor,
            admitted,
            view,
            channel,
            items,
            cursor,
            (moved, periodic),
            &mut stage,
        ))
        .await;
        if !matches!(result, Err(Unavailable)) {
            return result;
        }
        crate::gameplay_transport::operator_event(&format!(
            "event=appearance_refresh_refused stage={stage:?}"
        ));
        if periodic && !moved && matches!(stage, Stage::Compose) {
            // Nothing was sent, and the last sent view stays. The entities and the looks were
            // read one after the other, so the next refresh can compose them; up to a bound.
            return Err(self.defer_slow_refresh());
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn refresh_staged<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        actor: ExactActorRef,
        admitted: &mut AdmittedSession,
        view: &mut SessionVisibility,
        channel: &ChannelEntities,
        items: Option<&mut SessionItemView>,
        (sequence, revision): (u64, u64),
        (moved, periodic): (bool, bool),
        stage: &mut Stage,
    ) -> Result<(u64, u64), ObservationError> {
        let mut staged_view = view.clone();
        let mut staged_items = items.as_deref().cloned();
        let mut update = staged_view
            .refresh(channel, &mut |entities| {
                attach_spatial_handles(staged_items.as_mut(), entities)
            })
            .map_err(|_| Unavailable)?;
        // The observer's own step is committed: it publishes whatever its reads answer.
        let own_step = moved;
        let moved = moved || view.has_actor_movement(&update);
        let generation = admitted.continuity.connection_generation;
        let selected = admitted.continuity.selected_capabilities;
        if !self.selected {
            let (frames, to_sequence, to_revision) = visibility_frames(
                generation,
                sequence,
                revision,
                &selected.to_vec(),
                staged_view.lights(),
                &update,
            )
            .ok_or(Unavailable)?;
            *view = staged_view;
            if let (Some(items), Some(staged_items)) = (items, staged_items) {
                admitted.continuity.item_view = staged_items.continuity();
                *items = staged_items;
            }
            admitted.continuity.server_sequence = to_sequence;
            *stage = Stage::Write;
            for frame in frames {
                write_frame(stream, &frame).await.map_err(|_| Unavailable)?;
            }
            return Ok((to_sequence, to_revision));
        }
        let mut candidate = self.clone();
        candidate.select_hirelings(channel);
        let visible = staged_view.appearance_actors(self.forge);
        let mut player_refs = candidate.players(&visible);
        // A pending death is a retained wire entity. Its live slot may already
        // be gone, so keep the previously published Forge appearance with it.
        let pending: std::collections::BTreeSet<_> = channel
            .entities
            .iter()
            .filter(|entry| entry.kind == VisibleKind::PendingDeath)
            .map(|entry| WireEntityRef {
                identity: entry.identity,
                generation: entry.generation,
            })
            .collect();
        let (retained, read_refs): (Vec<_>, Vec<_>) = player_refs
            .iter()
            .copied()
            .partition(|entity| pending.contains(entity) && self.bindings.contains_key(entity));
        *stage = Stage::Read;
        let observation = authority.appearance_observation_projected_result(
            actor,
            admitted.game_session_id,
            candidate.empty_outfit,
            read_refs.clone(),
            periodic,
        );
        let observation = if moved {
            // Leave half the remaining movement window for publishing the committed step.
            // A read still in flight can use the same cached bindings as a busy checkout.
            let now = tokio::time::Instant::now();
            let deadline = crate::gameplay_transport::operation_deadline(
                crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            );
            let deadline = now + deadline.saturating_duration_since(now) / 2;
            tokio::time::timeout_at(deadline, observation)
                .await
                .unwrap_or(Err(HolderBusy))
        } else {
            observation.await
        };
        let observation = match observation {
            Err(ObservationError::SlowReads) if !own_step => Err(self.defer_slow_refresh()),
            Ok(observation) => {
                *stage = Stage::Compose;
                // It counts from zero again once this refresh is composed.
                candidate.slow_refreshes = 0;
                Ok(observation)
            }
            other => other,
        };
        let mut observation = match observation {
            Err(error)
                if own_step
                    || (moved
                        && matches!(error, HolderBusy | ObservationError::Changed { .. })) =>
            {
                // The movement already committed. Publish the new position using the
                // exact incarnations the client knows. A later refresh will bind entrants.
                let mut bindings = Vec::new();
                let mut skipped = Vec::new();
                for entity in &read_refs {
                    if let Some(binding) = self.bindings.get(entity) {
                        bindings.push(binding.clone());
                    } else {
                        skipped.push(*entity);
                    }
                }
                Observation {
                    catalogue: self.catalogue.clone().ok_or(Unavailable)?,
                    content_revision: self.content_revision.clone(),
                    bindings,
                    skipped,
                }
            }
            other => other?,
        };
        observation.bindings.extend(
            retained
                .iter()
                .filter_map(|entity| self.bindings.get(entity).cloned()),
        );
        player_refs.retain(|entity| !observation.skipped.contains(entity));
        if !observation.skipped.is_empty() {
            let mut channel = channel.clone();
            channel.entities.retain(|entity| {
                !observation.skipped.contains(&WireEntityRef {
                    identity: entity.identity,
                    generation: entity.generation,
                })
            });
            staged_view = view.clone();
            staged_items = items.as_deref().cloned();
            update = staged_view
                .refresh(&channel, &mut |entities| {
                    attach_spatial_handles(staged_items.as_mut(), entities)
                })
                .map_err(|_| Unavailable)?;
        }
        let old_catalogue = self.catalogue.as_ref().ok_or(Unavailable)?;
        let upserts = candidate
            .upserts(observation, &player_refs)
            .ok_or(Unavailable)?;
        let context = candidate.catalogue.as_ref().ok_or(Unavailable)?.context;
        let forgets: Vec<_> = candidate
            .bindings
            .keys()
            .filter(|e| !player_refs.contains(e))
            .copied()
            .collect();
        let mut delta = match update {
            VisibilityUpdate::Delta(delta) => delta,
            VisibilityUpdate::Unchanged => WorldSpatialEntitiesDelta {
                content_generation: channel.content_generation,
                actor_position: channel
                    .entities
                    .iter()
                    .find(|e| e.identity == channel.observer)
                    .ok_or(Unavailable)?
                    .position,
                enter: Vec::new(),
                update: Vec::new(),
                leave: Vec::new(),
            },
            VisibilityUpdate::Snapshot(_) => return Err(Unavailable),
        };
        for binding in &upserts {
            if !delta
                .enter
                .iter()
                .chain(&delta.update)
                .any(|e| e.entity == binding.entity)
            {
                delta.update.push(
                    *visible
                        .iter()
                        .find(|e| e.entity == binding.entity)
                        .ok_or(Unavailable)?,
                );
            }
        }
        if delta.enter.len() + delta.update.len() + delta.leave.len() > 256 {
            return Err(Unavailable);
        }
        candidate.attach(&mut delta.enter).ok_or(Unavailable)?;
        candidate.attach(&mut delta.update).ok_or(Unavailable)?;
        let mut frames = Vec::new();
        let mut to_sequence = sequence;
        if old_catalogue != candidate.catalogue.as_ref().ok_or(Unavailable)? {
            frames.push(
                candidate
                    .frame(
                        generation,
                        &mut to_sequence,
                        wire::DELTA_TYPE_APPEARANCE_CATALOGUE,
                        candidate
                            .catalogue
                            .as_ref()
                            .ok_or(Unavailable)?
                            .encode()
                            .map_err(|_| Unavailable)?,
                    )
                    .ok_or(Unavailable)?,
            );
        }
        if !upserts.is_empty() {
            let payload = wire::Mappings {
                context,
                upserts,
                forgets: Vec::new(),
            }
            .encode()
            .map_err(|_| Unavailable)?;
            frames.push(
                candidate
                    .frame(
                        generation,
                        &mut to_sequence,
                        wire::DELTA_TYPE_APPEARANCE_MAPPINGS,
                        payload,
                    )
                    .ok_or(Unavailable)?,
            );
        }
        let update = if !moved
            && delta.enter.is_empty()
            && delta.update.is_empty()
            && delta.leave.is_empty()
        {
            VisibilityUpdate::Unchanged
        } else {
            VisibilityUpdate::Delta(delta)
        };
        let (spatial, next_sequence, to_revision) = visibility_frames(
            generation,
            to_sequence,
            revision,
            &selected.to_vec(),
            staged_view.lights(),
            &update,
        )
        .ok_or(Unavailable)?;
        frames.extend(spatial);
        to_sequence = next_sequence;
        // The VIS-2 leave is staged before retiring its exact-generation mapping.
        if !forgets.is_empty() {
            let payload = wire::Mappings {
                context,
                upserts: Vec::new(),
                forgets: forgets.clone(),
            }
            .encode()
            .map_err(|_| Unavailable)?;
            frames.push(
                candidate
                    .frame(
                        generation,
                        &mut to_sequence,
                        wire::DELTA_TYPE_APPEARANCE_MAPPINGS,
                        payload,
                    )
                    .ok_or(Unavailable)?,
            );
            for entity in forgets {
                candidate.bindings.remove(&entity);
            }
        }
        *view = staged_view;
        if let (Some(items), Some(staged_items)) = (items, staged_items) {
            admitted.continuity.item_view = staged_items.continuity();
            *items = staged_items;
        }
        *self = candidate;
        admitted.continuity.server_sequence = to_sequence;
        *stage = Stage::Write;
        for frame in frames {
            write_frame(stream, &frame).await.map_err(|_| Unavailable)?;
        }
        Ok((to_sequence, to_revision))
    }
    fn frame(
        &mut self,
        generation: u64,
        sequence: &mut u64,
        kind: u32,
        payload: Vec<u8>,
    ) -> Option<Vec<u8>> {
        let next_sequence = sequence.checked_add(1)?;
        let next_revision = self.revision.checked_add(1)?;
        let frame = encode_state_delta(
            generation,
            next_sequence,
            wire::STATE_DOMAIN_APPEARANCE,
            self.revision,
            next_revision,
            kind,
            &payload,
        )
        .ok()?;
        *sequence = next_sequence;
        self.revision = next_revision;
        Some(frame)
    }
}
