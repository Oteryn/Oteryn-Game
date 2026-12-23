//! Production callback admission and native death projection for Payback Time.
use super::fixture::{Harness, debug, id, run};
use super::questpc8_authored_programmes_fixtures::use_target;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, MovementLocalPosition,
    OwnerDamageCommand,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_protocol_oteryn::channel_switch::SwitchLock;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::{Arc, atomic::Ordering};

#[test]
fn wrath_payback_use_clears_room_and_advances_exact_boss_forms_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("wrath-payback", move || {
        run(async |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "wrath_payback", true, false).await?;
            prepare_current_session(&h).await?;
            let mut callback =
                super::quest_world_callbacks_fixtures::callback("authored-wrath-payback")?;
            let origin = callback.selector.position.ok_or("lever")?;
            // Translate the authored geometry to the fixture's map frame.
            let translate = |at: Position| -> TestResult<Position> {
                Ok(Position {
                    x: u16::try_from(i32::from(at.x) - i32::from(origin.x) + 100)?,
                    y: u16::try_from(i32::from(at.y) - i32::from(origin.y) + 101)?,
                    floor: at.floor + 2,
                })
            };
            let trigger = translate(origin)?;
            callback.selector.position = Some(trigger);
            callback.selector.ordinal = Some(1);
            let encounter = callback.effects.encounter.as_mut().ok_or("encounter")?;
            encounter.room_min = translate(encounter.room_min)?;
            encounter.room_max = translate(encounter.room_max)?;
            for monster in &mut encounter.monsters {
                monster.position = translate(monster.position)?;
            }
            let group = encounter.group_lease.as_mut().ok_or("group lease")?;
            group.staging_min = translate(group.staging_min)?;
            group.staging_max = translate(group.staging_max)?;
            group.arrival = translate(group.arrival)?;
            let arrival = group.arrival;
            let lease_us = u64::from(group.duration_ms) * 1000;
            let forms = group.boss_forms.clone();
            let monster_count = encounter.monsters.len();
            let world = super::quest_world_callbacks_fixtures::world_with_cells(
                &callback,
                trigger,
                &[arrival],
            )?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native profiles")?;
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
                        x: 100,
                        y: 100,
                        floor: 7,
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
                (100, 100, 7),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                64,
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
                        x: 100,
                        y: 100,
                        floor: 7,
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
            assert!(
                owner
                    .states
                    .quest_callbacks
                    .fixture
                    .set(vec![callback.clone()])
                    .is_ok()
            );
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
            let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    generation.identity().server_artifact_digest(),
                    fresh.operation(),
                )
                .await
                .map_err(debug)?;
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &crate::durability::starter_grant::StarterTemplate {
                        definition: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2854".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        ..crate::durability::starter_grant::StarterTemplate::main()
                    },
                )
                .await
                .map_err(debug)?;
            // Replacing the fixture runtime does not transfer the admitted Character lease.
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                    .await
            );

            let key =
                oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
                    .ok_or("lever key")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let stale = {
                let mut runtime = owner.runtime.lock().await;
                let [stale] = runtime
                    .commit_quest_creature_spawn(&[(
                        forms[0].as_str(),
                        1,
                        super::quest_world_callbacks_fixtures::local(arrival),
                    )])
                    .map_err(debug)?
                    .try_into()
                    .map_err(|_| "stale creature count")?;
                stale
            };
            let session = admitted.game_session_id;
            owner.states.test_owner_time.store(1, Ordering::Relaxed);
            let lever = |expected_revision| WorldObjectTarget {
                placement: placement.clone(),
                expected_revision,
            };
            let outcome = use_target(&mut owner, &mut admitted, 1, &lever(0)).await?;
            assert_eq!(outcome, UseDisposition::Committed);
            {
                let runtime = owner.runtime.lock().await;
                assert!(!runtime.contains_live_creature(stale));
                assert_eq!(
                    runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    super::quest_world_callbacks_fixtures::local(arrival)
                );
                assert_eq!(
                    runtime.current_live_creature_census().map_err(debug)?.len(),
                    monster_count
                );
                assert!(owner.encounter_blocks_channel_switch(
                    &runtime,
                    deps.actor,
                    session,
                    super::quest_world_callbacks_fixtures::local(arrival),
                ));
                assert_eq!(
                    owner.switch_encounter_lock(&runtime, deps.actor, session),
                    Some(SwitchLock::Event),
                );
            }
            let staging = MovementLocalPosition {
                x: 100,
                y: 100,
                floor: 7,
            };
            let move_member = |runtime: &mut ChannelRuntimeV1,
                               map: &crate::map::boot::BundleMap,
                               destination|
             -> TestResult {
                let closed = crate::map::floor::BundleDoors(&map.facts);
                let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
                let proof = crate::map::floor::prepare_quest_callback_teleport(
                    runtime,
                    &cells,
                    deps.actor,
                    session,
                    expected,
                    destination,
                    false,
                    &closed,
                )
                .map_err(debug)?;
                runtime.commit_source_step(proof).map_err(debug)?;
                Ok(())
            };
            let roster = {
                let mut runtime = owner.runtime.lock().await;
                move_member(
                    &mut runtime,
                    owner.bundle_map().ok_or("bundle map")?,
                    staging,
                )?;
                runtime.current_live_creature_census().map_err(debug)?
            };
            assert_eq!(
                use_target(&mut owner, &mut admitted, 2, &lever(1)).await?,
                UseDisposition::Occupied
            );
            {
                let mut runtime = owner.runtime.lock().await;
                assert!(
                    roster
                        .into_iter()
                        .all(|actor| runtime.contains_live_creature(actor))
                );
                move_member(
                    &mut runtime,
                    owner.bundle_map().ok_or("bundle map")?,
                    super::quest_world_callbacks_fixtures::local(arrival),
                )?;
            }
            for (index, form) in forms.iter().enumerate() {
                let target = {
                    let runtime = owner.runtime.lock().await;
                    let mut matching = runtime
                        .current_live_creature_census()
                        .map_err(debug)?
                        .into_iter()
                        .filter(|&actor| {
                            runtime.matches_live_creature_identity(actor, form.as_bytes())
                        });
                    let target = matching.next().ok_or("current boss form")?;
                    assert!(matching.next().is_none(), "one boss form per death");
                    target
                };
                let command = 100 + u64::try_from(index)?;
                kill(&owner, &admitted, target, form, command, index == 0).await?;
            }
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .current_live_creature_census()
                    .map_err(debug)?
                    .len(),
                monster_count - 1
            );
            {
                let map = owner.bundle_map().ok_or("bundle map")?;
                let closed = crate::map::floor::BundleDoors(&map.facts);
                let mut runtime = owner.runtime.lock().await;
                let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
                let proof = crate::map::floor::prepare_quest_callback_teleport(
                    &runtime,
                    &cells,
                    deps.actor,
                    session,
                    expected,
                    MovementLocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    },
                    false,
                    &closed,
                )
                .map_err(debug)?;
                runtime.commit_source_step(proof).map_err(debug)?;
            }
            owner
                .states
                .test_owner_time
                .store(lease_us.saturating_sub(1), Ordering::Relaxed);
            assert_eq!(
                use_target(&mut owner, &mut admitted, 3, &lever(1)).await?,
                UseDisposition::Committed,
                "final death releases the arena before timeout",
            );
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .current_live_creature_census()
                    .map_err(debug)?
                    .len(),
                monster_count
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn kill(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
    reflected: bool,
) -> TestResult {
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let lease = runtime
        .bound_attacker_lease(actor, admitted.game_session_id)
        .map_err(debug)?;
    let health = runtime.companion_snapshot(target).map_err(debug)?.health;
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    runtime
        .borrow_exact_actor_commit_at(now)
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            0,
            OwnerDamageCommand {
                target: creature.as_bytes(),
                occurrence: b"wrath-payback",
                binding: b"wrath-payback-death",
                damage: health,
            },
        )
        .map_err(debug)?;
    let lethal = crate::combat::CapturedRewardPrincipal {
        character: lease.character_id(),
        lease_generation: lease.generation(),
        session: admitted.game_session_id,
        actor,
    };
    if reflected {
        // A reflected hit leaves its kill to a later pass. The dead form still holds the arena.
        states
            .equipment_reflection_kills
            .push((target, lethal, observed.get()));
        drop(states);
        drop(runtime);
        owner.drain_quest_encounter_deadlines().await;
        runtime = owner.runtime.lock().await;
        states = owner.states.spell_states.lock().await;
        crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, observed.get());
        assert_eq!(
            owner.switch_encounter_lock(&runtime, actor, admitted.game_session_id),
            Some(SwitchLock::Event),
            "the arena was freed before the reflected kill was recorded",
        );
        states.equipment_reflection_kills.clear();
    }
    for _ in 0..2 {
        crate::gameplay_transport::kill_reward::record_creature_kill(
            &mut runtime,
            crate::gameplay_transport::kill_reward::KillSink {
                prey: Some(&states),
                activity: &[],
                queue: &queue,
                rewards: owner.reward_table(),
                charms: None,
            },
            target,
            lethal,
            now,
            Some(observed),
        );
    }
    Ok(())
}
