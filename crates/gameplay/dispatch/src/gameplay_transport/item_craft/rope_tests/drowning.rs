use super::*;

#[test]
fn rope_pull_clears_drowning_when_a_player_lands_on_dry_ground() -> TestResult {
    use crate::gameplay_transport::channel_states::ChannelSessionStates;
    use crate::gameplay_transport::paced_movement::underwater_drown::{
        is_environment_drown, underwater,
    };
    use crate::gameplay_transport::world_map::MapViewSource;
    use oteryn_gameplay_dispatch_movement::gameplay_transport::rope::pull;

    let owner = Owner::new();
    let origin = MovementLocalPosition {
        x: 12,
        y: 10,
        floor: 8,
    };
    let destination = MovementLocalPosition {
        x: 12,
        y: 11,
        floor: 7,
    };
    let mut runtime = owner.runtime.borrow_mut();
    let mut states = owner.states.borrow_mut();
    let at =
        crate::gameplay_transport::bundle_map_position(&mut runtime, &owner.cells, owner.actor)
            .ok_or("qualified rope map")?;
    let session = GameSessionId::decode(&id(8))?;
    let reservation = runtime
        .reserve_fresh_session(session)
        .map_err(|error| format!("{error:?}"))?;
    let actor = runtime
        .commit_fresh_session(reservation)
        .map_err(|error| format!("{error:?}"))?;
    runtime
        .initialize_pinned_test_position(actor, origin)
        .map_err(|error| format!("{error:?}"))?;
    let now = SemanticTimeMicros::from_micros(100);
    states
        .initialize(
            &runtime,
            actor,
            session,
            crate::gameplay_transport::actor_spell::tests::FACTS,
            (0, 0),
            now,
        )
        .ok_or("initialize pulled player spell state")?;
    assert!(underwater(at.map, origin));
    assert!(!underwater(at.map, destination));
    assert!(states.stage_underwater_step(&runtime, actor, session, now.get(), false, true));
    let drowns = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| {
        let state = states
            .get(runtime, actor, session)
            .ok_or("pulled player state")?;
        Ok::<_, Box<dyn std::error::Error>>(
            state
                .owned_conditions()
                .instances()
                .iter()
                .any(|effect| is_environment_drown(effect.provenance())),
        )
    };
    assert!(drowns(&runtime, &states)?);

    let facts = at.map.facts.pinned();
    let source = MapViewSource {
        overlay: &at.map.overlay,
        facts: &facts,
        content_generation: at.content_generation,
        reset_epoch: 0,
    };
    let result = pull::pull(
        &mut runtime,
        &mut states,
        &owner.cells,
        at.map,
        &source,
        &ChannelSessionStates::default(),
        crate::map::overlay::TilePos {
            x: 12,
            y: 10,
            floor: -7,
        },
        now,
        None,
    );
    assert!(matches!(result, Ok(pull::Pull::Player { actor: moved, .. }) if moved == actor));
    assert_eq!(
        runtime
            .read_actor_position(actor)
            .map_err(|error| format!("{error:?}"))?
            .position(),
        destination
    );
    assert!(!drowns(&runtime, &states)?);
    Ok(())
}
