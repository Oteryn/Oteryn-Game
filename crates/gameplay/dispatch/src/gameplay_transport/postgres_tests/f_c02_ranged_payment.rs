//! Native ranged intent, swing payment and admission vitals.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::last_position::{AdmissionPosition, admitted_vitals};
use crate::spell::Vocation;
use oteryn_gameplay_combat_rules::resolution::swing_draw;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::GameplayDecisionRoot;

const OPEN_RAT: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};

#[test]
fn f_c02_wand_intent_pays_exact_mana_and_admission_reads_paid_vitals() -> TestResult {
    ranged_scenario(
        "f_c02_wand_intent_pays_exact_mana_and_admission_reads_paid_vitals",
        21348,
        Vocation::Sorcerer,
        Scenario::Paid,
    )
}

#[test]
fn f_c02_rod_intent_pays_exact_mana_and_admission_reads_paid_vitals() -> TestResult {
    ranged_scenario(
        "f_c02_rod_intent_pays_exact_mana_and_admission_reads_paid_vitals",
        21350,
        Vocation::Druid,
        Scenario::Paid,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Paid,
    IncompatibleBolt,
    StaleTarget,
    ChangedWeapon,
    OtherFloor,
    ProtectedTarget,
    SelfTarget,
    PacifiedAttacker,
    ReentryProtected,
    LostBowReply,
    BowHitAtSix,
    BowMissAtSix,
    BowAtSeven,
    ThrowBreaks,
    ThrowRetained,
}

#[test]
fn f_c02_bow_rejects_bolts_without_consuming_or_hitting() -> TestResult {
    ranged_scenario(
        "f_c02_bow_rejects_bolts_without_consuming_or_hitting",
        3350,
        Vocation::Paladin,
        Scenario::IncompatibleBolt,
    )
}

#[test]
fn f_c02_stale_target_generation_refuses_intent_without_paying_or_hitting() -> TestResult {
    ranged_scenario(
        "f_c02_stale_target_generation_refuses_intent_without_paying_or_hitting",
        21348,
        Vocation::Sorcerer,
        Scenario::StaleTarget,
    )
}

#[test]
fn f_c02_weapon_change_between_equipment_read_and_swing_refuses_payment() -> TestResult {
    ranged_scenario(
        "f_c02_weapon_change_between_equipment_read_and_swing_refuses_payment",
        21348,
        Vocation::Sorcerer,
        Scenario::ChangedWeapon,
    )
}

#[test]
fn f_c02_nearby_target_on_another_floor_is_held_without_a_shot() -> TestResult {
    ranged_scenario(
        "f_c02_nearby_target_on_another_floor_is_held_without_a_shot",
        21348,
        Vocation::Sorcerer,
        Scenario::OtherFloor,
    )
}

#[test]
fn f_c02_bow_reconnect_replays_lost_payment_without_a_second_arrow_or_hit() -> TestResult {
    ranged_scenario(
        "f_c02_bow_reconnect_replays_lost_payment_without_a_second_arrow_or_hit",
        3350,
        Vocation::Paladin,
        Scenario::LostBowReply,
    )
}

#[test]
fn f_c02_bow_pays_at_max_range_on_both_sides_of_accuracy_threshold() -> TestResult {
    for (name, scenario) in [
        ("f_c02_bow_last_hitting_roll", Scenario::BowHitAtSix),
        ("f_c02_bow_first_missing_roll", Scenario::BowMissAtSix),
    ] {
        ranged_scenario(name, 3350, Vocation::Paladin, scenario)?;
    }
    Ok(())
}

#[test]
fn f_c02_bow_one_cell_past_max_range_keeps_arrow_and_target() -> TestResult {
    ranged_scenario(
        "f_c02_bow_one_cell_past_max_range_keeps_arrow_and_target",
        3350,
        Vocation::Paladin,
        Scenario::BowAtSeven,
    )
}

#[test]
fn f_c02_throwing_star_breaks_at_ten_percent_boundary_and_retains_at_next_roll() -> TestResult {
    for (name, scenario) in [
        (
            "f_c02_throwing_star_breaks_at_roll_nine",
            Scenario::ThrowBreaks,
        ),
        (
            "f_c02_throwing_star_survives_at_roll_ten",
            Scenario::ThrowRetained,
        ),
    ] {
        ranged_scenario(name, 3287, Vocation::Paladin, scenario)?;
    }
    Ok(())
}

#[test]
fn f_c02_shared_targeting_refusals_never_charge_a_ranged_weapon() -> TestResult {
    for (name, scenario) in [
        (
            "f_c02_ranged_target_in_protection_zone",
            Scenario::ProtectedTarget,
        ),
        ("f_c02_ranged_target_is_attacker", Scenario::SelfTarget),
        (
            "f_c02_ranged_attacker_is_pacified",
            Scenario::PacifiedAttacker,
        ),
        (
            "f_c02_ranged_attacker_is_reentry_protected",
            Scenario::ReentryProtected,
        ),
    ] {
        ranged_scenario(name, 21348, Vocation::Sorcerer, scenario)?;
    }
    Ok(())
}

fn ranged_scenario(
    name: &'static str,
    weapon: u32,
    vocation: Vocation,
    scenario: Scenario,
) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_c02_caster", false, false).await?;
        use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
        let reconnect = scenario == Scenario::LostBowReply;
        let recovery = if reconnect {
            super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
            Some(RecoverySource::start(&harness).await?)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        // The production generation, activated for the fixture's World on the Thalom source
        // world (its tiles carry the protection-zone flags the swing reads).
        let world = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let active = controller.active().ok_or("activated generation")?;
        let native = active.native_gameplay().ok_or("native gameplay state")?;
        let room = pin.qualified_room().clone();
        // The Thalom entry start is a protection-zone cell, where no swing is legal: enter the
        // Channel on the open cell beside it instead (as the owner auto-attack tests do).
        let throwing = matches!(scenario, Scenario::ThrowBreaks | Scenario::ThrowRetained);
        let distance_vector = matches!(
            scenario,
            Scenario::BowHitAtSix | Scenario::BowMissAtSix | Scenario::BowAtSeven
        );
        // Crystal 201189f8 data/items/items.xml:9574–9579 gives Bow range 6.
        let (rat_cell, distance) = if distance_vector {
            (
                MovementLocalPosition { x: -2, ..OPEN_RAT },
                if scenario == Scenario::BowAtSeven {
                    7
                } else {
                    6
                },
            )
        } else {
            (OPEN_RAT, 3)
        };
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (rat_cell.x + distance, rat_cell.y, rat_cell.floor),
        );

        let mut dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        dependencies.combat_room = Some(dependencies.room.clone());
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.clock_origin = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(60))
            .ok_or("owner clock")?;
        let mut admitted = dependencies.admitted;
        let session = admitted.game_session_id;
        let actor = dependencies.actor;

        {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let bow = weapon == 3350;
            let ammo = if scenario == Scenario::IncompatibleBolt {
                3446
            } else {
                3447
            };
            for (instance, definition, quantity, slot) in [
                (
                    70,
                    weapon,
                    if throwing { 7 } else { 1 },
                    if bow || throwing { 6_i16 } else { 5 },
                ),
                (71, ammo, 7, 10),
            ] {
                if instance == 71 && !bow {
                    continue;
                }
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        instance,
                        &format!("oteryn:item.tibia.i{definition}"),
                        "definition-r1",
                        quantity,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                    .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(instance).as_slice())
                    .execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
            .bind(id(42).as_slice())
            .bind(id(43).as_slice())
            .bind(pin.activation_sequence().to_string())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&harness.pool)
            .await?;

        let (creature, mut target) = {
            let mut runtime = owner.runtime.lock().await;
            let key = "oteryn:creature.rat";
            let mut rat = native
                .policies()
                .policies()
                .iter()
                .find(|policy| policy.definition_key == key)
                .ok_or("rat policy")?
                .as_ref()
                .clone();
            rat.maximum_health = 1000;
            rat.armor = Some(0);
            rat.defense = Some(0);
            rat.damage_immunities.clear();
            rat.resistances.clear();
            rat.mitigation = None;
            let policies =
                crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                    native.source_digest(),
                    vec![rat],
                )
                .map_err(debug)?;
            runtime
                .install_companion_policies(policies)
                .map_err(debug)?;
            // A2: the admitted session's Character lease bound to its slot, as first entry does; the
            // swing's attributed damage commit reads it.
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        // The fresh session's current Character lease generation.
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let at = match scenario {
                Scenario::OtherFloor => MovementLocalPosition {
                    x: 1,
                    y: 10,
                    floor: -6,
                },
                Scenario::ProtectedTarget => MovementLocalPosition { y: 10, ..OPEN_RAT },
                _ => rat_cell,
            };
            let creature = runtime
                .admit_source_pinned_lab_creature(at, key, 1000)
                .map_err(debug)?;
            runtime
                .install_creature_policy(creature, key)
                .map_err(debug)?;
            let target = if scenario == Scenario::SelfTarget {
                let visible = runtime.visible_entities();
                let player = visible
                    .players
                    .iter()
                    .find(|row| row.actor == actor)
                    .ok_or("visible player")?;
                EntityRef {
                    identity: actor.placement_identity(),
                    generation: player.generation,
                }
            } else {
                let visible = runtime.visible_entities();
                let row = visible
                    .creatures
                    .iter()
                    .find(|row| row.actor == creature)
                    .ok_or("visible target")?;
                EntityRef {
                    identity: creature.placement_identity(),
                    generation: row.generation,
                }
            };
            if scenario == Scenario::PacifiedAttacker {
                owner
                    .states
                    .test_owner_time
                    .store(1, std::sync::atomic::Ordering::Relaxed);
                crate::gameplay_transport::attack::gate_tests::gate(
                    &mut runtime,
                    actor,
                    session,
                    "pacified",
                );
            }
            if scenario == Scenario::ReentryProtected {
                runtime
                    .record_control_loss(
                        actor,
                        session,
                        crate::foundation::ControlLossMark {
                            epoch: 1,
                            grace_deadline: i64::MAX,
                        },
                    )
                    .map_err(debug)?;
                runtime
                    .restore_control_after_committed_reentry(
                        actor,
                        session,
                        1,
                        owner.owner_now().get(),
                    )
                    .map_err(debug)?;
            }
            (creature, target)
        };
        let disposition = match scenario {
            Scenario::StaleTarget => {
                target.generation += 1;
                AttackIntentDisposition::TargetNotVisible
            }
            Scenario::ProtectedTarget => AttackIntentDisposition::ProtectionZone,
            Scenario::SelfTarget => AttackIntentDisposition::TargetNotACreature,
            Scenario::PacifiedAttacker => AttackIntentDisposition::Rejected,
            Scenario::ReentryProtected => AttackIntentDisposition::ReentryProtected,
            _ => AttackIntentDisposition::Ok,
        };

        {
            let runtime = owner.runtime.lock().await;
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation,
                            level: if distance_vector || throwing { 20 } else { 8 },
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .is_some()
            );
            let vocation_key = match vocation {
                Vocation::Druid => "druid",
                Vocation::Sorcerer => "sorcerer",
                _ => "paladin",
            };
            let build = crate::durability::character_build::DurableBuildState::new(
                vocation_key,
                (0, 0),
                [(80, 0); 7],
            )
            .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("training actor")?;
            state.load_owned_build(&build).map_err(debug)?;
            state
                .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
                .map_err(debug)?;
            // At full health and mana the checkpoint intentionally stores NULL vitals.
            let full = state.vitals();
            state.restore_saved_vitals(full.health - 1, full.mana);
        }

        let before = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .vitals()
        };
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
        if reconnect {
            admitted.item_fence = Some(fence.item_fence());
        }
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[6, 17],
            )
            .ok_or("attack capabilities")?;
        let payload = oteryn_protocol_oteryn::attack::encode_attack_target_intent(Some(&target))
            .map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 1,
                command_type: 11,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
        input.extend(frame);
        let (end, output) = if reconnect {
            let (ended, output) = detach_after_target_intent(&owner, admitted, &input).await?;
            admitted = ended;
            ("client EOF after target intent".to_owned(), output)
        } else {
            super::weather_wire_fixtures::fixture_access::serve_input(&owner, admitted, &input)
                .await?
        };
        let replies = command_results(&output)?;
        assert_eq!(replies.len(), 1, "{end}");
        let reply = &replies[0];
        assert_eq!(
            reply.status,
            if disposition == AttackIntentDisposition::Rejected {
                crate::foundation::CommandStatus::Rejected
            } else {
                crate::foundation::CommandStatus::Accepted
            },
            "{end}"
        );
        assert_eq!(
            oteryn_protocol_oteryn::attack::decode_attack_intent_result(reply.payload)
                .map_err(debug)?,
            disposition,
        );
        let root = GameplayDecisionRoot::from_bytes(native.source_digest());
        let draw = |command, tag: &[u8], key, min, max| {
            swing_draw(
                &root,
                actor.placement_identity(),
                (*session.as_bytes(), command),
                0,
                tag,
                key,
                min,
                max,
            )
        };
        let mut shot_command = 1;
        if distance_vector || throwing {
            // Tibia Wiki, https://tibia.fandom.com/wiki/Arrow, lists a flat 90%
            // hit chance. Crystal 201189f8 src/items/weapons/weapons.cpp:903–920
            // applies the launcher's bonus and the level adjustment (<20 only).
            // data/items/items.xml:8583–8593 and weapons.cpp:435–438 pin the
            // star's 10% break chance, including equality in the donor's 1–100 roll.
            shot_command = (2..100_000)
                .find(|&command| {
                    let hit = draw(command, b"hit-chance", "attack.hit-chance", 0, 99);
                    let breaks = draw(command, b"break", "attack.break", 0, 99);
                    let crit = draw(command, b"critical-hit", "attack.critical-hit", 1, 10_000);
                    crit.is_some_and(|roll| roll > 500)
                        && match scenario {
                            Scenario::BowHitAtSix | Scenario::BowAtSeven => hit == Some(89),
                            Scenario::BowMissAtSix => hit == Some(90),
                            Scenario::ThrowBreaks => hit == Some(0) && breaks == Some(9),
                            Scenario::ThrowRetained => hit == Some(0) && breaks == Some(10),
                            _ => false,
                        }
                })
                .ok_or("deterministic shot at donor boundary")?;
            assert_eq!(
                owner
                    .attack_target(actor, session, shot_command, Some(target))
                    .await,
                AttackIntentDisposition::Ok
            );
        }
        owner.refresh_attack_weapon(actor, session).await;
        if scenario == Scenario::ChangedWeapon {
            // Fixture-only custody switch after the swing owner cached the loadout.
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let character = id(41);
            let world = id(42);
            let old_wand = id(70);
            let pack = id(72);
            let new_rod = id(73);
            for (seed, definition) in [
                (72, "oteryn:item.tibia.i2854"),
                (73, "oteryn:item.tibia.i21350"),
            ] {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        definition,
                        "definition-r1",
                        1,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
            }
            let changed = sqlx::query(
                "DELETE FROM game_character_equipment_slots
                 WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(old_wand.as_slice())
            .execute(&mut *tx)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id)
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(character.as_slice()).bind(world.as_slice()).bind(new_rod.as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
                .bind(character.as_slice()).bind(pack.as_slice()).bind(world.as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($3,'hex')::uuid)")
                .bind(character.as_slice()).bind(pack.as_slice()).bind(old_wand.as_slice()).bind(world.as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        if reconnect {
            owner
                .park_committed_ranged_shot_for_test(actor, session)
                .await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
                    .await,
                crate::gameplay_transport::connection::ControlLossResult::Recorded,
            );
            let resumed = resume_same_session(
                &owner,
                session,
                &RecoverySource::token(7)?,
                10,
                admitted.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(
                resumed.continuity.connection_generation,
                admitted.continuity.connection_generation + 1
            );
            assert_eq!(resumed.runtime_actor, Some(actor));
            let (_, stale_output) =
                super::weather_wire_fixtures::fixture_access::serve_input(&owner, admitted, &input)
                    .await?;
            assert!(
                command_results(&stale_output)?.is_empty(),
                "old controller answered a command"
            );
            // Replay the old ordinal on the successor transport. Its target was
            // cleared by recovery; the original intent cannot arm a second shot.
            let replay = oteryn_protocol_oteryn::encode_client_command(
                resumed.continuity.connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: 1,
                    command_type: 11,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            let mut framed = u32::try_from(replay.len())?.to_be_bytes().to_vec();
            framed.extend(replay);
            let (end, replayed) =
                super::weather_wire_fixtures::fixture_access::serve_input(&owner, resumed, &framed)
                    .await?;
            let results = command_results(&replayed)?;
            assert_eq!(results.len(), 1, "{end}");
            assert_eq!(
                results[0].status,
                crate::foundation::CommandStatus::DuplicateReplay
            );
        }
        owner.drain_auto_attacks().await;
        let combat =
            owner
                .states
                .attack
                .lock()
                .await
                .combat_state(actor, session, owner.owner_now());
        assert_eq!(
            combat.target,
            if reconnect || disposition != AttackIntentDisposition::Ok {
                None
            } else {
                Some(target)
            },
        );
        if reconnect {
            assert!(
                !owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
            );
            assert!(!combat.in_fight, "reconciliation records no hit");
        }
        let after = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let target = runtime.companion_snapshot(creature).map_err(debug)?;
            // Crystal 201189f8 data/items/items.xml:42491–42522 pins both starter
            // items at range 3, mana 1, damage 4–8. weapons.cpp:1066–1068 rolls
            // inside the authored bounds. Use Oteryn's deterministic occurrence
            // sampler to pick the exact draw within those independently set bounds.
            // Bow and star raw damage bounds use TibiaTools fe745abf
            // damage-calc/damage.ts:13–26 at level 20, distance 80 and factor 1.2.
            let damage_bounds = match scenario {
                Scenario::Paid => Some((4, 8)),
                Scenario::BowHitAtSix => Some((58, 220)),
                Scenario::ThrowBreaks | Scenario::ThrowRetained => Some((68, 263)),
                _ => None,
            };
            let damage = if let Some((min, max)) = damage_bounds {
                draw(shot_command, b"damage-draw", "attack.damage", min, max)
                    .ok_or("damage draw")?
            } else {
                0
            };
            assert_eq!(target.health, target.maximum_health - damage);
            let state = states
                .get(&runtime, actor, session)
                .ok_or("caster after shot")?;
            let formula = native.training_formula().ok_or("training formula")?;
            let checkpoint = state
                .prepare_training_checkpoint(
                    owner.owner_now().get(),
                    formula,
                    crate::durability::character_build::BuildOccurrence::from_bytes(id(92))
                        .map_err(debug)?,
                    true,
                )
                .map_err(debug)?;
            if scenario == Scenario::Paid {
                let checkpoint = checkpoint.ok_or("paid mana training")?;
                assert_eq!(
                    checkpoint.request.after.magic(),
                    oteryn_gameplay_progression::mana_training::advance(
                        formula,
                        match vocation {
                            Vocation::Druid => "druid",
                            _ => "sorcerer",
                        },
                        0,
                        checkpoint.request.before.magic(),
                        1,
                    ),
                );
            } else if damage_bounds.is_some() {
                assert_eq!(
                    checkpoint
                        .ok_or("successful distance training")?
                        .request
                        .after
                        .skills()[4],
                    (80, 2),
                );
            } else {
                assert!(checkpoint.is_none(), "unpaid or unresolved attack trained");
            }
            state.vitals()
        };

        // The authored Scorcher and Chiller profiles both cost one mana per shot.
        let expected_mana = before.mana - u32::from(scenario == Scenario::Paid);
        assert_eq!((after.health, after.mana), (before.health, expected_mana));
        let payments: Vec<(i32, i32)> = sqlx::query_as(
            "SELECT (convert_from(cost,'UTF8')::jsonb->>'mana_before')::integer,
                    (convert_from(cost,'UTF8')::jsonb->>'mana_after')::integer
             FROM game_spell_item_receipts WHERE swing_ordinal IS NOT NULL",
        )
        .fetch_all(&harness.pool)
        .await?;
        if matches!(
            scenario,
            Scenario::LostBowReply
                | Scenario::ThrowBreaks
                | Scenario::BowHitAtSix
                | Scenario::BowMissAtSix
        ) {
            assert_eq!(
                payments,
                vec![(i32::try_from(before.mana)?, i32::try_from(expected_mana)?)]
            );
        } else {
            assert!(
                payments.is_empty(),
                "refused swing wrote payments: {payments:?}"
            );
        }
        if weapon == 3350 || throwing {
            let remaining: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(if throwing { 70 } else { 71 }).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            let spent = matches!(
                scenario,
                Scenario::LostBowReply
                    | Scenario::BowHitAtSix
                    | Scenario::BowMissAtSix
                    | Scenario::ThrowBreaks,
            );
            assert_eq!(remaining, 7 - i64::from(spent));
        }
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        let saved: (Option<i32>, Option<i32>) = sqlx::query_as(
            "SELECT health,mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            saved,
            (
                Some(i32::try_from(before.health)?),
                Some(i32::try_from(expected_mana)?)
            )
        );
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("reload fence")?;
        let reloaded = owner.read_admission_position(fence).await.map_err(debug)?;
        assert_eq!(
            admitted_vitals(&reloaded, world),
            Some((before.health, expected_mana))
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn detach_after_target_intent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    input: &[u8],
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("target connection did not reach EOF: {end:?}").into());
    };
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    assert_eq!(ended.continuity.next_command_id, 2);
    Ok((ended, output))
}

fn command_results(
    mut frames: &[u8],
) -> TestResult<Vec<oteryn_protocol_oteryn::CommandResultView<'_>>> {
    let mut results = Vec::new();
    while !frames.is_empty() {
        let length = usize::try_from(u32::from_be_bytes(
            frames.get(..4).ok_or("attack frame length")?.try_into()?,
        ))?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(
            frames.get(4..4 + length).ok_or("attack frame")?,
        )
        .map_err(debug)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            results.push(
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?,
            );
        }
        frames = &frames[4 + length..];
    }
    Ok(results)
}
