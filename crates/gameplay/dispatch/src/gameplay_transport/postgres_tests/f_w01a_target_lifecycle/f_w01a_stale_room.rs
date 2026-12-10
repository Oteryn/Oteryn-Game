//! A retained room from a superseded content pin cannot run the current monster cycle.
use super::super::fixture::{debug, id};
use super::super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::super::{Dependencies, TestResult, prepare_current_session};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn f_w01a_obsolete_room_cannot_advance_live_monster_cooldown() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active content")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let old_room = Dependencies::new()?.room;
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        deps.initialize_player(&owner, deps.actor, deps.admitted.game_session_id)
            .await;
        assert_ne!(
            old_room.movement_cells().scope().generation_digest,
            deps.room.movement_cells().scope().generation_digest
        );

        let (deadline, sequence) = {
            let states = owner.states.spell_states.lock().await;
            (states.next_monster_ai_pass_us, states.monster_ai_sequence)
        };
        let live_rooms = owner.rooms.clone();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(&deps.room), Some(&old_room));
        let now = SemanticTimeMicros::from_micros(10_000_000);
        owner.drain_monster_melee_at(now).await;
        {
            let states = owner.states.spell_states.lock().await;
            assert_eq!(states.next_monster_ai_pass_us, deadline);
            assert_eq!(states.monster_ai_sequence, sequence);
            assert!(states.monster_melee.creature_ai.state(rat).is_none());
        }

        owner.rooms = live_rooms;
        owner.drain_monster_melee_at(now).await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(states.monster_ai_sequence, sequence + 1);
        assert_eq!(
            states
                .monster_melee
                .creature_ai
                .state(rat)
                .and_then(|state| state.target()),
            Some(deps.actor)
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w01a_obsolete_room_cannot_advance_live_monster_cooldown"
        );
        Ok(())
    })
}
