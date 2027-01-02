//! S-ENTNAME: enrich only the observer's bounded interest set with authoritative actor names.
use super::ComposedFreshAdmission;
use super::capabilities::SelectedCapabilities;
use super::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use super::world_spatial::{
    ChannelEntities, EntityKind, EntityRef, SessionVisibility, VisibleKind,
};
use crate::durability::character_authority::CharacterAuthorityError;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;

pub(super) async fn observe<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    selected: SelectedCapabilities,
) -> Option<ChannelEntities> {
    Box::pin(observe_result(authority, actor, selected))
        .await
        .ok()
}

pub(super) async fn observe_result<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    selected: SelectedCapabilities,
) -> Result<ChannelEntities, AdmissionRefusal> {
    authority.observe_projected_entities(actor, selected).await
}

enum Source {
    Player(GameSessionId),
    Name(EntityDisplayName),
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn named_channel_entities(
        &self,
        observer: ExactActorRef,
        forecasts: bool,
    ) -> Result<ChannelEntities, AdmissionRefusal> {
        let (mut channel, sources) = Box::pin(self.named_entity_sources(observer, forecasts))
            .await
            .ok_or(AdmissionRefusal::Rejected)?;
        // Carry the authenticated observer's actual name through initial
        // publication. Unnamed peers can wait for the next visibility batch.
        let join_name = super::connection::join_recovery::join_name(observer);
        let retry = super::AdmissionRetryBudget::for_foreground_command(self.root)
            .map_err(|_| AdmissionRefusal::Rejected)?;
        let optional = super::AdmissionRetryBudget::for_optional_read(self.root);
        let joining = crate::durability::holder_deadline().is_some();
        for (entity, source) in sources {
            let own = entity.identity == channel.observer;
            let name = match source {
                Source::Name(name) => name,
                Source::Player(_) if own && join_name.is_some() => {
                    join_name.ok_or(AdmissionRefusal::Rejected)?
                }
                Source::Player(session) => {
                    let name = match self.states.chat.speaker_name(session) {
                        Some(name) => name,
                        None => {
                            let retry = if joining && !own { &optional } else { &retry };
                            let read = retry.retry_unavailable(async || {
                                self.root
                                    .observe_session_character_name(self.character, session)
                                    .await
                                    .map_err(|error| match error {
                                        CharacterAuthorityError::Unavailable(error)
                                            if super::transient_preparation(&error) =>
                                        {
                                            AdmissionRefusal::Unavailable
                                        }
                                        _ => AdmissionRefusal::Rejected,
                                    })
                            });
                            let (result, contended) =
                                Box::pin(crate::durability::with_holder_contention(read)).await;
                            match result {
                                Ok(Some(name)) => name.as_str().to_owned(),
                                // Another player whose session just ended has no name to read.
                                // They stay unnamed; the observer's own entry goes on.
                                Ok(None) if !own => continue,
                                Ok(None) => return Err(AdmissionRefusal::Rejected),
                                Err(AdmissionRefusal::Unavailable)
                                    if joining && !own && contended =>
                                {
                                    continue;
                                }
                                Err(error) => return Err(error),
                            }
                        }
                    };
                    EntityDisplayName::new(&name).map_err(|_| AdmissionRefusal::Rejected)?
                }
            };
            let entry = channel
                .entities
                .iter_mut()
                .find(|entry| {
                    EntityRef {
                        identity: entry.identity,
                        generation: entry.generation,
                    } == entity
                })
                .ok_or(AdmissionRefusal::Rejected)?;
            entry.display_name = Some(name);
        }
        // The first interest pass selected the actors we actually named. Do not
        // let a deferred peer promote an out-of-range unnamed actor into the batch.
        SessionVisibility::default().defer_unnamed_actors(&mut channel);
        Ok(channel)
    }

    async fn named_entity_sources(
        &self,
        observer: ExactActorRef,
        forecasts: bool,
    ) -> Option<(ChannelEntities, Vec<(EntityRef, Source)>)> {
        let mut channel = self
            .observe_channel_entities_projected(observer, forecasts)
            .await?;
        // The spatial read already captured each creature's name with its exact generation.
        // A creature without a qualified name cannot be encoded in V2. Omit that one actor
        // before selection so it cannot suppress the other entries in the frame.
        channel
            .entities
            .retain(|entity| entity.kind != VisibleKind::Creature || entity.display_name.is_some());
        // Use the same interest owner as the session: at most 256 name reads, and none for
        // actors outside this view. Objects have no display name.
        let selected = SessionVisibility::default()
            .snapshot(&channel, &mut |_| Ok(()))
            .ok()?;
        let sources = {
            let runtime = self.runtime.lock().await;
            let house = runtime.house_observer(observer).ok()?;
            // The entity read looks around the observer. An actor that left this area since the
            // spatial read above is looked up in the whole Channel.
            let around = runtime
                .read_actor_position(observer)
                .ok()
                .map(|at| at.position());
            let reach =
                u16::try_from(crate::movement::interest::VisibilitySettings::REFERENCE.reach())
                    .unwrap_or(u16::MAX);
            let mut players = Vec::new();
            let mut hirelings = Vec::new();
            if let Some((session, _)) = house {
                for entry in runtime.house_visible_players(observer, session).ok()? {
                    let (session, _) = runtime.house_observer(entry.actor).ok()??;
                    players.push((entry.actor, session));
                }
                hirelings = runtime.house_hireling_entities(observer, session).ok()?;
            } else {
                let census = around.map_or_else(
                    || runtime.positioned_melee_player_census(),
                    |at| runtime.positioned_players_near(at, reach, true),
                );
                players.extend(
                    census
                        .ok()?
                        .into_iter()
                        .map(|(actor, _, session)| (actor, session)),
                );
            }
            let visible = around.map_or_else(
                || runtime.visible_entities(),
                |at| runtime.visible_entities_near(at, reach),
            );
            let mut sources = Vec::new();
            for entity in &selected.entities {
                let same = |actor: ExactActorRef| {
                    actor.placement_identity() == entity.entity.identity
                        && actor.actor_local_generation() == entity.entity.generation
                };
                let source = match entity.kind {
                    EntityKind::Player => {
                        let near = players.iter().find(|(actor, _)| same(*actor));
                        let session = match near {
                            Some((_, session)) => Some(*session),
                            None if house.is_some() => None,
                            None => {
                                let all = runtime.positioned_melee_player_census().ok()?;
                                all.iter()
                                    .find(|(actor, ..)| same(*actor))
                                    .map(|(.., session)| *session)
                            }
                        };
                        match session {
                            Some(session) => Source::Player(session),
                            None if same(observer) => return None,
                            // They left between the spatial read and this one.
                            None => continue,
                        }
                    }
                    EntityKind::Npc => {
                        use oteryn_protocol_oteryn::entity_names::NpcServiceIcon;
                        let (name, service) =
                            if let Some(entry) = hirelings.iter().find(|entry| same(entry.actor)) {
                                (entry.name.as_str(), Some(NpcServiceIcon::Hireling))
                            } else {
                                let near = visible.npcs.iter().find(|entry| same(entry.actor));
                                let actor = match near {
                                    Some(entry) => entry.actor,
                                    None => {
                                        let all = runtime.visible_players_and_npcs().npcs;
                                        match all.iter().find(|entry| same(entry.actor)) {
                                            Some(entry) => entry.actor,
                                            None => continue,
                                        }
                                    }
                                };
                                let key = runtime.npc_key(actor)?;
                                let book = self.states.chat.npc_talk()?;
                                let service = match book.get(key) {
                                    Some(entry) if !entry.travel_routes.is_empty() => {
                                        Some(NpcServiceIcon::Travel)
                                    }
                                    Some(entry) if !entry.offers().is_empty() => {
                                        Some(NpcServiceIcon::Trade)
                                    }
                                    _ => None,
                                };
                                (book.display_name(key)?, service)
                            };
                        let mut display = EntityDisplayName::new(name).ok()?;
                        display.npc_service = service;
                        Source::Name(display)
                    }
                    EntityKind::Creature | EntityKind::Corpse | EntityKind::GroundItem => continue,
                };
                sources.push((entity.entity, source));
            }
            sources
        };
        Some((channel, sources))
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::gameplay_transport::world_spatial::{
        ActorPosition, ChannelEntity, VisibilityUpdate, VisibleKind,
    };
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    #[test]
    fn entity_names_stationary_name_changes_are_spatial_updates()
    -> Result<(), oteryn_protocol_oteryn::world_spatial::WorldSpatialError> {
        let mut channel = ChannelEntities {
            content_generation: [1; 32],
            observer: [1; 16],
            entities: vec![ChannelEntity {
                source_icons:
                    oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: Some(EntityDisplayName::new("Before")?),
                health_percent: 100,
                direction: StepDirection::South,
                kind: VisibleKind::Player,
                identity: [1; 16],
                generation: 1,
                position: ActorPosition {
                    x: 0,
                    y: 0,
                    floor: 7,
                },
                revision: 1,
            }],
            lights: Default::default(),
            observed_at_ms: 0,
        };
        let mut view = SessionVisibility::default();
        view.snapshot(&channel, &mut |_| Ok(()))?;
        channel.entities[0].display_name = Some(EntityDisplayName::new("After")?);
        let VisibilityUpdate::Delta(delta) = view.refresh(&channel, &mut |_| Ok(()))? else {
            return Err(oteryn_protocol_oteryn::world_spatial::WorldSpatialError::Malformed);
        };
        assert_eq!(delta.update.len(), 1);
        assert_eq!(
            delta.update[0].display_name,
            channel.entities[0].display_name
        );
        assert_eq!(
            view.refresh(&channel, &mut |_| Ok(()))?,
            VisibilityUpdate::Unchanged
        );
        Ok(())
    }
}
