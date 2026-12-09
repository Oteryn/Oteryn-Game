use super::fixture::{Harness, debug, id, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{Dependencies, TestResult};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::domain::soulpit::{EncounterPhase, SPAWN_DELAY_MICROS, WAVE_CHECK_DELAY_MICROS};
use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::view::MapFacts;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::animus_mastery::{
    COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY, encode_xp_page,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

#[test]
fn f_w08_four_instance_owned_waves_publish_mastery_to_the_survivor() -> TestResult {
    scenario(
        "f_w08_four_instance_owned_waves_publish_mastery_to_the_survivor",
        CompletionCase::Happy,
    )
}

#[test]
fn f_w08_lease_change_during_completion_refuses_and_rolls_back_mastery() -> TestResult {
    scenario(
        "f_w08_lease_change_during_completion_refuses_and_rolls_back_mastery",
        CompletionCase::LeaseChange,
    )
}

#[test]
fn f_w08_lost_completion_ack_and_owner_departure_preserve_one_reward() -> TestResult {
    scenario(
        "f_w08_lost_completion_ack_and_owner_departure_preserve_one_reward",
        CompletionCase::LostAck,
    )
}

#[derive(Clone, Copy, PartialEq)]
enum CompletionCase {
    Happy,
    LeaseChange,
    LostAck,
}

fn scenario(name: &'static str, case: CompletionCase) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let scene = SourceScene::new(
                PinnedActivitySourceRoom::Soulpit,
                MovementLocalPosition {
                    x: 32375,
                    y: 31158,
                    floor: 8,
                },
            )?;
            let active = scene.controller.active().ok_or("active Soulpit content")?;
            let native = active.native_gameplay().ok_or("native Soulpit content")?;
            let template = scene
                .controller
                .qualify_soulpit_activity_template(
                    &scene.room,
                    native
                        .training_formula()
                        .ok_or("training content")?
                        .content_revision(),
                )
                .map_err(debug)?;
            let h =
                Harness::create_with_admission_seed(admin, "w08_owner_completion", false, false)
                    .await?;
            let evidence = super::soulpit_shared_entry_fixtures::prepare_source(&h).await?;
            super::activity_runtime_fixtures::allocate_ready_instance(&h, 88).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice())
                .bind(scene.room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            let core = "oteryn:item.tibia.i47398";
            super::item_look_fixtures::seed_main_backpack(&h, &[(core, 2)]).await?;

            let deps = Dependencies::with_content_and_capacity(
                scene.pin.clone(),
                scene.room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                32,
            )?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, PinnedActivitySourceRoom::Soulpit)?;
            owner.movement_cells = scene.room.movement_cells().into();
            owner
                .activity_runtimes
                .register_soulpit_template(&template)
                .map_err(|_| "register Soulpit template")?;
            owner
                .states
                .boss_activity_handoff
                .install(std::sync::Arc::new(
                    crate::gameplay_transport::soulpit::SharedSoulpitOwner,
                ))
                .map_err(|_| "install Soulpit owner")?;
            native
                .install_companion_policies(&mut *owner.runtime.lock().await)
                .map_err(debug)?;
            let mut source = deps.admitted;
            let store =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
            source
                .controller
                .as_mut()
                .ok_or("source controller")?
                .transport = store
                .current_session_at(source.game_session_id)
                .await?
                .0
                .current_transport()
                .ok_or("current source transport")?;
            source.continuity.selected_capabilities =
                crate::gameplay_transport::connection::fresh_capability_selection(
                    &owner,
                    &[
                        4, 6, 7, 10, 11, 12, 15, 17, 18, 23, 30, 92, 117, 168, 370, 371, 385, 613,
                    ],
                )
                .await
                .ok_or("source selection")?;
            prepare_player(&h, &owner, &mut source, 50).await?;
            let peer = if case == CompletionCase::LeaseChange {
                None
            } else {
                Some(stage_second_player(&h, &owner, source).await?)
            };

            let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                scene.room.movement_cells().index()
            else {
                return Err("Soulpit source bundle".into());
            };
            let mut placement = index.map().overlay.base().digest().to_vec();
            placement.extend_from_slice(
                &oteryn_world_bundle::bundle::placement_key(-8, 32375, 31157, 3)
                    .ok_or("Soulpit obelisk placement")?
                    .to_be_bytes(),
            );
            let reference = native
                .item_index()
                .and_then(|i| i.definition_ref("Item", core, "definition-r1"))
                .ok_or("rat Soul Core")?;
            let intent = UseIntent {
                target: UseTarget::ItemByDefinition(reference),
                use_with: None,
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                })),
            };
            let handoff = id(199);
            let entered = crate::gameplay_transport::soulpit::SOULPIT_TEST_HANDOFF_ID
                .scope(
                    handoff,
                    owner.dispatch_soulpit_items(
                        deps.actor,
                        UseCommand {
                            game_session_id: source.game_session_id,
                            command_id: 1,
                            item_fence: source.item_fence,
                        },
                        &intent,
                        None,
                        None,
                    ),
                )
                .await
                .map_err(|_| "Soulpit obelisk USE")?
                .ok_or("Soulpit owner")?;
            assert_eq!(entered.disposition, UseDisposition::Committed);
            let switch = owner
                .activity_runtimes
                .pending_switch(source)
                .map_err(|_| "Soulpit entry barrier")?
                .ok_or("Soulpit entry barrier")?;
            let mut player = switch.destination;
            owner
                .activity_runtimes
                .finish_switch(source, player)
                .map_err(|_| "acknowledge entry")?;
            let fence = player.item_fence.ok_or("Instance fence")?;
            let instance = owner
                .activity_runtimes
                .get(fence.runtime_scope, fence.scope_ownership_generation.get())
                .ok_or("registered Soulpit Instance")?;
            let actor = player.runtime_actor.ok_or("Instance actor")?;

            let read = async || {
                h.root
                    .read_soulpit_encounter(
                        &authority,
                        &h.node,
                        handoff,
                        fence.runtime_scope,
                        fence.scope_ownership_generation,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or_else(|| -> Box<dyn std::error::Error> {
                        "durable Soulpit encounter".into()
                    })
            };
            let mut departed = if let Some(peer) = peer {
                assert_eq!(read().await?.encounter.snapshot().surviving_slots, [0, 1]);
                Some(leave_before_first_wave(&owner, &instance, peer).await?)
            } else {
                None
            };
            assert_eq!(read().await?.encounter.snapshot().surviving_slots, [0]);
            let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
            let mut attack_id = 100;
            for wave in 1..=4 {
                if wave == 2 && case == CompletionCase::LostAck {
                    let view = owner.runtime_view(&instance);
                    let superseded = player;
                    assert_eq!(
                        view.lose_control_for_cause(player, std::time::Duration::ZERO, None)
                            .await,
                        crate::gameplay_transport::connection::ControlLossResult::Recorded,
                    );
                    let token = super::house_transfer_fixtures::RecoverySource::token(6)?;
                    player = super::house_transfer_fixtures::resume_same_session(
                        &owner,
                        player.game_session_id,
                        &token,
                        142,
                        player.continuity.selected_capabilities.as_slice(),
                    )
                    .await?;
                    assert_eq!(player.runtime_actor, superseded.runtime_actor);
                    assert_eq!(player.game_session_id, superseded.game_session_id);
                    assert_eq!(
                        player.continuity.connection_generation,
                        superseded.continuity.connection_generation + 1,
                    );
                    assert!(
                        view.animus_mastery_query(
                            superseded,
                            oteryn_protocol_oteryn::animus_mastery::AnimusPage {
                                offset: 0,
                                limit: 50
                            },
                            true,
                        )
                        .await
                        .is_none()
                    );
                }
                let snapshot = read().await?.encounter.snapshot();
                assert_eq!(snapshot.wave, wave);
                assert_eq!(snapshot.phase, EncounterPhase::Preparing);
                let spawn_at = snapshot.wave_started_at_micros + SPAWN_DELAY_MICROS;
                clock.set(spawn_at);
                owner
                    .drive_one_soulpit(&instance, spawn_at, false)
                    .await
                    .map_err(debug)?;
                let spawned = read().await?.encounter.snapshot();
                assert_eq!(spawned.phase, EncounterPhase::Fighting);
                let mut runtime = instance.runtime.lock().await;
                let enemies = {
                    let kernel = runtime.borrow_soulpit_kernel().map_err(debug)?;
                    kernel
                        .carrier
                        .soulpit_actors(kernel.continuity, handoff)
                        .map_err(debug)?
                };
                assert!(!enemies.is_empty());
                assert_eq!(spawned.monsters_alive, enemies.len());
                for enemy in enemies {
                    assert_eq!(enemy.tag.wave, wave);
                    runtime
                        .borrow_exact_actor_commit_at(spawn_at / 1000)
                        .commit_swing_damage_for_bound_attacker(
                            enemy.actor,
                            actor,
                            CommandRef::new(
                                player.game_session_id,
                                CommandId::new(attack_id).map_err(debug)?,
                            ),
                            1,
                            crate::foundation::OwnerDamageCommand {
                                target: enemy.species.as_bytes(),
                                occurrence: &handoff,
                                binding: b"w08-instance-wave",
                                damage: enemy.health,
                            },
                        )
                        .map_err(debug)?;
                    attack_id += 1;
                }
                drop(runtime);
                if wave < 4 {
                    assert!(
                        h.root
                            .read_animus_masteries(&authority, fence.character_id)
                            .await
                            .map_err(debug)?
                            .is_empty()
                    );
                }
                let clear_at = snapshot.wave_started_at_micros + WAVE_CHECK_DELAY_MICROS;
                if wave == 4 && case == CompletionCase::LostAck {
                    // Settle the physical defeats first. The armed commit below
                    // is then the global clearance that credits Animus.
                    owner
                        .drive_one_soulpit(&instance, spawn_at, true)
                        .await
                        .map_err(debug)?;
                    let before = read().await?;
                    assert_eq!(before.encounter.snapshot().phase, EncounterPhase::Fighting);
                    assert_eq!(before.encounter.snapshot().monsters_alive, 0);
                    clock.set(clear_at);
                    let view = owner.runtime_view(&instance);
                    let survivor = view
                        .current_quest_fence(player.game_session_id)
                        .await
                        .map_err(|()| "survivor fence")?
                        .ok_or("current survivor")?;
                    let completion = SoulpitStepRequest {
                        handoff_id: handoff,
                        occurrence: id(197),
                        runtime_scope: fence.runtime_scope,
                        scope_ownership_generation: fence.scope_ownership_generation,
                        expected_revision: before.revision,
                        now_micros: clear_at,
                        action: SoulpitAction::Advance,
                        survivors: vec![survivor],
                    };
                    // Arm the durable owner's completion only. The instance driver also
                    // commits prerequisite reads, which would consume the generic fault.
                    let (outcome, committed) = crate::durability::with_stalled_commit_response(
                        h.root
                            .advance_soulpit(&authority, &h.node, completion.clone()),
                    )
                    .await;
                    assert!(committed, "completion must reach PostgreSQL COMMIT");
                    assert!(
                        outcome.is_err(),
                        "the original owner must lose the commit reply"
                    );
                    h.root.await_ready().await?;
                    assert_eq!(
                        read().await?.encounter.snapshot().phase,
                        EncounterPhase::Completed
                    );
                    let retained = completion_totals(&h).await?;
                    assert_eq!(retained, (1, 1, 1, 1));
                    let replay = h
                        .root
                        .advance_soulpit(&authority, &h.node, completion)
                        .await?;
                    assert!(replay.replayed);
                    assert_eq!(replay.encounter.snapshot().phase, EncounterPhase::Completed);
                    assert_eq!(completion_totals(&h).await?, retained);
                    let leaver = departed
                        .and_then(|connection| connection.item_fence)
                        .ok_or("non-survivor's current fence")?;
                    assert_eq!(
                        h.root
                            .read_animus_masteries(&authority, fence.character_id)
                            .await
                            .map_err(debug)?,
                        ["oteryn:creature.rat"],
                    );
                    assert!(
                        h.root
                            .read_animus_masteries(&authority, leaver.character_id)
                            .await
                            .map_err(debug)?
                            .is_empty()
                    );
                    drop(clock);
                    drop(instance);
                    drop(owner);

                    revoke_instance(&h, fence.runtime_scope).await?;
                    let mut restarted = deps.owner(&h, &authority);
                    restarted.evidence = &evidence.evidence;
                    install_scene(&mut restarted, &scene, PinnedActivitySourceRoom::Soulpit)?;
                    assert!(
                        restarted
                            .activity_runtimes
                            .activity_owners()
                            .map_err(|_| "fresh runtime directory")?
                            .is_empty()
                    );
                    restarted
                        .activity_lifecycle_pass()
                        .await
                        .map_err(|_| "reconcile departed Soulpit")?;
                    restarted
                        .activity_lifecycle_pass()
                        .await
                        .map_err(|_| "repeat departed reconciliation")?;
                    assert_eq!(completion_totals(&h).await?, retained);
                    assert_eq!(
                        store
                            .current_session_at(fence.game_session_id)
                            .await?
                            .0
                            .session_state(),
                        crate::foundation::GameSessionState::Terminal,
                    );
                    let token = super::house_transfer_fixtures::RecoverySource::token(7)?;
                    let resumed = super::house_transfer_fixtures::resume_same_session(
                        &restarted,
                        fence.game_session_id,
                        &token,
                        143,
                        player.continuity.selected_capabilities.as_slice(),
                    )
                    .await;
                    assert!(
                        resumed.is_err(),
                        "superseded Instance session must not reconnect"
                    );
                    assert!(
                        restarted
                            .animus_mastery_query(
                                player,
                                oteryn_protocol_oteryn::animus_mastery::AnimusPage {
                                    offset: 0,
                                    limit: 50
                                },
                                true,
                            )
                            .await
                            .is_none()
                    );
                    assert_eq!(completion_totals(&h).await?, retained);
                    drop(restarted);
                    drop(authority);
                    drop(seal);
                    return h.cleanup().await;
                }
                clock.set(clear_at);
                if wave == 4 && case == CompletionCase::LeaseChange {
                    install_lease_change(&h).await?;
                    let result = owner.drive_one_soulpit(&instance, clear_at, true).await;
                    let error = result.err().ok_or("a superseded lease committed mastery")?;
                    assert!(
                        matches!(
                        error,
                        crate::gameplay_transport::soulpit::runtime::SoulpitRuntimeError::Durable(
                            crate::durability::soulpit::SoulpitWriteError::AuthorityRejected
                        )
                    ),
                        "completion refused with {error:?}"
                    );
                    let changed: bool =
                        sqlx::query_scalar("SELECT is_called FROM w08_lease_changed")
                            .fetch_one(&h.pool)
                            .await?;
                    assert!(
                        changed,
                        "the completion INSERT must have reached the lease change"
                    );
                    assert_eq!(
                        read().await?.encounter.snapshot().phase,
                        EncounterPhase::Fighting
                    );
                    let totals: (i64, i64, i64) = sqlx::query_as(
                        "SELECT (SELECT count(*) FROM game_character_animus_masteries),
                            (SELECT count(*) FROM game_soulpit_survival_rewards),
                            (SELECT count(*) FROM game_soulpit_events WHERE terminal)",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(totals, (0, 0, 0));
                    let mut current = player;
                    assert_eq!(
                        query_xp(&owner.runtime_view(&instance), &mut current)
                            .await?
                            .0,
                        encode_xp_page(0, 0, &[]).ok_or("empty XP page")?,
                    );
                    drop(clock);
                    drop(instance);
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    return h.cleanup().await;
                }
                owner
                    .drive_one_soulpit(&instance, clear_at, true)
                    .await
                    .map_err(debug)?;
            }

            assert_eq!(completion_totals(&h).await?, (1, 1, 1, 1));
            let back = owner
                .activity_runtimes
                .pending_switch(player)
                .map_err(|_| "Soulpit return barrier")?
                .ok_or("Soulpit return barrier")?;
            let mut returned = back.destination;
            owner
                .activity_runtimes
                .finish_switch(player, returned)
                .map_err(|_| "acknowledge return")?;
            let (page, reply) = query_xp(&owner, &mut returned).await?;
            assert_eq!(
                page,
                encode_xp_page(200, 1, &["oteryn:creature.rat".to_owned()])
                    .ok_or("mastery page")?,
            );
            let leaver = departed.as_mut().ok_or("returned non-survivor")?;
            assert_eq!(
                query_xp(&owner, leaver).await?.0,
                encode_xp_page(0, 0, &[]).ok_or("empty non-survivor page")?,
            );
            let recipients: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(character_id) FROM game_character_animus_masteries",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(recipients, vec![fence.character_id.as_bytes().to_vec()]);
            let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(quantity, 1);

            if let Some(path) = std::env::var_os("W08_COMPLETION_RESPONSE_CAPTURE") {
                std::fs::write(path, reply)?;
            }
            drop(clock);
            drop(instance);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn install_lease_change(h: &Harness) -> TestResult {
    // The completion transaction already holds its admission locks. Inject the
    // lease change inside that transaction after the owner captured the survivor.
    // A sequence read proves the injection ran even when the transaction rolls back.
    sqlx::raw_sql(
        "CREATE SEQUENCE w08_lease_changed;
         CREATE FUNCTION w08_change_survivor_lease() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_catalog AS $$
         BEGIN
             IF NEW.terminal AND NEW.effect ? 'Completed' THEN
                 UPDATE game_durability_admission_character_guards
                 SET lease_generation = lease_generation + 1
                 WHERE character_id = (NEW.intent #>> '{survivors,0,character}')::uuid
                   AND holder_game_session_id = (NEW.intent #>> '{survivors,0,session}')::uuid;
                 IF NOT FOUND THEN
                     RAISE EXCEPTION 'w08 survivor lease change found no session';
                 END IF;
                 PERFORM nextval('w08_lease_changed');
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER w08_change_survivor_lease BEFORE INSERT ON game_soulpit_events
         FOR EACH ROW EXECUTE FUNCTION w08_change_survivor_lease();",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn completion_totals(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_soulpit_events WHERE effect ? 'Completed'),
            (SELECT count(*) FROM game_soulpit_survival_rewards),
            (SELECT count(*) FROM game_character_animus_masteries),
            (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)",
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}

async fn revoke_instance(h: &Harness, scope: crate::foundation::RuntimeScopeRefV1) -> TestResult {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, AssignmentState, ControlActor,
        OperationKey, RuntimeScopeAssignmentWriter,
    };
    let crate::foundation::RuntimeScopeRefV1::Instance {
        world_id,
        instance_id,
    } = scope
    else {
        return Err("Soulpit must be in an Instance".into());
    };
    sqlx::query("INSERT INTO game_control_activity_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,3)")
        .bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice()).execute(&h.pool).await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("current Instance assignment")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([196; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Revoke { scope, predecessor },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = outcome else {
        return Err(format!("Instance revoke: {outcome:?}").into());
    };
    assert_eq!(receipt.assignment.scope, scope);
    assert_eq!(receipt.assignment.state, AssignmentState::Revoked);
    Ok(())
}

async fn stage_second_player(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    source: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::gameplay_transport::connection::{
        AdmittedSession, ControllerBinding, SessionContinuity,
    };
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player_from_source_owned,
    };

    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let (current, operation) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        now,
        Some("platform-test"),
    )
    .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("second player fence")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(fence.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 32375,
                    y: 31159,
                    floor: 8,
                },
            )
            .map_err(debug)?;
        actor
    };
    let mut peer = AdmittedSession {
        game_session_id: fence.game_session_id,
        runtime_actor: Some(actor),
        item_fence: Some(fence),
        controller: Some(ControllerBinding {
            account_id: id(63),
            transport: current
                .current_transport()
                .ok_or("second player transport")?,
        }),
        continuity: SessionContinuity {
            connection_generation: fence.connection_generation.get(),
            selected_capabilities: source.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..source
    };
    super::srx3_activity_source_fixture::prepare_player_with_operation(
        h, owner, &mut peer, 50, "knight", &operation,
    )
    .await?;
    Ok(peer)
}

async fn leave_before_first_wave<'a>(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'a, '_, '_>,
    instance: &crate::gameplay_transport::activity_runtime::RegisteredRuntime<'a>,
    source: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    let into = owner
        .activity_runtimes
        .pending_switch(source)
        .map_err(|_| "peer Instance barrier")?
        .ok_or("peer Instance barrier")?;
    let peer = into.destination;
    owner
        .activity_runtimes
        .finish_switch(source, peer)
        .map_err(|_| "acknowledge peer entry")?;
    let mut view = owner.runtime_view(instance);
    view.clock_origin = view
        .clock_origin
        .checked_sub(std::time::Duration::from_millis(500))
        .ok_or("advance peer movement clock")?;
    let actor = peer.runtime_actor.ok_or("peer Instance actor")?;
    let (step, _) = view
        .paced_step(
            actor,
            peer.game_session_id,
            oteryn_protocol_oteryn::world_spatial::StepDirection::South,
        )
        .await;
    assert_eq!(
        step.disposition,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
    );
    let map = view.bundle_map().ok_or("Instance exit map")?;
    let tile = crate::map::view::compose_tile(
        &map.overlay,
        &map.facts,
        crate::domain::soulpit::ARENA_EXIT_POSITION,
    )
    .map_err(debug)?
    .ok_or("Soulpit exit tile")?;
    let exit = tile.entries.last().ok_or("Soulpit exit object")?;
    let crate::map::view::EntrySource::Base { placement_key, .. } = exit.source else {
        return Err("expected the pinned exit placement".into());
    };
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(placement_key),
    };
    let exit = view
        .use_soulpit_exit(
            actor,
            UseCommand {
                game_session_id: peer.game_session_id,
                command_id: peer.continuity.next_command_id,
                item_fence: peer.item_fence,
            },
            &target,
        )
        .await
        .ok_or("Soulpit exit route")?;
    assert_eq!(exit.disposition, UseDisposition::Committed);
    let back = owner
        .activity_runtimes
        .pending_switch(peer)
        .map_err(|_| "peer Channel barrier")?
        .ok_or("peer Channel barrier")?;
    owner
        .activity_runtimes
        .finish_switch(peer, back.destination)
        .map_err(|_| "acknowledge peer return")?;
    // Both participants return to the same tile. Move the leaver away so
    // the survivor's scripted return can place its Channel actor there.
    let leaver = back.destination;
    let fence = leaver.item_fence.ok_or("leaver Channel fence")?;
    let channel = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("leaver's registered Channel")?;
    let mut channel = owner.runtime_view(&channel);
    channel.clock_origin = channel
        .clock_origin
        .checked_sub(std::time::Duration::from_millis(500))
        .ok_or("advance return movement clock")?;
    let (step, _) = channel
        .paced_step(
            leaver.runtime_actor.ok_or("leaver Channel actor")?,
            leaver.game_session_id,
            oteryn_protocol_oteryn::world_spatial::StepDirection::East,
        )
        .await;
    assert_eq!(
        step.disposition,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
    );
    Ok(leaver)
}

async fn query_xp(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    let id = admitted.continuity.next_command_id;
    let mut capture = Vec::new();
    let (status, payload, _, _) = super::guild_wire_fixtures::exchange_capture(
        owner,
        admitted,
        id,
        COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
        |_| Ok(vec![0, 0, 0, 50]),
        false,
        &mut capture,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    let frame = capture
        .into_iter()
        .rev()
        .find(|frame| {
            oteryn_protocol_oteryn::decode_wire_envelope(frame).is_ok_and(|envelope| {
                envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult
            })
        })
        .ok_or("captured mastery command result")?;
    Ok((payload, frame))
}
