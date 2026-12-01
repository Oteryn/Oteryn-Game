//! Production USE and encounter deadlines against the retained quest rooms.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, OwnerDamageCommand};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{EncounterPhase, Position, TimedMechanic};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn faceless_bane_lever_spawns_protected_boss_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("faceless-bane", false)
}

#[test]
fn nightmare_beast_lever_ejects_expired_curse_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("the-nightmare-beast", false)
}

fn local(pos: Position) -> MovementLocalPosition {
    MovementLocalPosition { x: i32::from(pos.x), y: i32::from(pos.y), floor: -i16::from(pos.floor) }
}

#[test]
fn nightmare_beast_pole_creates_a_catcher_before_any_curse_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("the-nightmare-beast", true)
}

fn scenario(name: &'static str, use_pole: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "q115_dream_courts", false, false).await?;
            let fresh = prepare_current_session(&h).await?;
            if use_pole {
                h.seed_pvp_target().await?;
                super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h)
                    .await?;
            }
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id, "content-1",
                )?;
            let generation = controller.active().ok_or("generation")?;
            let native = generation.native_gameplay().ok_or("native gameplay")?;
            let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                .into_iter()
                .find(|c| c.key == format!("oteryn:quest-callback/dream-courts/{name}"))
                .ok_or("phase callback")?;
            let selector = callback.selector.native.as_ref().ok_or("native lever")?;
            let room = callback.effects.encounter.as_ref().ok_or("encounter")?;
            let Some(EncounterPhase::TimedInteraction(config)) = &room.phase else {
                return Err("timed phase missing".into());
            };
            let at = selector.position;
            let world = if use_pole && let TimedMechanic::Curse { pole, eject, .. } = &config.mechanic {
                let cells = [config.exit, *eject].into_iter()
                    .chain(room.monsters.iter().map(|monster| monster.position))
                    .collect::<Vec<_>>();
                super::quest_world_callbacks_fixtures::world_cells(
                    &callback, pole.position, pole.appearance, pole.ordinal, &[], &[],
                    Some((native, &[])), &cells,
                )?
            } else {
                super::retained_quest_world::retained_world((at.x, at.y, at.floor), native)?
            };
            let cells = world.movement_cells(activated.qualified_room().movement_cells()).map_err(debug)?;
            let start = local(Position { x: world.start().x, y: world.start().y, floor: world.start().floor });
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let qualified = activated.qualified_room().bundle_view(
                cells.clone(), frame, world.map_revision_digest(),
                crate::content::NativeEntryStart { x: start.x, y: start.y, floor: start.floor },
            ).ok_or("retained room")?;
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id, 1, generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(), frame, world.map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id, deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1, 1, 1, "runtime-scope-assignment:1", 256, pin,
            ).map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(deps.admitted.game_session_id).map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime.initialize_pinned_test_position(deps.actor, start).map_err(debug)?;
            native.install_companion_policies(&mut runtime).map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&qualified), Some(&qualified));
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?.catalogue().clone()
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
            Box::pin(super::srx3_activity_source_fixture::prepare_player_with_operation(
                &h, &owner, &mut admitted, room.minimum_level, "monk", fresh.operation(),
            )).await?;
            owner.admit_quest_session(&admitted).await;
            assert!(owner.refresh_source_party_presence(deps.actor, admitted.game_session_id).await);
            let station = room.players.iter().find(|p| {
                p.from.x.abs_diff(at.x) <= 1 && p.from.y.abs_diff(at.y) <= 1
            }).ok_or("nearby staging tile")?;
            {
                let mut runtime = owner.runtime.lock().await;
                let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
                if !use_pole && expected.position() != local(station.from) {
                    let doors = crate::map::floor::BundleDoors(world.facts());
                    let proof = crate::map::floor::prepare_quest_callback_teleport(
                        &runtime, &cells, deps.actor, admitted.game_session_id, expected,
                        local(station.from), false, &doors,
                    ).map_err(debug)?;
                    runtime.commit_quest_relocation(vec![proof], || true).map_err(debug)?;
                }
            }
            let peer = if use_pole {
                let actor = super::appearance_change_postgres_fixtures::observer_visibility_tests::initialize(&deps, &owner).await?;
                let session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
                let fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(debug)?
                    .ok_or("peer item fence")?
                    .item_fence();
                Some((actor, session, fence))
            } else {
                None
            };
            if !use_pole {
            let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, selector.ordinal)
                .ok_or("lever placement")?;
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                let outcome = owner
                    .use_object(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: 1,
                            item_fence: admitted.item_fence,
                        },
                        WorldObjectTarget {
                            placement,
                            expected_revision: 0,
                        },
                    )
                    .await;
                assert_eq!(outcome.disposition, UseDisposition::Committed);
                let paid: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_source_boss_admissions WHERE octet_length(party)=$1",
                )
                .bind(if peer.is_some() { 32_i32 } else { 16 })
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(paid, 1);
            }
            if let Some((peer_actor, peer_session, peer_fence)) = peer {
                let TimedMechanic::Curse {
                    pole,
                    pole_reuse_ms,
                    cast_interval_ms,
                    ..
                } = &config.mechanic
                else {
                    return Err("Nightmare Beast curse pole".into());
                };
                let spawn = Position {
                    y: pole.position.y + 1,
                    ..pole.position
                };
                move_player(&owner, deps.actor, admitted.game_session_id, pole.position).await?;
                move_player(&owner, peer_actor, peer_session, spawn).await?;
                // This case begins with the native encounter already admitted.
                // Both pole USE and the player-targeted Item USE use the real world owners.
                {
                    let mut runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    let boss = room.monsters.first().ok_or("Nightmare Beast")?;
                    let health = runtime
                        .companion_policy(&boss.creature)
                        .map_err(debug)?
                        .maximum_health;
                    let actors = runtime
                        .commit_quest_creature_spawn(&[(
                            boss.creature.as_str(),
                            health,
                            local(boss.position),
                        )])
                        .map_err(debug)?;
                    let phase = crate::gameplay_transport::encounter_phases::bind(
                        &mut runtime,
                        room,
                        &callback.key,
                        1,
                        &actors,
                        &[
                            (deps.actor, admitted.game_session_id),
                            (peer_actor, peer_session),
                        ],
                        Vec::new(),
                        None,
                        cells.clone(),
                        owner.owner_now().get(),
                    )
                    .map_err(debug)?;
                    states
                        .encounter_phases
                        .active
                        .lock()
                        .map_err(debug)?
                        .push(phase);
                }
                owner.clock_origin -= std::time::Duration::from_secs(2);
                let key = oteryn_world_bundle::bundle::placement_key(
                    pole.position.floor,
                    pole.position.x,
                    pole.position.y,
                    pole.ordinal,
                )
                .ok_or("curse pole placement")?;
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                let result = owner
                    .use_object(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: 2,
                            item_fence: admitted.item_fence,
                        },
                        WorldObjectTarget {
                            placement,
                            expected_revision: 0,
                        },
                    )
                    .await;
                assert_eq!(
                    result.disposition,
                    UseDisposition::Committed,
                    "pole USE creates a Dream Catcher before anybody is cursed"
                );
                use crate::gameplay_transport::item_view::{ItemKey, SessionItemView};
                use crate::map::view::EntrySource;
                use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget};
                let map = owner.bundle_map().ok_or("curse map")?;
                let reference = native
                    .item_index()
                    .and_then(|index| {
                        index.definition_ref("Item", "oteryn:item.tibia.i29276", "definition-r1")
                    })
                    .ok_or("Dream Catcher definition")?;
                let (_, catcher) = map
                    .facts
                    .movement_item_entries()
                    .into_iter()
                    .find(|(_, entry)| {
                        entry.facts.definition
                            == oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference)
                    })
                    .ok_or("published Dream Catcher")?;
                let EntrySource::Added(catcher) = catcher.source else {
                    return Err("Dream Catcher handle source".into());
                };
                let item = ItemKey::MapAdded(catcher.get());
                let mut view = SessionItemView::resume(Default::default()).with_map_view();
                let handle = view
                    .map_view(&[item], |table| Ok(table.handle(&item)))
                    .map_err(debug)?
                    .ok_or("issued Dream Catcher handle")?;
                let cast = owner.owner_now().get() + u64::from(*cast_interval_ms) * 1_000;
                owner
                    .states
                    .test_owner_time
                    .store(cast, std::sync::atomic::Ordering::Relaxed);
                let cursed = {
                    let mut runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, cast)
                        .first()
                        .map(|(session, _)| *session)
                        .ok_or("initial cursed participant")?
                };
                let (recipient, donor, donor_session, donor_fence) = if cursed == peer_session {
                    (
                        peer_actor,
                        deps.actor,
                        admitted.game_session_id,
                        admitted.item_fence,
                    )
                } else {
                    (deps.actor, peer_actor, peer_session, Some(peer_fence))
                };
                let entity = owner
                    .runtime
                    .lock()
                    .await
                    .visible_entities()
                    .players
                    .into_iter()
                    .find(|player| player.actor == recipient)
                    .ok_or("visible cursed target")?;
                let used = owner
                    .use_event_item(
                        donor,
                        UseCommand {
                            game_session_id: donor_session,
                            command_id: 3,
                            item_fence: donor_fence,
                        },
                        UseIntent {
                            target: UseTarget::Item(handle),
                            use_with: Some(
                                oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                                    identity: recipient.placement_identity(),
                                    generation: entity.generation,
                                },
                            ),
                            use_with_map_item: None,
                            use_with_position: None,
                        },
                        view.resolve(handle),
                        true,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or("targeted Dream Catcher dispatch")?;
                assert_eq!(used.disposition, UseDisposition::Committed);
                use crate::map::view::MapFacts;
                assert!(
                    map.facts.movement_item(catcher.get()).is_none(),
                    "transfer consumes the exact catcher"
                );
                let now = cast / 1000;
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states.encounter_phases.nightmare_curse_look(
                        &runtime,
                        donor,
                        donor_session,
                        now
                    ),
                    Some(235)
                );
                assert_eq!(
                    states
                        .encounter_phases
                        .nightmare_curse_look(&runtime, recipient, cursed, now),
                    None
                );
                drop(states);
                drop(runtime);
                map.facts
                    .expire_movement_items(cast + u64::from(*pole_reuse_ms) * 1000);
                assert_eq!(
                    map.facts.object_revision(key),
                    2,
                    "pole resets after its authored interval"
                );
            } else {
                let mut runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.try_lock().map_err(|_| "fixture spell state is busy")?;
                assert_eq!(runtime.read_actor_position(deps.actor).map_err(debug)?.position(), local(station.to));
                let monster = &room.monsters[0];
                let boss = runtime.positioned_melee_census().map_err(debug)?
                    .into_iter().map(|(actor, _, _)| actor)
                    .find(|actor| runtime.matches_live_creature_identity(*actor, monster.creature.as_bytes()))
                    .ok_or("admitted boss")?;
                let now = owner.owner_now().get();
                match config.mechanic {
                    TimedMechanic::TileWindow { .. } => assert!(runtime.borrow_exact_actor_commit_at_us(now)
                        .commit_damage(boss, OwnerDamageCommand {
                            target: monster.creature.as_bytes(), occurrence: b"protected",
                            binding: b"protected\0attempt", damage: 1,
                        }).is_err()),
                    TimedMechanic::Curse { first_ms, second_ms, cast_interval_ms, eject, .. } => {
                        let cast = now + u64::from(cast_interval_ms) * 1_000;
                        let notice = crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, cast);
                        assert_eq!(notice.first().map(|(session, _)| *session), Some(admitted.game_session_id));
                        crate::gameplay_transport::encounter_phases::tick(
                            &mut runtime, &states, cast + (u64::from(first_ms) + u64::from(second_ms)) * 1_000,
                        );
                        assert_eq!(runtime.read_actor_position(deps.actor).map_err(debug)?.position(), local(eject));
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

async fn move_player(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    to: Position,
) -> TestResult {
    let map = owner.bundle_map().ok_or("room map")?;
    let doors = crate::map::floor::BundleDoors(&map.facts);
    let mut runtime = owner.runtime.lock().await;
    let expected = runtime.read_actor_position(actor).map_err(debug)?;
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime,
        owner.movement_cells(),
        actor,
        session,
        expected,
        local(to),
        false,
        &doors,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}
