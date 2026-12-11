//! Exercise the native reward-door owner after callback qualification.
use super::fixture::{Harness, debug, id};
use super::qd_world_fixtures::{SAMS, start, world};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, GameSessionId};
use crate::map::door::DoorUse;
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn train6_reward_door_revision_uses_native_owner() -> TestResult {
    scenario(false)
}

#[test]
fn train6_reward_door_opening_revision_uses_native_owner() -> TestResult {
    scenario(true)
}

fn scenario(opening: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "train6_reward_door", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let world = world(SAMS, generation.native_gameplay().ok_or("native gameplay")?)?;
        let origin = super::quest_world_callbacks_fixtures::local(start(SAMS)?);
        // The mine gate sits immediately south of the authored approach in the crop.
        let gate = crate::map::overlay::TilePos {
            y: world.start().y + 1,
            ..world.start()
        };
        let destination = crate::foundation::MovementLocalPosition {
            y: origin.y + 1,
            ..origin
        };
        let key = placement_key(gate, 1).ok_or("Sam/Kroox gate")?;
        let cells = world
            .movement_cells(activation.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let deps = Dependencies::with_content(
            pin,
            activation.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let actor = deps.actor;
        // The callback supplies the successful access decision before calling this owner.
        let map = owner.bundle_map().ok_or("Sam/Kroox map")?;
        let doors = map.facts.doors();
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let level = states
            .get(&runtime, actor, session)
            .ok_or("qualified player state")?
            .character_facts()
            .level;
        let stale = map.facts.object_revision(key);
        assert!(doors.blocks(gate));
        assert_eq!(
            doors.toggle(key, stale, false, level, true),
            Some(DoorUse::Toggled {
                revision: stale + 1,
                open: true
            })
        );
        if opening {
            assert_eq!(
                doors.toggle(key, stale + 1, false, level, true),
                Some(DoorUse::Toggled {
                    revision: stale + 2,
                    open: false
                })
            );
        }
        let revision = map.facts.object_revision(key);
        runtime
            .initialize_pinned_test_position(actor, origin)
            .map_err(debug)?;
        let moving_actor = if opening {
            actor
        } else {
            let occupant_session = GameSessionId::decode(&id(211)).map_err(debug)?;
            let reserved = runtime
                .reserve_fresh_session(occupant_session)
                .map_err(debug)?;
            let occupant = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(occupant, destination)
                .map_err(debug)?;
            occupant
        };
        let before = runtime.read_actor_position(moving_actor).map_err(debug)?;
        let stale_result = owner.execute_reward_door(
            &mut runtime,
            &mut states,
            actor,
            session,
            map,
            key,
            stale,
            None,
        );
        assert_eq!(
            runtime.read_actor_position(moving_actor).map_err(debug)?,
            before
        );
        assert_eq!(map.facts.object_revision(key), revision);
        assert_eq!(doors.blocks(gate), opening);
        assert_eq!(stale_result, UseDisposition::StaleState);

        assert_eq!(
            owner.execute_reward_door(
                &mut runtime,
                &mut states,
                actor,
                session,
                map,
                key,
                revision,
                None
            ),
            UseDisposition::Committed
        );
        assert_eq!(map.facts.object_revision(key), revision + 1);
        assert_eq!(doors.blocks(gate), !opening);
        let after = runtime.read_actor_position(moving_actor).map_err(debug)?;
        assert_eq!(after.revision(), before.revision() + 1);
        if opening {
            assert_eq!(after.position(), destination);
        } else {
            let after = after.position();
            assert_eq!(after.floor, destination.floor);
            assert_eq!(
                after.x.abs_diff(destination.x) + after.y.abs_diff(destination.y),
                1
            );
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                origin
            );
        }
        eprintln!("POSTGRES_CASE_OBSERVED train6_reward_door opening={opening}");
        Ok(())
    })
}
