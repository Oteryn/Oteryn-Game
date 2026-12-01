//! Live lever, delayed link and fenced Pale Worm settlement.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, MovementLocalPosition,
    OwnerDamageCommand,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn q115_feaster_brother_worm_links_only_its_own_unwelcome_postgres() -> TestResult {
    room_scenario("unwelcome")
}

#[test]
fn q115_feaster_pale_worm_grants_one_poltergeist_outfit_postgres() -> TestResult {
    room_scenario("pale-worm")
}

fn room_scenario(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-feaster", move || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "q115_feaster", true, false).await?;
            prepare_current_session(&h).await?;
            let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                .into_iter()
                .find(|row| row.key == format!("oteryn:quest-callback/q115-feaster-{name}"))
                .ok_or("Feaster callback")?;
            let encounter = callback.effects.encounter.as_ref().ok_or("Feaster room")?;
            let trigger = callback.selector.position.ok_or("lever position")?;
            let start = encounter.players[0].from;
            let world = super::quest_world_callbacks_fixtures::world(&callback, trigger)?;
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
                        x: i32::from(start.x),
                        y: i32::from(start.y),
                        floor: -i16::from(start.floor),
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
                (
                    i32::from(start.x),
                    i32::from(start.y),
                    -i16::from(start.floor),
                ),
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
                        x: i32::from(start.x),
                        y: i32::from(start.y),
                        floor: -i16::from(start.floor),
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
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner
                    .states
                    .spell_states
                    .try_lock()
                    .map_err(|_| "fixture spell state is busy")?;
                assert!(
                    states
                        .initialize(
                            &runtime,
                            deps.actor,
                            admitted.game_session_id,
                            crate::spell::cast::CharacterCastFacts {
                                level: encounter.minimum_level,
                                ..crate::gameplay_transport::actor_spell::tests::FACTS
                            },
                            (0, 0),
                            owner.owner_now(),
                        )
                        .is_some()
                );
            }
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
            let terminal = encounter.monsters[0].creature.as_str();
            let boss = live_actor(&*owner.runtime.lock().await, terminal)?;
            if let Some(delay) = encounter.delayed_link_ms() {
                let trigger = encounter.monsters[1].creature.as_str();
                assert!(live_actor(&*owner.runtime.lock().await, trigger).is_err());
                {
                    let mut runtime = owner.runtime.lock().await;
                    let states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| "fixture spell state is busy")?;
                    let due = owner.owner_now().get() + u64::from(delay) * 1000;
                    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, due);
                }
                let brother = live_actor(&*owner.runtime.lock().await, trigger)?;
                // A matching species outside this attempt is unrelated to the kill.
                let linked_at = encounter.monsters[1].position;
                let unrelated = {
                    let mut runtime = owner.runtime.lock().await;
                    let health = runtime
                        .companion_policy(terminal)
                        .map_err(debug)?
                        .maximum_health;
                    runtime
                        .commit_quest_creature_spawn(&[(
                            terminal,
                            health,
                            MovementLocalPosition {
                                x: i32::from(linked_at.x) - 1,
                                y: i32::from(linked_at.y),
                                floor: -i16::from(linked_at.floor),
                            },
                        )])
                        .map_err(debug)?[0]
                };
                {
                    let mut runtime = owner.runtime.lock().await;
                    runtime
                        .borrow_exact_actor_commit()
                        .commit_damage_for_bound_attacker(
                            boss,
                            deps.actor,
                            CommandRef::new(
                                admitted.game_session_id,
                                CommandId::new(100).map_err(debug)?,
                            ),
                            0,
                            OwnerDamageCommand {
                                target: terminal.as_bytes(),
                                occurrence: b"feaster-boss-hit",
                                binding: b"feaster-boss-hit",
                                damage: 1,
                            },
                        )
                        .map_err(debug)?;
                }
                kill(&owner, &admitted, brother, trigger, 101).await?;
                let runtime = owner.runtime.lock().await;
                assert!(!runtime.contains_live_creature(boss));
                assert!(runtime.contains_live_creature(unrelated));
            } else {
                kill(&owner, &admitted, boss, terminal, 101).await?;
            }
            for _ in 0..2 {
                assert_eq!(
                    owner.drain_kill_rewards(admitted.game_session_id).await,
                    crate::gameplay_transport::kill_reward::DrainOutcome::Drained
                );
            }
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
            )
            .bind(format!("oteryn:quest-transition/native/feaster/{name}"))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(receipts, 1);
            let outfits: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1",
            )
            .bind("oteryn:item-grant.outfit.1270-1271.base")
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(outfits, i64::from(name == "pale-worm"));
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

fn live_actor(runtime: &ChannelRuntimeV1, creature: &str) -> TestResult<ExactActorRef> {
    runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .map(|(actor, _, _)| actor)
        .find(|actor| runtime.matches_live_creature_identity(*actor, creature.as_bytes()))
        .ok_or_else(|| format!("missing live {creature}").into())
}

async fn kill(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
) -> TestResult {
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let states = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| "fixture spell state is busy")?;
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
                occurrence: b"q115-feaster",
                binding: b"q115-feaster-room-death",
                damage: health,
            },
        )
        .map_err(debug)?;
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
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session: admitted.game_session_id,
                actor,
            },
            now,
            Some(observed),
        );
    }
    Ok(())
}
