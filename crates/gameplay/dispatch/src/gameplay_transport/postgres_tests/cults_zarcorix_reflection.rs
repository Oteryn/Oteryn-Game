use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, reset};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn cults_zarcorix_blocked_auto_attack_does_not_reflect_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("cults-zarcorix", || {
        run(async |admin| {
            reset();
            let scene = super::srx3_activity_source_fixture::SourceScene::new(
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
                MovementLocalPosition {
                    x: 33776,
                    y: 31665,
                    floor: 14,
                },
            )?;
            let room = &scene.room;
            let pin = &scene.pin;
            let deps = Dependencies::with_content_and_capacity(
                pin.clone(),
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                8,
            )?;
            let active = scene
                .controller
                .active()
                .ok_or("actual native activation")?;
            let native = active
                .native_gameplay()
                .ok_or("actual full native gameplay")?;
            let h = Harness::create_with_admission_seed(admin, "cults_zarcorix", false, false)
                .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            super::srx3_activity_source_fixture::install_scene(
                &mut owner,
                &scene,
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
            )?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, pin).await?;
            let mut admitted = deps.admitted;
            super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 500)
                .await?;
            let player = admitted.runtime_actor.ok_or("actual admitted player")?;
            let (zarcorix, target) = {
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let origin = runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position();
                let at = [(1, 0), (0, 1), (-1, 0), (0, -1)]
                    .into_iter()
                    .map(|(x, y)| MovementLocalPosition {
                        x: origin.x + x,
                        y: origin.y + y,
                        floor: origin.floor,
                    })
                    .find(|at| {
                        room.movement_cells().index().lookup(
                            room.movement_cells().scope(),
                            crate::content::LogicalCell {
                                x: at.x,
                                y: at.y,
                                z: i32::from(at.floor),
                            },
                        ) == Ok(crate::content::CollisionClass::Walkable)
                            && runtime.native_summon_cell_free(*at)
                    })
                    .ok_or("real adjacent walkable native cell")?;
                let zarcorix = runtime
                    .spawn_arena_opponent("oteryn:creature.zarcorix_of_yalahar", at, |r, p| {
                        Some(p == at && r.native_summon_cell_free(p))
                    })
                    .map_err(debug)?;
                assert!(
                    runtime
                        .native_health_event(zarcorix)
                        .map_err(debug)?
                        .is_some(),
                    "actual bounded native source callback token"
                );
                let row = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .find(|row| row.actor == zarcorix)
                    .ok_or("actual visible source zarcorix")?;
                (
                    zarcorix,
                    oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                        identity: zarcorix.placement_identity(),
                        generation: row.generation,
                    },
                )
            };
            assert_eq!(
                owner
                    .select_attack_target(player, admitted.game_session_id, 947, Some(target))
                    .await,
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
            owner
                .refresh_attack_weapon(player, admitted.game_session_id)
                .await;
            let vitals = |runtime: &crate::foundation::ChannelRuntimeV1,
                          states: &crate::gameplay_transport::actor_spell::ChannelSpellStates| {
                states
                    .read_owned_player_state_test_snapshot(runtime, player, admitted.game_session_id)
                    .map(|state| state.vitals().health)
                    .ok_or("admitted attacker health")
            };
            let (boss_before, player_before) = {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                (runtime.companion_snapshot(zarcorix).map_err(debug)?.health, vitals(&runtime, &states)?)
            };
            for _ in 0..16 {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(3))
                    .ok_or("semantic swing clock")?;
                owner.refresh_attack_weapon(player, admitted.game_session_id).await;
                owner.drain_auto_attacks().await;
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(runtime.companion_snapshot(zarcorix).map_err(debug)?.health, boss_before);
                assert_eq!(vitals(&runtime, &states)?, player_before);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
