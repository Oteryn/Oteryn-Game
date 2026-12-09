use super::cyclopedia_fixtures::support::exchange_frame;
use super::fixture::{Harness, debug, id, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{Dependencies, TestResult};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::domain::soulpit::{EncounterPhase, SPAWN_DELAY_MICROS, WAVE_CHECK_DELAY_MICROS};
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::connection::UseCommand;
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
        false,
    )
}

#[test]
fn f_w08_lease_change_during_completion_refuses_and_rolls_back_mastery() -> TestResult {
    scenario(
        "f_w08_lease_change_during_completion_refuses_and_rolls_back_mastery",
        true,
    )
}

fn scenario(name: &'static str, change_lease: bool) -> TestResult {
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
                    &[4, 6, 11, 15, 18, 117, 168, 613],
                )
                .await
                .ok_or("source selection")?;
            prepare_player(&h, &owner, &mut source, 50).await?;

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
            let player = switch.destination;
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
            let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
            let mut attack_id = 100;
            for wave in 1..=4 {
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
                clock.set(clear_at);
                if wave == 4 && change_lease {
                    install_lease_change(&h).await?;
                    let result = owner.drive_one_soulpit(&instance, clear_at, true).await;
                    let error = result.err().ok_or("a superseded lease committed mastery")?;
                    assert_eq!(
                        format!("{error:?}"),
                        "At(\"commit_soulpit_progress\", Durable(AuthorityRejected))"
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
                    let query_id = current.continuity.next_command_id;
                    let reply = super::cyclopedia_fixtures::support::exchange(
                        &owner.runtime_view(&instance),
                        &mut current,
                        query_id,
                        COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                        &[0, 0, 0, 50],
                    )
                    .await?;
                    assert_eq!(
                        reply,
                        (
                            oteryn_protocol_oteryn::CommandStatus::Accepted,
                            encode_xp_page(0, 0, &[]).ok_or("empty XP page")?,
                        )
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

            assert_eq!(
                read().await?.encounter.snapshot().phase,
                EncounterPhase::Completed
            );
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
            let query_id = returned.continuity.next_command_id;
            let frame = exchange_frame(
                &owner,
                &mut returned,
                query_id,
                COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                &[0, 0, 0, 50],
            )
            .await?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                result.status,
                oteryn_protocol_oteryn::CommandStatus::Accepted
            );
            assert_eq!(
                result.payload,
                encode_xp_page(200, 1, &["oteryn:creature.rat".to_owned()])
                    .ok_or("mastery page")?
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
                std::fs::write(path, frame)?;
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
                 UPDATE game_durability_reconnect_sessions
                 SET character_lease_generation = character_lease_generation + 1
                 WHERE game_session_id = (NEW.intent #>> '{survivors,0,session}')::uuid;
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
