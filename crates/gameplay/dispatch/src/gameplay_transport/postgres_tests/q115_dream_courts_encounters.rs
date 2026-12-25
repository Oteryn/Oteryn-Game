//! Production USE and encounter deadlines against the retained quest rooms.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, OwnerDamageCommand};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{EncounterPhase, Position, TimedMechanic};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn faceless_bane_lever_spawns_protected_boss_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("faceless-bane")
}

#[test]
fn nightmare_beast_lever_ejects_expired_curse_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("the-nightmare-beast")
}

fn local(pos: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        floor: -i16::from(pos.floor),
    }
}

fn scenario(name: &'static str) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "q115_dream_courts", false, false)
                .await?;
            let fresh = prepare_current_session(&h).await?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("generation")?;
            let native = generation.native_gameplay().ok_or("native gameplay")?;
            let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                .into_iter()
                .find(|c| c.key == format!("oteryn:quest-callback/dream-courts/{name}"))
                .ok_or("phase callback")?;
            let selector = callback.selector.native.ok_or("native lever")?;
            let room = callback.effects.encounter.as_ref().ok_or("encounter")?;
            let Some(EncounterPhase::TimedInteraction(config)) = &room.phase else {
                return Err("timed phase missing".into());
            };
            let at = selector.position;
            let world =
                super::qcx_dream_courts_world::retained_world((at.x, at.y, at.floor), native)?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let start = local(Position {
                x: world.start().x,
                y: world.start().y,
                floor: world.start().floor,
            });
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let qualified = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: start.x,
                        y: start.y,
                        floor: start.floor,
                    },
                )
                .ok_or("retained room")?;
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (start.x, start.y, start.floor),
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
                .initialize_pinned_test_position(deps.actor, start)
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
            owner.rooms =
                crate::gameplay_transport::SeamRooms::new(Some(&qualified), Some(&qualified));
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
            Box::pin(
                super::srx3_activity_source_fixture::prepare_player_with_operation(
                    &h,
                    &owner,
                    &mut admitted,
                    room.minimum_level,
                    "monk",
                    fresh.operation(),
                ),
            )
            .await?;
            owner.admit_quest_session(&admitted).await;
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                    .await
            );
            let station = room
                .players
                .iter()
                .find(|p| p.from.x.abs_diff(at.x) <= 1 && p.from.y.abs_diff(at.y) <= 1)
                .ok_or("nearby staging tile")?;
            {
                let mut runtime = owner.runtime.lock().await;
                let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
                if expected.position() != local(station.from) {
                    let doors = crate::map::floor::BundleDoors(world.facts());
                    let proof = crate::map::floor::prepare_quest_callback_teleport(
                        &runtime,
                        &cells,
                        deps.actor,
                        admitted.game_session_id,
                        expected,
                        local(station.from),
                        false,
                        &doors,
                    )
                    .map_err(debug)?;
                    runtime
                        .commit_quest_relocation(vec![proof], || true)
                        .map_err(debug)?;
                }
            }
            let key =
                oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, selector.ordinal)
                    .ok_or("lever placement")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let outcome = super::questpc8_authored_programmes_fixtures::use_target(
                &mut owner,
                &mut admitted,
                1,
                &WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                },
            )
            .await?;
            assert_eq!(outcome, UseDisposition::Committed);
            let paid: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_source_boss_admissions WHERE octet_length(party)=16",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(paid, 1);

            {
                let mut runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local(station.to)
                );
                let monster = &room.monsters[0];
                let boss = runtime
                    .positioned_melee_census()
                    .map_err(debug)?
                    .into_iter()
                    .map(|(actor, _, _)| actor)
                    .find(|actor| {
                        runtime.matches_live_creature_identity(*actor, monster.creature.as_bytes())
                    })
                    .ok_or("admitted boss")?;
                let now = owner.owner_now().get();
                match config.mechanic {
                    TimedMechanic::TileWindow { .. } => assert!(
                        runtime
                            .borrow_exact_actor_commit_at_us(now)
                            .commit_damage(
                                boss,
                                OwnerDamageCommand {
                                    target: monster.creature.as_bytes(),
                                    occurrence: b"protected",
                                    binding: b"protected\0attempt",
                                    damage: 1,
                                }
                            )
                            .is_err()
                    ),
                    TimedMechanic::Curse {
                        first_ms,
                        second_ms,
                        cast_interval_ms,
                        eject,
                        ..
                    } => {
                        let cast = now + u64::from(cast_interval_ms) * 1_000;
                        let notice = crate::gameplay_transport::encounter_phases::tick(
                            &mut runtime,
                            &states,
                            cast,
                        );
                        assert_eq!(
                            notice.first().map(|(session, _)| *session),
                            Some(admitted.game_session_id)
                        );
                        crate::gameplay_transport::encounter_phases::tick(
                            &mut runtime,
                            &states,
                            cast + (u64::from(first_ms) + u64::from(second_ms)) * 1_000,
                        );
                        assert_eq!(
                            runtime
                                .read_actor_position(deps.actor)
                                .map_err(debug)?
                                .position(),
                            local(eject)
                        );
                    }
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            Ok(())
        })
    })
}
