//! The real Channel think admits only qualified profiles and keeps the donor retarget cadence.
use super::super::fixture::{debug, id};
use super::super::loop_monster_fixtures::fixture::{cell, dependencies, run_case};
use super::super::{TestResult, prepare_current_session};
use crate::foundation::GameSessionId;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn f_w01a_missing_snake_profile_leaves_the_valid_rat_schedule_running() -> TestResult {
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
            crate::content::native_gameplay::test_support::activated_loop_monster_missing_child(
                world,
            );
        let active = controller.active().ok_or("active content")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        deps.initialize_player(&owner, deps.actor, deps.admitted.game_session_id)
            .await;
        let snake = {
            let mut runtime = deps.runtime.lock().await;
            let pin = runtime.content_pin().clone();
            runtime
                .realize_native_qualification_spawn(pin, "oteryn:creature.snake", cell(3))
                .map_err(debug)?
                .actor
        };
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(10_000_000))
            .await;
        let states = owner.states.spell_states.lock().await;
        let ai = &states.monster_melee.creature_ai;
        assert!(ai.state(snake).is_none());
        let report = ai
            .last_report_for_test(rat)
            .ok_or("valid rat still thinks")?;
        assert_eq!(report.target, Some(deps.actor));
        assert_eq!(report.proposals.len(), 1);
        assert_eq!(report.summon_proposals.len(), 1);
        drop(states);
        let fields: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_spell_item_receipts WHERE cause_kind=1 AND creature_placement=$1 AND spell_production_key='oteryn:ability.creature.angry_demon.attack-4'",
        )
        .bind(rat.placement_identity().as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(fields, 1);
        assert_eq!(deps.runtime.lock().await.native_summon_count(rat, None), 0);
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w01a_missing_snake_profile_leaves_the_valid_rat_schedule_running"
        );
        Ok(())
    })
}

#[test]
fn f_w01a_hunter_acquires_nearest_and_retargets_only_on_donor_intervals() -> TestResult {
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
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();

        let other_session = GameSessionId::decode(&id(51)).map_err(debug)?;
        let (hunter, other) = {
            let mut runtime = deps.runtime.lock().await;
            runtime.remove_test_actor(rat).map_err(debug)?;
            let pin = runtime.content_pin().clone();
            let hunter = runtime
                .realize_native_qualification_spawn(pin, "oteryn:creature.hunter", cell(2))
                .map_err(debug)?
                .actor;
            let reservation = runtime
                .reserve_fresh_session(other_session)
                .map_err(debug)?;
            let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_source_pinned_lab_player_position(other, other_session, cell(4))
                .map_err(debug)?;
            (hunter, other)
        };
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            for (actor, session) in [
                (deps.actor, deps.admitted.game_session_id),
                (other, other_session),
            ] {
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            max_health: 100_000,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .ok_or("current player vitals")?;
            }
        }

        // Crystal 201189f8: data-crystal/monster/humans/hunter.lua:38-41,58.
        // src/creatures/monsters/monster.cpp:1295-1349 runs the authored switch interval.
        let mut previous = None;
        let mut thinks = 0_u32;
        for second in 10..522 {
            owner
                .drain_monster_melee_at(SemanticTimeMicros::from_micros(second * 1_000_000))
                .await;
            let states = owner.states.spell_states.lock().await;
            let report = states
                .monster_melee
                .creature_ai
                .last_report_for_test(hunter)
                .ok_or("qualified Hunter think")?;
            if previous == Some(report.sequence) {
                continue;
            }
            previous = Some(report.sequence);
            thinks += 1;
            let target = report.target.ok_or("one of two eligible players")?;
            assert!(target == deps.actor || target == other);
            if thinks == 1 {
                assert_eq!(
                    target, deps.actor,
                    "initial search chooses the adjacent player"
                );
            }
            if report.target_changed {
                assert_eq!(
                    thinks % 4,
                    0,
                    "1,000 ms thinks must respect a 4,000 ms interval"
                );
                eprintln!(
                    "POSTGRES_CASE_COMPLETED f_w01a_hunter_acquires_nearest_and_retargets_only_on_donor_intervals"
                );
                return Ok(());
            }
        }
        Err("the Hunter never reached an accepted source retarget draw".into())
    })
}
