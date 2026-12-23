//! hazard_primal.lua:99-135 through the real kill recorder and the creature think turn.
use super::fixture::{Harness, debug, fence};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition, OwnerDamageCommand};
use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const VICTIM: &str = "oteryn:creature.gore_horn";
const PATRIARCH: &str = "oteryn:creature.plunder_patriarch";

#[test]
fn a_hazard_kill_raises_one_plunder_patriarch() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_async(async move |_| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "hazard_death_drops", true, false).await?;
        prepare_current_session(&h).await?;
        let world = fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .ok_or("active source creature policies")?;
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content_and_capacity(
            pin.into_channel_pin(),
            room.clone(),
            native.spell_book().clone(),
            8,
        )?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        assert!(owner.admit_hazard(deps.admitted).await);
        let queue = owner.states.attack.lock().await.kills().clone();

        {
            let mut runtime = owner.runtime.lock().await;
            let session = deps.admitted.game_session_id;
            let player = deps.actor;
            let mut position = MovementLocalPosition {
                x: 33502,
                y: 32740,
                floor: 13,
            };
            runtime
                .initialize_pinned_test_position(player, position)
                .map_err(debug)?;
            runtime
                .install_hazard_world_frame(player, session, "oteryn:frame/world-bundle-v3")
                .map_err(debug)?;
            runtime
                .install_hazard_level(player, session, 12)
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;

            // A pod hit ends the donor's event, so the first death raises no Patriarch.
            for (command, pod_draw, expected) in [(1, 0, 0), (2, 999_999, 1)] {
                position.x += 1;
                let policy = runtime.companion_policy(VICTIM).map_err(debug)?;
                let victim = runtime
                    .admit_encounter_actor(VICTIM, policy.maximum_health, position)
                    .map_err(debug)?;
                runtime
                    .install_creature_policy(victim, VICTIM)
                    .map_err(debug)?;
                runtime
                    .borrow_exact_actor_commit_at(1_000)
                    .commit_swing_damage_for_bound_attacker(
                        victim,
                        player,
                        CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                        1,
                        OwnerDamageCommand {
                            target: VICTIM.as_bytes(),
                            occurrence: session.as_bytes(),
                            binding: b"hazard-death-drop",
                            damage: policy.maximum_health,
                        },
                    )
                    .map_err(debug)?;
                queue.force_hazard_draws(pod_draw, 1);
                let lease = runtime
                    .bound_attacker_lease(player, session)
                    .map_err(debug)?;
                // The second call is a replay of the same death.
                for _ in 0..2 {
                    record_creature_kill(
                        &mut runtime,
                        KillSink {
                            prey: None,
                            activity: &[],
                            queue: &queue,
                            rewards: native.reward_table(),
                            charms: None,
                        },
                        victim,
                        crate::combat::CapturedRewardPrincipal {
                            character: lease.character_id(),
                            lease_generation: lease.generation(),
                            session,
                            actor: player,
                        },
                        1_000,
                        None,
                    );
                }
                crate::gameplay_transport::primal_menace::tick(
                    &owner,
                    &mut runtime,
                    &room,
                    native,
                    2_000,
                );
                let patriarchs = runtime
                    .positioned_actor_census()
                    .map_err(debug)?
                    .into_iter()
                    .filter(|(actor, _, _)| {
                        runtime
                            .companion_snapshot(*actor)
                            .is_ok_and(|view| view.state.policy.definition_key == PATRIARCH)
                    })
                    .count();
                assert_eq!(patriarchs, expected, "pod draw {pod_draw}");
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
