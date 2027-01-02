//! One battle row from the frame that shows a creature to the frame that takes it away.
use super::*;

/// The names on the list, sorted.
fn names(world: &mut World) -> Vec<String> {
    let mut names: Vec<_> = world
        .query::<(&RowCaption, &Text)>()
        .iter(world)
        .map(|(_, text)| text.0.clone())
        .collect();
    names.sort();
    names
}

fn wounded(health_percent: u8) -> Result<WorldSpatialEntity, oteryn_session::SessionError> {
    monster(spatial::EntityDetail::Actor {
        direction: oteryn_session::StepDirection::South,
        appearance_ref: 1,
        health_percent,
    })
}

#[test]
fn a_battle_row_follows_its_creature_from_appearance_to_departure() -> TestResult {
    run(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) = admit(HIDDEN_CAPS, &[]).await?;
                let (mut app, commands, outbox) = super::super::super::tests::app()?;
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                until(&mut app, "the row of the first creature", |world| {
                    names(world) == ["Ally"]
                })
                .await?;

                let creature = wounded(100)?;
                let target = creature.entity;
                monster_delta(&mut peer, 1, vec![creature], Vec::new()).await?;
                until(&mut app, "the row of the new creature", |world| {
                    names(world) == ["Ally", "The Monster"]
                })
                .await?;
                assert_eq!(health_fill(app.world_mut(), target), Some(percent(100.)));

                monster_delta(&mut peer, 2, Vec::new(), vec![wounded(40)?]).await?;
                until(&mut app, "the bar of the wounded creature", |world| {
                    health_fill(world, target) != Some(percent(100.))
                })
                .await?;
                let world = app.world_mut();
                assert_eq!(health_fill(world, target), Some(percent(40.)));
                assert_eq!(health_fill(world, TARGET), Some(percent(100.)));
                assert_eq!(names(world), ["Ally", "The Monster"]);

                let leave = spatial::encode_world_spatial_entities_delta_with_fields(
                    &spatial::WorldSpatialEntitiesDelta {
                        content_generation: CONTENT,
                        actor_position: POSITION,
                        enter: Vec::new(),
                        update: Vec::new(),
                        leave: vec![target],
                    },
                    spatial::EntityFields::selected(HIDDEN_CAPS),
                    &spatial::EntityLights::new(),
                )
                .map_err(oteryn_session::SessionError::WorldSpatial)?;
                let frame = wire::encode_state_delta(
                    1,
                    3,
                    wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    3,
                    4,
                    spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    &leave,
                )?;
                oteryn_session::write_frame(&mut peer, &frame).await?;
                until(&mut app, "the row of the creature that left", |world| {
                    names(world) == ["Ally"]
                })
                .await?;
                let world = app.world_mut();
                assert_eq!(health_fill(world, target), None);
                assert_eq!(health_fill(world, TARGET), Some(percent(100.)));
                task.abort();
                Ok(())
            })
    })
}
