//! Core part of `gameplay_transport::composed_admission::world_map::house_hireling_view`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// Call under the current runtime lock after the durable House read was reconciled.
    pub fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::hireling::management::Reply> {
        use oteryn_protocol_oteryn::hireling::management::{HirelingActorBinding, Reply};
        let bindings = runtime
            .house_hireling_entities(observer, session)
            .ok()?
            .into_iter()
            .map(|entry| {
                Some(HirelingActorBinding {
                    hireling: crate::durability::house_hireling::npc_identity(&entry.key)?,
                    entity: EntityRef {
                        identity: entry.actor.placement_identity(),
                        generation: entry.actor.actor_local_generation(),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let reply = Reply::Projection(bindings);
        reply.encode()?;
        Some(reply)
    }
}

pub fn direction(facing: Option<crate::foundation::MovementFacing>) -> StepDirection {
    match facing {
        Some(crate::foundation::MovementFacing::North) => StepDirection::North,
        Some(crate::foundation::MovementFacing::East) => StepDirection::East,
        Some(crate::foundation::MovementFacing::West) => StepDirection::West,
        Some(crate::foundation::MovementFacing::South) | None => StepDirection::South,
    }
}

pub fn entities(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    observed_at_ms: u64,
) -> Result<Option<world_spatial::ChannelEntities>, CarrierError> {
    let Some((session, _)) = runtime.house_observer(observer)? else {
        return Ok(None);
    };
    let mut entities = Vec::new();
    for entry in runtime.house_visible_players(observer, session)? {
        let (entry_session, _) = runtime
            .house_observer(entry.actor)?
            .ok_or(CarrierError::WrongScope)?;
        let movement = runtime.read_house_movement(entry.actor, entry_session)?;
        entities.push(world_spatial::ChannelEntity {
            source_icons:
                oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
            motion: runtime.house_actor_motion(entry.actor, entry_session).map(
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
            health_percent: 100,
            direction: direction(movement.facing()),
            kind: world_spatial::VisibleKind::Player,
            identity: entry.actor.placement_identity(),
            generation: entry.generation,
            position: ActorPosition {
                x: entry.position.x,
                y: entry.position.y,
                floor: entry.position.floor,
            },
            revision: entry.revision,
        });
    }
    entities.extend(
        runtime
            .house_hireling_entities(observer, session)?
            .into_iter()
            .map(|entry| world_spatial::ChannelEntity {
                source_icons:
                    oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: direction(Some(entry.direction)),
                kind: world_spatial::VisibleKind::Hireling,
                identity: entry.actor.placement_identity(),
                generation: entry.actor.actor_local_generation(),
                position: ActorPosition {
                    x: entry.position.x,
                    y: entry.position.y,
                    floor: entry.position.floor,
                },
                revision: entry.revision,
            }),
    );
    Ok(Some(world_spatial::ChannelEntities {
        content_generation: runtime.content_pin().client_artifact_digest(),
        observer: observer.placement_identity(),
        entities,
        lights: world_spatial::EntityLights::new(),
        observed_at_ms,
    }))
}

/// What the shown residents give off, from the same sources as in the Channel: the LIGHT
/// conditions of the runtime and of the spell state, the ridden mount and the worn items.
pub fn lights(
    runtime: &ChannelRuntimeV1,
    states: &actor_spell::ChannelSpellStates,
    observer: ExactActorRef,
    shown: &[world_spatial::ChannelEntity],
    now_us: u64,
    copies: &super::super::super::owner_copy::OwnerCopies,
) -> Result<world_spatial::EntityLights, CarrierError> {
    let mut lights = world_spatial::EntityLights::new();
    let Some((observer_session, _)) = runtime.house_observer(observer)? else {
        return Ok(lights);
    };
    for entry in runtime.house_visible_players(observer, observer_session)? {
        let identity = entry.actor.placement_identity();
        if !shown.iter().any(|entity| entity.identity == identity) {
            continue;
        }
        let Some((session, _)) = runtime.house_observer(entry.actor)? else {
            continue;
        };
        let mount = runtime
            .house_actor_motion(entry.actor, session)
            .and_then(|(_, _, look_type, _)| crate::world_clock::mount_light(look_type))
            .map(|(level, color)| (level, Some(color)));
        if let Some((level, color)) = crate::world_clock::brightest_light([
            states.house_light_at(runtime, entry.actor, session, now_us),
            runtime.house_actor_light_at(entry.actor, session, now_us),
            mount,
            copies
                .glow(session)
                .map(|(level, color)| (level, Some(color))),
        ]) {
            lights.insert(identity, world_spatial::EntityLight { level, color });
        }
    }
    Ok(lights)
}
