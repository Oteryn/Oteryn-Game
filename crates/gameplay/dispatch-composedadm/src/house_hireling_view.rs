//! Views of the native House owner. Ephemeral actors never enter durable Hireling receipts.
use oteryn_gameplay_dispatch_core::{
    ExactActorRef, GameSessionId,
    composedadm_seam::{ChannelEntities, ChannelEntity, VisibleKind},
};
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities::{CarrierError, ChannelRuntimeV1, MovementFacing};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::{EntityLights, EntityRef};

fn direction(facing: Option<MovementFacing>) -> StepDirection {
    match facing {
        Some(MovementFacing::North) => StepDirection::North,
        Some(MovementFacing::East) => StepDirection::East,
        Some(MovementFacing::West) => StepDirection::West,
        Some(MovementFacing::South) | None => StepDirection::South,
    }
}

pub fn entities(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    observed_at_ms: u64,
) -> Result<Option<ChannelEntities>, CarrierError> {
    let Some((session, _)) = runtime.house_observer(observer)? else {
        return Ok(None);
    };
    let mut entities = Vec::new();
    for entry in runtime.house_visible_players(observer, session)? {
        let (entry_session, _) = runtime
            .house_observer(entry.actor)?
            .ok_or(CarrierError::WrongScope)?;
        let movement = runtime.read_house_movement(entry.actor, entry_session)?;
        entities.push(ChannelEntity {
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
            kind: VisibleKind::Player,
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
            .map(|entry| ChannelEntity {
                source_icons:
                    oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: direction(Some(entry.direction)),
                kind: VisibleKind::Hireling,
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
    Ok(Some(ChannelEntities {
        content_generation: runtime.content_pin().client_artifact_digest(),
        observer: observer.placement_identity(),
        entities,
        lights: EntityLights::new(),
        observed_at_ms,
    }))
}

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
                hireling: durability::house_hireling::npc_identity(&entry.key)?,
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

#[cfg(test)]
#[path = "house_hireling_view/tests.rs"]
mod tests;
