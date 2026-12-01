//! The Cradle source lever, native phase progression and durable cooldown.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, OwnerDamageCommand};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, cradle as source};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn cradle_cooldown_and_phase_progression_through_source_lever_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(true, false)
}

#[test]
fn cradle_underlevel_source_lever_refuses_without_cooldown_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(false, false)
}

#[test]
fn cradle_successor_replaces_the_exact_unpublished_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(true, true)
}

fn scenario(qualified: bool, interrupted: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("cradle", move || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "cradle", false, false).await?;
            let result: TestResult = async {
                // Keep the independent native source registered for genuine peer bootstrap.
                let _source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
                let fresh = prepare_current_session(&h).await?;
                let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                    .into_iter()
                    .find(|c| c.key == source::KEY)
                    .ok_or("production Cradle callback")?;
                let trigger = callback.selector.position.ok_or("lever position")?;
                let room_def = callback.effects.encounter.as_ref().ok_or("source room")?;
                let arena: Vec<_> = (room_def.room_min.x..=room_def.room_max.x)
                    .flat_map(|x| (room_def.room_min.y..=room_def.room_max.y)
                        .map(move |y| Position { x, y, floor: trigger.floor }))
                    .chain([source::EXIT])
                    .collect();
                let mut deps = Dependencies::new()?;
                let (controller, activated) =
                    super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        deps.admitted.world_id,
                        "content-1",
                    )?;
                let generation = controller.active().ok_or("active generation")?;
                let native = generation.native_gameplay().ok_or("native profiles")?;
                let world = super::quest_world_callbacks_fixtures::world_cells(
                    &callback, trigger, 8911, 2, &[], &[], Some((native, &[])), &arena,
                )?;
                let cells = world
                    .movement_cells(activated.qualified_room().movement_cells())
                    .map_err(debug)?;
                let frame = world.frame_binding_digest(deps.admitted.world_id);
                let room = activated
                    .qualified_room()
                    .bundle_view(
                        cells.clone(),
                        frame,
                        world.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: 33812,
                            y: 32584,
                            floor: 12,
                        },
                    )
                    .ok_or("bundle room")?;
                let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                    deps.admitted.world_id,
                    1,
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    frame,
                    world.map_revision_digest(),
                    (33812, 32584, 12),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    256,
                    pin,
                )
                .map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(deps.admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(
                        deps.actor,
                        MovementLocalPosition {
                            x: 33812,
                            y: 32584,
                            floor: 12,
                        },
                    )
                    .map_err(debug)?;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
                owner.quest_catalogue = Some(Arc::new(
                    oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                        .map_err(debug)?
                        .catalogue()
                        .clone(),
                ));
                let mut admitted = deps.admitted;
                admitted.runtime_actor = Some(deps.actor);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "fence")?
                    .ok_or("fence")?;
                admitted.item_fence = Some(fence.item_fence());
                sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
                // Bind native progression at root revision one, before starter or build writes.
                // The generic historical seed carries incompatible policy/evidence revisions.
                Box::pin(
                    super::srx3_activity_source_fixture::prepare_player_with_operation(
                        &h,
                        &owner,
                        &mut admitted,
                        room_def.minimum_level - u32::from(!qualified),
                        "monk",
                        fresh.operation(),
                    ),
                )
                .await?;
                assert!(
                    owner
                        .progression_binding(admitted.game_session_id)
                        .is_some()
                );
                owner.admit_quest_session(&admitted).await;
                assert!(owner.refresh_source_party_presence(deps.actor, admitted.game_session_id).await);
                let key = oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 2)
                    .ok_or("lever key")?;
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                if interrupted {
                    owner.states.quest_callbacks.interrupt_source_boss_before_projection
                        .store(true, std::sync::atomic::Ordering::Release);
                }
                let used = owner.use_object(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 4,
                        item_fence: admitted.item_fence,
                    },
                    WorldObjectTarget { placement, expected_revision: 0 },
                ).await;
                assert_eq!(
                    used.disposition,
                    if qualified && !interrupted { UseDisposition::Committed } else { UseDisposition::Rejected }
                );
                assert_eq!(
                    super::source_boss_handoff_fixtures::active_cooldowns(
                        &h, crate::durability::boss_encounter::SourceBossLever::Cradle,
                    ).await?.len(),
                    usize::from(qualified)
                );
                if !qualified {
                    return Ok(());
                }
                if interrupted {
                    let current = owner.current_quest_fence(admitted.game_session_id)
                        .await.map_err(debug)?.ok_or("paid party fence")?;
                    return super::source_boss_handoff_fixtures::assert_paid_handoff(
                        &h, &deps, &owner,
                        crate::durability::boss_encounter::SourceBossLever::Cradle,
                        vec![current.item_fence()], true,
                    ).await;
                }
                let now = owner.owner_now().get();
                let queue = owner.states.attack.lock().await.kills().clone();
                {
                    let mut runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.try_lock().map_err(|_| "fixture spell state is busy")?;
                    let census = runtime.positioned_melee_census().map_err(debug)?;
                    let death_target = |key: &str| -> TestResult<Vec<_>> {
                        Ok(census.iter().map(|entry| entry.0).filter(|actor| {
                            runtime.matches_live_creature_identity(*actor, key.as_bytes())
                        }).collect())
                    };
                    let ants = death_target("oteryn:creature.antenna")?;
                    let doctors = death_target("oteryn:creature.doctor_marrow")?;
                    let doctor = *doctors.first().ok_or("exact doctor")?;
                    assert_eq!(doctors.len(), 1);
                    assert_eq!(
                        ants.len(),
                        room_def.monsters.iter().filter(|m| m.creature == "oteryn:creature.antenna").count()
                    );
                    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now);
                    let dealer = deps.actor;
                    let session = admitted.game_session_id;
                    let damage = |runtime: &mut ChannelRuntimeV1, target, command, species: &str| -> TestResult<_> {
                        let health = runtime.companion_snapshot(target).map_err(debug)?.health;
                        runtime.borrow_exact_actor_commit_at(now / 1000).commit_damage_for_bound_attacker(
                            target, dealer, CommandRef::new(session, CommandId::new(command).map_err(debug)?), 0,
                            OwnerDamageCommand {
                                target: species.as_bytes(), occurrence: b"cradle", binding: b"cradle\0phase",
                                damage: health,
                            },
                        ).map_err(debug)
                    };
                    let doctor_key = "oteryn:creature.doctor_marrow";
                    let initial = runtime.companion_snapshot(doctor).map_err(debug)?.health;
                    damage(&mut runtime, doctor, 10, doctor_key).map_err(debug)?;
                    assert_eq!(runtime.companion_snapshot(doctor).map_err(debug)?.health, initial);
                    let lease = runtime.bound_attacker_lease(dealer, session).map_err(debug)?;
                    for (ordinal, ant) in ants.into_iter().enumerate() {
                        damage(&mut runtime, ant, 11 + ordinal as u64, "oteryn:creature.antenna").map_err(debug)?;
                        crate::gameplay_transport::kill_reward::record_creature_kill(
                            &mut runtime,
                            crate::gameplay_transport::kill_reward::KillSink {
                                prey: Some(&states), activity: &[], queue: &queue, rewards: owner.reward_table(), charms: None,
                            },
                            ant,
                            crate::combat::CapturedRewardPrincipal {
                                character: lease.character_id(), lease_generation: lease.generation(),
                                session, actor: dealer,
                            },
                            now / 1000, Some(owner.owner_now()),
                        );
                    }
                    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now);
                    damage(&mut runtime, doctor, 20, doctor_key).map_err(debug)?;
                    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now + 10_000_000);
                    assert!(!runtime.contains_live_creature(doctor));
                    let spawned = runtime.positioned_melee_census().map_err(debug)?.into_iter().any(|(actor, _, _)| {
                        runtime.matches_live_creature_identity(actor, b"oteryn:creature.alchemist_container")
                    });
                    assert!(spawned);
                }
                Ok(())
            }.await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup?;
            Ok(())
        })
    })
}
