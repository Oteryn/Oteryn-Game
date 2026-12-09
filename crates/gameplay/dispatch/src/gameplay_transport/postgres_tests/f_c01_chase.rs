use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, ExactActorRef, GameSessionId,
    MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::attack::{self, AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, MessageType, decode_command_result,
    decode_wire_envelope, encode_client_command,
};
use oteryn_simulation_determinism::ExactI64;
use std::time::Duration;

fn on_scenario_stack(case: fn() -> TestResult) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C01 scenario thread panicked")?
        .map_err(Into::into)
}

#[test]
fn native_chase_closes_on_a_moving_target_before_committing_the_first_hit() -> TestResult {
    on_scenario_stack(|| chase(false))
}

#[test]
fn replay_after_committed_melee_and_reconnect_cannot_repeat_harm_or_use_old_generation()
-> TestResult {
    on_scenario_stack(|| chase(true))
}

fn chase(reconnect: bool) -> TestResult {
    static BOOTSTRAP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _gate = BOOTSTRAP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c01_chase", false, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let source = include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        );
        let (controller, pin) =
            production_generation_with_source(world, "content-1", Some(source))?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = pin.qualified_room().clone();
        let cp = ChannelContentPin::from_activation(
            world,
            1,
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        let mut deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
        deps.combat_room = Some(room);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.evidence = &recovery.evidence;
        let mut admitted = deps.admitted;
        let actor = deps.actor;
        let session = admitted.game_session_id;
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner.progression_binding(session).ok_or("progression")?;
        let formula = native.training_formula().ok_or("training formula")?;
        let build =
            convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
        let fence = current_fence(&owner, session).await?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                fence,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: build.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        h.root
            .commit_character_experience(
                &authority,
                &h.node,
                current_fence(&owner, session).await?,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount: ExactI64::new(98_800),
                    context: progression.context.clone(),
                    policy_revision: progression.policy_revision.clone(),
                    reward_revision: progression.reward_revision.clone(),
                    policy: progression.policy.clone(),
                },
            )
            .await
            .map_err(debug)?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            level: 20,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
            assert!(states.load_owned_build(&runtime, actor, session, &build));
            states
                .get_mut(&runtime, actor, session)
                .ok_or("attacker")?
                .enable_owned_training(&build, formula)
                .map_err(debug)?;
        }
        let victim = observer::initialize(&deps, &owner).await?;
        let victim_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        let mut defender = admitted;
        defender.game_session_id = victim_session;
        defender.runtime_actor = Some(victim);
        owner.admit_progression_session(&mut defender).await;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)")
            .bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
            VALUES(encode($1,'hex')::uuid,'policy-1',3,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'f-c01-chase')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;

        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        admitted.item_fence = item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17, 21])
                .ok_or("attack capability")?;
        let target = {
            let mut runtime = deps.runtime.lock().await;
            let before = runtime.read_actor_position(victim).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    before,
                    MovementLocalPosition {
                        x: 3,
                        y: 11,
                        floor: -7,
                    },
                )
                .map_err(debug)?;
            let row = runtime
                .visible_entities()
                .players
                .into_iter()
                .find(|row| row.actor == victim)
                .ok_or("victim visible")?;
            EntityRef {
                identity: victim.placement_identity(),
                generation: row.generation,
            }
        };
        await_pvp_login_window(&h.pool, session).await?;
        if reconnect {
            equip_protective_amulet(&h.pool, native).await?;
            assert_eq!(amulet_charges(&h.pool).await?, 2);
        }
        owner.states.command_ingress.admit(session);
        let first = admitted.continuity.next_command_id;
        let attack_bytes = attack::encode_attack_target_intent(Some(&target)).map_err(debug)?;
        let initial = health(&owner, victim, victim_session).await?;
        ComposedFreshAdmission::with_fixture_attack_turns(Box::pin(async {
            if reconnect {
                // The peer did not apply the attack acknowledgement. The resume
                // fixture advertises last_applied_server_sequence=0.
                let _unapplied_reply = wire(
                    &owner,
                    &mut admitted,
                    first,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    attack_bytes.clone(),
                )
                .await?;
            } else {
                command(
                    &owner,
                    &mut admitted,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    attack_bytes.clone(),
                )
                .await?;
            }
            if reconnect {
                // Keep the target adjacent so this replay case reaches the
                // committed swing independently of the chase case.
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
            } else {
                for x in [4, 5] {
                    let mut runtime = deps.runtime.lock().await;
                    let before = runtime.read_actor_position(victim).map_err(debug)?;
                    runtime
                        .borrow_movement_position()
                        .commit_cardinal(
                            before,
                            MovementLocalPosition {
                                x,
                                ..before.position()
                            },
                        )
                        .map_err(debug)?;
                }
                assert!(
                    owner.chase_step_now(actor, session).await.is_none(),
                    "Stand must not follow"
                );
                assert_eq!(
                    deps.runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?
                        .position()
                        .x,
                    2
                );
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                assert_eq!(health(&owner, victim, victim_session).await?, initial);
                assert_eq!(harm(&h.pool, session, first).await?, Vec::new());

                let modes = FightModes {
                    chase: ChaseMode::Chase,
                    secure: false,
                    ..FightModes::DEFAULT
                };
                let _clock = owner.freeze_owner_clock_for_test();
                command(
                    &owner,
                    &mut admitted,
                    attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
                    attack::encode_fight_modes_intent(&modes),
                )
                .await?;
                let combat = owner
                    .observe_actor_combat_state(actor, session)
                    .await
                    .ok_or("combat")?;
                assert_eq!((combat.target, combat.modes), (Some(target), modes));
                let clock = &owner.states.test_owner_time;
                for x in [3, 4] {
                    let mut completed = None;
                    // A new search waits for the next Channel owner window. Advance
                    // the simulation clock while the movement owner has no step.
                    for _ in 0..40 {
                        if let Some(step) = owner.chase_step_now(actor, session).await {
                            completed = Some(step);
                            break;
                        }
                        clock.fetch_add(
                            crate::combat_attack::CHASE_WINDOW_MICROS,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                    let (step, duration) = completed.ok_or_else(|| {
                        format!("no pursuit step to x={x} after two owner seconds")
                    })?;
                    let position = step.moved_to.ok_or("pursuit moved")?.actor_position;
                    assert_eq!((position.x, position.y, position.floor), (x, 11, 7));
                    let position = deps
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?
                        .position();
                    assert_eq!((position.x, position.y, position.floor), (x, 11, -7));
                    // Crystal 201189f8 src/creatures/creature.cpp:1497-1504 and
                    // creature.hpp:84-86. Speed 129 gives step speed 321. Ground
                    // speeds 150 and 160 give 467 and 498 ms, each rounded to 500 ms.
                    assert_eq!(duration, Some(Duration::from_millis(500)));
                    clock.fetch_add(500_000, std::sync::atomic::Ordering::Relaxed);
                    owner.refresh_attack_weapon(actor, session).await;
                    owner.drain_auto_attacks().await;
                    if x == 3 {
                        assert_eq!(health(&owner, victim, victim_session).await?, initial);
                        assert_eq!(harm(&h.pool, session, first).await?, Vec::new());
                    }
                }
            }
            let after = health(&owner, victim, victim_session).await?;
            assert!(after < initial);
            assert_eq!(
                harm(&h.pool, session, first).await?,
                vec![(0, i64::from(initial - after))]
            );
            if reconnect {
                let xp = experience(&h.pool).await?;
                assert_eq!(
                    amulet_charges(&h.pool).await?,
                    1,
                    "the original melee swing consumes one charge"
                );
                let committed = harm(&h.pool, session, first).await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(admitted, Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(7)?;
                let generation = admitted.continuity.connection_generation;
                let caps = admitted.continuity.selected_capabilities.as_slice();
                let resumed = resume_same_session(&owner, session, &token, 10, caps).await?;
                assert_eq!(resumed.runtime_actor, Some(actor));
                assert_eq!(resumed.continuity.connection_generation, generation + 1);
                assert_eq!(
                    resumed.continuity.next_command_id,
                    admitted.continuity.next_command_id
                );
                let replay =
                    exchange(&owner, resumed, generation + 1, first, &attack_bytes).await?;
                let (status, payload) = replay.1.ok_or("replayed attack acknowledgement")?;
                assert_eq!(status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    attack::decode_attack_intent_result(&payload).map_err(debug)?,
                    AttackIntentDisposition::Ok
                );
                let ConnectionEnd::AdmittedThenDisconnected(resumed) = replay.0 else {
                    return Err("replay did not leave the new transport usable".into());
                };
                let stale = exchange(
                    &owner,
                    resumed,
                    generation,
                    resumed.continuity.next_command_id,
                    &attack_bytes,
                )
                .await?;
                assert!(matches!(
                    stale.0,
                    ConnectionEnd::AdmittedThenClosed(
                        _,
                        FoundationProtocolError::StaleConnectionGeneration
                    )
                ));
                assert!(stale.1.is_none());
                owner.drain_auto_attacks().await;
                assert_eq!(health(&owner, victim, victim_session).await?, after);
                assert_eq!(harm(&h.pool, session, first).await?, committed);
                assert_eq!(experience(&h.pool).await?, xp);
                assert_eq!(
                    amulet_charges(&h.pool).await?,
                    1,
                    "duplicate attack cannot charge the victim again"
                );
            } else {
                command(
                    &owner,
                    &mut admitted,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    attack::encode_attack_target_intent(None).map_err(debug)?,
                )
                .await?;
            }
            assert_eq!(
                owner
                    .observe_actor_combat_state(actor, session)
                    .await
                    .ok_or("combat")?
                    .target,
                None
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        }))
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        let name = if reconnect {
            "replay_after_committed_melee_and_reconnect_cannot_repeat_harm_or_use_old_generation"
        } else {
            "native_chase_closes_on_a_moving_target_before_committing_the_first_hit"
        };
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult {
    let id = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, id, kind, payload).await?;
    assert_eq!(
        attack::decode_attack_intent_result(&reply).map_err(debug)?,
        AttackIntentDisposition::Ok
    );
    Ok(())
}

async fn harm(pool: &sqlx::PgPool, session: GameSessionId, id: u64) -> TestResult<Vec<(i64, i64)>> {
    Ok(sqlx::query_as("SELECT ordinal::bigint, damage::bigint FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric ORDER BY ordinal")
        .bind(session.as_bytes().as_slice()).bind(id.to_string()).fetch_all(pool).await?)
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("player state")?
        .vitals()
        .health)
}

async fn experience(pool: &sqlx::PgPool) -> TestResult<String> {
    Ok(sqlx::query_scalar("SELECT total_experience::text FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(pool).await?)
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    generation: u64,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(ConnectionEnd, Option<(CommandStatus, Vec<u8>)>)> {
    use super::quest_world_callbacks_fixtures::boxed_quest_connection;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let command = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    let driver = async {
        write_frame(&mut client, &command).await.map_err(debug)?;
        loop {
            let frame = read_frame(&mut client).await.map_err(debug)?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::ProtocolError => return Ok(None),
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    client.shutdown().await?;
                    return Ok(Some((result.status, result.payload.to_vec())));
                }
                _ => {}
            }
        }
    };
    let (end, response): (_, TestResult<_>) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(boxed_quest_connection(&mut server, admitted, owner), driver)
    })
    .await?;
    Ok((end, response?))
}

async fn await_pvp_login_window(pool: &sqlx::PgPool, session: GameSessionId) -> TestResult {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let expired: bool = sqlx::query_scalar(
                "SELECT r.authorization_decided_at<=floor(extract(epoch FROM clock_timestamp()))::bigint-10
                 FROM game_durability_fresh_admission_receipts r
                 JOIN game_durability_reconnect_sessions s ON COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key)=r.replay_key
                 WHERE s.game_session_id=encode($1,'hex')::uuid",
            )
            .bind(session.as_bytes().as_slice())
            .fetch_one(pool)
            .await?;
            if expired {
                return Ok::<(), sqlx::Error>(());
            }
        }
    }).await??;
    Ok(())
}

async fn equip_protective_amulet(
    pool: &sqlx::PgPool,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let ring = native
        .item_policy_for_source_id(3081)
        .ok_or("Stone Skin Amulet policy")?;
    let definition = &ring.record().production_definition;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
        .bind(id(180).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key)
        .bind(&definition.revision_ref).bind(id(181).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id)
         VALUES(encode($1,'hex')::uuid,7,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(101).as_slice()).bind(id(180).as_slice()).bind(id(42).as_slice()).bind(id(182).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,2,1)")
        .bind(id(180).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn amulet_charges(pool: &sqlx::PgPool) -> TestResult<i32> {
    Ok(sqlx::query_scalar(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(180).as_slice())
    .fetch_one(pool)
    .await?)
}
