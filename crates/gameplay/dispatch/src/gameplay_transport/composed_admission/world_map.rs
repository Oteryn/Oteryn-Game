use super::*;
use oteryn_gameplay_dispatch_composedadm::world_map as map_projection;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn runtime_floor(&self, floor: i16) -> i16 {
        map_projection::runtime_floor(self.movement_cells(), floor)
    }

    pub(in crate::gameplay_transport) fn bundle_map(&self) -> Option<&crate::map::boot::BundleMap> {
        map_projection::bundle_map(self.movement_cells())
    }

    pub(in crate::gameplay_transport) fn observation(
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> WorldSpatialObservation {
        map_projection::observation(runtime, position)
    }

    pub(in crate::gameplay_transport) fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: crate::foundation::MovementLocalPosition,
    ) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: runtime.content_pin().client_artifact_digest(),
            actor_position: self.wire_position_frame(runtime)?.project(position)?,
        })
    }

    pub(in crate::gameplay_transport) async fn observe_actor_position(
        &self,
        actor: ExactActorRef,
    ) -> Option<WorldSpatialObservation> {
        let mut runtime = self.runtime.lock().await;
        if let Some((_, state)) = runtime.house_observer(actor).ok()? {
            return self.wire_observation(
                &runtime,
                crate::foundation::MovementLocalPosition {
                    x: state.position.x,
                    y: state.position.y,
                    floor: state.position.floor,
                },
            );
        }
        let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context() {
            return None;
        }
        self.wire_observation(&runtime, snapshot.position())
    }

    pub(in crate::gameplay_transport) async fn observe_channel_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<world_spatial::ChannelEntities> {
        self.observe_channel_entities_projected(actor, false).await
    }

    pub(in crate::gameplay_transport) async fn observe_channel_entities_projected(
        &self,
        actor: ExactActorRef,
        forecasts: bool,
    ) -> Option<world_spatial::ChannelEntities> {
        use world_spatial::VisibleKind;
        let own_session = if forecasts {
            self.runtime
                .lock()
                .await
                .positioned_melee_census()
                .ok()
                .and_then(|census| {
                    census
                        .into_iter()
                        .find(|(a, _, _)| *a == actor)
                        .and_then(|(_, _, session)| session)
                })
        } else {
            None
        };
        let equipment = if let Some(session) = own_session {
            self.observe_movement_equipment(actor, session).await
        } else {
            None
        };
        let legacy = if forecasts {
            self.door.lock().await.blocking_cells().clone()
        } else {
            std::collections::BTreeSet::new()
        };
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let now = self.owner_now();
        if let Some(mut view) =
            house_hireling_view::entities(&runtime, actor, self.owner_now().get() / 1_000).ok()?
        {
            view.entities.retain(|entry| {
                !states.player_ref_hidden_from(
                    &runtime,
                    actor,
                    world_spatial::EntityRef {
                        identity: entry.identity,
                        generation: entry.generation,
                    },
                    now,
                )
            });
            self.states.staff_world.filter(actor, &mut view);
            return Some(view);
        }
        let frame = self.wire_position_frame(&runtime)?;
        let visible = runtime.visible_entities();
        let origin = visible
            .players
            .iter()
            .find(|entry| entry.actor == actor)?
            .position;
        let origin =
            crate::movement::interest::VisibilityPosition::new(origin.x, origin.y, origin.floor)
                .ok()?;
        let in_view = |position: crate::foundation::MovementLocalPosition| {
            crate::movement::interest::VisibilityPosition::new(
                position.x,
                position.y,
                position.floor,
            )
            .is_ok_and(|position| {
                crate::movement::interest::VisibilitySettings::REFERENCE.can_see(origin, position)
            })
        };
        // Use the wire interest owner's exact floor/rectangle rules before cloning
        // health/policy and reading conditions. A full World has tens of thousands
        // of distant creatures; none need per-connection enrichment.
        // Reuse the same spell-state guard for visibility, source icons and
        // LIGHTS; never reacquire the held mutex during this projection.
        let census = runtime.positioned_melee_census().ok();
        let mut entities = (visible
            .players
            .iter()
            .map(|entry| (VisibleKind::Player, entry)))
        .chain(
            visible
                .creatures
                .iter()
                .map(|entry| (VisibleKind::Creature, entry)),
        )
        .chain(visible.npcs.iter().map(|entry| (VisibleKind::Npc, entry)))
        .filter(|(_, entry)| in_view(entry.position))
        .filter(|(_, entry)| !states.player_hidden_from(&runtime, actor, entry.actor, now))
        .map(|(kind, entry)| world_spatial::ChannelEntity {
            source_icons: map_projection::source_icons(
                &runtime,
                kind,
                entry.actor,
                census.as_ref().and_then(|members| {
                    let (_, _, session) =
                        members.iter().find(|(actor, _, _)| *actor == entry.actor)?;
                    states
                        .get(&runtime, entry.actor, (*session)?)?
                        .soul_war_torment_icon_count()
                }),
            ),
            motion: runtime.actor_motion(entry.actor).map(
                |(translation_revision, step_duration_ms, mount_look_type, _)| {
                    oteryn_protocol_oteryn::actor_motion::ActorMotion {
                        translation_revision,
                        step_duration_ms,
                        mount_look_type,
                        prewalk_ms: [0; 8],
                    }
                },
            ),
            display_name: None,
            health_percent: runtime
                .companion_snapshot(entry.actor)
                .ok()
                .map_or(100, |s| {
                    u8::try_from(
                        (i128::from(s.health) * 100 / i128::from(s.maximum_health)).clamp(1, 100),
                    )
                    .unwrap_or(100)
                }),
            direction: match runtime
                .read_actor_position(entry.actor)
                .ok()
                .and_then(|at| at.facing())
            {
                Some(crate::foundation::MovementFacing::North) => StepDirection::North,
                Some(crate::foundation::MovementFacing::East) => StepDirection::East,
                Some(crate::foundation::MovementFacing::West) => StepDirection::West,
                Some(crate::foundation::MovementFacing::South) | None => StepDirection::South,
            },
            kind,
            identity: entry.actor.placement_identity(),
            generation: entry.generation,
            position: ActorPosition {
                x: entry.position.x,
                y: entry.position.y,
                floor: entry.position.floor,
            },
            revision: entry.revision,
        })
        .chain(item_ref_admission::visible_corpses(
            &runtime,
            self.active_generation,
        ))
        .chain(self.source_volatile_entities(&runtime))
        .map(|entry| frame.project_entity(entry))
        .collect::<Option<Vec<_>>>()?;
        if let Some(own_session) = own_session
            && let Some(own) = entities
                .iter_mut()
                .find(|entry| entry.identity == actor.placement_identity())
            && let Some(motion) = &mut own.motion
        {
            let (none, doors);
            let blocking: &dyn crate::map::floor::CellBlocker = if self
                .rooms()
                .gate_source_world()
                .is_some_and(|room| room.source_world().is_some())
            {
                none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
                &none
            } else if let Some(map) = self.bundle_map() {
                doors = crate::map::floor::BundleDoors(&map.facts);
                &doors
            } else {
                &legacy
            };
            let door_access = super::super::paced_movement::PlayerDoorAccess {
                inner: blocking,
                level: states
                    .get(&runtime, actor, own_session)
                    .map(|state| state.character_facts().level),
                states: &self.states,
                session: own_session,
            };
            let blocking = super::super::pvp_live::PvpBlocker {
                inner: &door_access,
                cells: self.movement_cells(),
                blocked: super::super::pvp_live::pz_blocked(&states, actor, own_session, now),
            };
            motion.prewalk_ms = super::super::actor_spell::actor_movement::prewalk_forecast(
                &runtime,
                &states,
                self.movement_cells(),
                actor,
                own_session,
                now.get(),
                equipment
                    .as_ref()
                    .and_then(|read| read.current_delta(&runtime, &states, actor, own_session)),
                &blocking,
            );
        }
        // CLOCK-1 (§11.4): an actor's light is its brightest current LIGHT condition, from the
        // runtime actor-condition owner (players and creatures) and, for a player, its spell
        // state, read under the same runtime lock (lock order: runtime, then spell_states). A
        // store whose owner time is ahead of `now_us` gives no light. Equipped items and monster
        // content carry no light source yet, so they add none. The census includes players whose
        // control was lost: they stay visible during reconnect grace, so their light stays too.
        let now_us = self.owner_now().get();
        let mut lights = world_spatial::EntityLights::new();
        if let Some(census) = census {
            for (actor, position, session) in census {
                if !in_view(position.position()) {
                    continue;
                }
                let spell = session
                    .and_then(|session| states.get(&runtime, actor, session))
                    .map(|state| state.owned_conditions())
                    .filter(|conditions| conditions.accepts_time(now_us))
                    .and_then(|conditions| conditions.light_at(now_us));
                let owned = runtime
                    .actor_conditions_at(actor, session, now_us)
                    .ok()
                    .and_then(|conditions| conditions.light_at(now_us));
                let brightest = match (spell, owned) {
                    (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
                    (a, b) => a.or(b),
                };
                if let Some((level, color)) = brightest
                    && level != 0
                {
                    lights.insert(
                        actor.placement_identity(),
                        world_spatial::EntityLight {
                            level,
                            color: color.unwrap_or(crate::world_clock::LIGHT_COLOR),
                        },
                    );
                }
            }
        }
        let mut view = world_spatial::ChannelEntities {
            content_generation: runtime.content_pin().client_artifact_digest(),
            observer: actor.placement_identity(),
            entities,
            lights,
            observed_at_ms: now_us / 1_000,
        };
        self.states.staff_world.filter(actor, &mut view);
        Some(view)
    }
}
