//! RANGED-ATTACK-1: real admission, equipment owner, auto-attack and durable reload.
#![allow(clippy::expect_used, clippy::unwrap_used)]
use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::content::{ProjectV2RangedElement, ProjectV2RangedWeapon};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId, WorldId,
};
use crate::spell::Vocation;
use oteryn_gameplay_combat_rules::resolution::{
    equipped_offence::{CRITICAL_ROLL_MAX, CRITICAL_ROLL_MIN, EquippedOffence, FATAL_ROLL_MAX},
    swing_draw,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::Mutex;
#[path = "client_e2e/c02.rs"]
mod c02;

fn client_bow() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("client-e2e-c02", || {
        ranged_scenario(
            3350,
            4,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            true,
            false,
        )
    })
}

const OPEN_RAT: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};
const PASS: Duration = Duration::from_secs(3);
#[test]
fn ranged_attack_postgres_bow_kills_at_four_consumes_and_reloads() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-bow", || {
        scenario(3350, 4, true, 100, false, false)
    })
}
#[test]
fn ranged_attack_postgres_wand_pays_mana_and_deals_death() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-wand", || {
        scenario(25760, 3, false, 100, false, false)
    })
}
#[test]
fn ranged_attack_postgres_scorcher_with_novice_spellbook_deals_fire() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-starter", || {
        scenario(21348, 3, false, 100, false, false)
    })
}
#[test]
fn ranged_attack_postgres_chiller_with_novice_spellbook_deals_ice() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-chiller", || {
        scenario(21350, 3, false, 100, false, false)
    })
}
#[test]
fn ranged_attack_postgres_out_of_range_no_ammunition_and_no_mana_are_free() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-gates", || {
        scenario(3350, 7, true, 100, false, false)?;
        scenario(3350, 4, false, 100, false, false)?;
        scenario(25760, 3, false, 0, false, false)
    })
}
#[test]
fn ranged_attack_postgres_throwing_breaks_in_the_hand_by_source_chance() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-throwing", || {
        scenario(3287, 3, false, 100, false, false)
    })
}
#[test]
fn ranged_attack_postgres_projectile_wall_refuses_without_cost() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-wall", || {
        scenario(3350, 6, true, 100, true, false)
    })
}
#[test]
fn ranged_attack_postgres_reconcile_spends_once_without_late_damage_or_training() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-reconcile", || {
        scenario(3350, 4, true, 100, false, true)
    })
}
#[test]
fn quick_loot_quiver_extra_postgres_selects_compatible_and_consumes_exact_stack() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-quiver-extra", || {
        scenario_with_quiver(3350, 4, true, 100, false, false, Some(10))
    })
}
#[test]
fn quick_loot_quiver_shield_postgres_selects_compatible_and_consumes_exact_stack() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-quiver-shield", || {
        scenario_with_quiver(3350, 4, true, 100, false, false, Some(6))
    })
}
#[test]
fn quick_loot_quiver_empty_postgres_refuses_without_cost() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-quiver-empty", || {
        scenario_with_quiver(3350, 4, false, 100, false, false, Some(10))
    })
}
#[test]
fn ranged_attack_postgres_perfect_shot_marks_the_committed_bow_hit() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-perfect-shot", || {
        ranged_scenario(
            3350,
            4,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            false,
            true,
        )
    })
}
#[test]
fn quick_loot_quiver_postgres_uses_first_arrow_allowed_at_character_level() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-quiver-level", || {
        for at_required_level in [false, true] {
            ranged_scenario(
                3350,
                4,
                true,
                100,
                false,
                false,
                Some(10),
                (15793, false, Some(at_required_level)),
                false,
                false,
            )?;
        }
        Ok(())
    })
}

#[test]
fn quick_loot_quiver_replay_postgres_does_not_spend_twice() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-quiver-replay", || {
        scenario_with_quiver(3350, 4, true, 100, false, true, Some(10))
    })
}
fn scenario(
    weapon: u32,
    distance: i32,
    ammo: bool,
    mana: u32,
    blocked: bool,
    reconcile: bool,
) -> TestResult {
    scenario_with_quiver(weapon, distance, ammo, mana, blocked, reconcile, None)
}
#[allow(clippy::too_many_arguments)]
fn scenario_with_quiver(
    weapon: u32,
    distance: i32,
    ammo: bool,
    mana: u32,
    blocked: bool,
    reconcile: bool,
    quiver_slot: Option<i16>,
) -> TestResult {
    ranged_scenario(
        weapon,
        distance,
        ammo,
        mana,
        blocked,
        reconcile,
        quiver_slot,
        (3447, false, None),
        false,
        false,
    )
}

#[test]
fn scripted_arrow_postgres_poison_applies_delayed_condition() -> TestResult {
    scripted_arrow(3448, false)
}

#[test]
fn scripted_arrow_postgres_burst_hits_neighbour() -> TestResult {
    scripted_arrow(3449, false)
}

#[test]
fn scripted_arrow_postgres_diamond_hits_second_ring() -> TestResult {
    scripted_arrow(35901, false)
}

#[test]
fn scripted_arrow_postgres_black_skull_burst_spends_without_damage() -> TestResult {
    scripted_arrow(3449, true)
}

fn scripted_arrow(projectile: u32, black: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("scripted-arrow", move || {
        ranged_scenario(
            3350,
            3,
            true,
            100,
            false,
            false,
            None,
            (projectile, black, None),
            false,
            false,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn ranged_scenario(
    weapon: u32,
    distance: i32,
    ammo: bool,
    mana: u32,
    blocked: bool,
    reconcile: bool,
    quiver_slot: Option<i16>,
    (projectile, black, at_required_level): (u32, bool, Option<bool>),
    client_bow: bool,
    perfect_shot: bool,
) -> TestResult {
    ranged_scenario_with_due_shot(
        weapon,
        distance,
        ammo,
        mana,
        blocked,
        reconcile,
        quiver_slot,
        (projectile, black, at_required_level),
        client_bow,
        perfect_shot,
        None,
    )
}

#[test]
fn due_ranged_shot_leaves_positions_available_during_session_read() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-shot-contention", || {
        ranged_scenario_with_due_shot(
            3350,
            1,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            false,
            false,
            Some(DueShot::WaitForShotRead),
        )
    })
}

#[derive(Clone, Copy)]
enum DueShot {
    ClearTarget,
    SoulWindow,
    WaitForOwner,
    WaitForShotRead,
    WaitForPayment,
    DieDuringPayment,
    CancelPayment,
}

/// One paid bow shot at the adjacent rat.
fn paid_shot(name: &'static str, shot: DueShot) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        ranged_scenario_with_due_shot(
            3350,
            1,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            false,
            false,
            Some(shot),
        )
    })
}

#[test]
fn due_ranged_shot_holds_no_owner_while_its_ammunition_is_paid() -> TestResult {
    paid_shot("ranged-payment-guards", DueShot::WaitForPayment)
}

#[test]
fn due_ranged_shot_spends_its_arrow_when_the_target_dies_during_the_payment() -> TestResult {
    paid_shot("ranged-payment-death", DueShot::DieDuringPayment)
}

#[test]
fn due_ranged_shot_cancelled_in_its_payment_settles_once_and_frees_the_shooter() -> TestResult {
    paid_shot("ranged-payment-cancel", DueShot::CancelPayment)
}

#[test]
fn due_ranged_shot_lands_after_target_clear_and_stance_change() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-paid-shot", || {
        ranged_scenario_with_due_shot(
            3350,
            1,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            false,
            false,
            Some(DueShot::ClearTarget),
        )
    })
}

#[test]
fn due_ranged_shot_preserves_live_soul_window_for_bow_and_wand() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-soul-window", || {
        for (weapon, ammo) in [(3350, true), (25760, false)] {
            ranged_scenario_with_due_shot(
                weapon,
                3,
                ammo,
                100,
                false,
                false,
                None,
                (3447, false, None),
                false,
                false,
                Some(DueShot::SoulWindow),
            )?;
        }
        Ok(())
    })
}

#[test]
fn due_ranged_shot_leaves_positions_available_while_waiting_for_spell_state() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-owner-wait", || {
        ranged_scenario_with_due_shot(
            3350,
            1,
            true,
            100,
            false,
            false,
            None,
            (3447, false, None),
            false,
            false,
            Some(DueShot::WaitForOwner),
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn ranged_scenario_with_due_shot(
    weapon: u32,
    distance: i32,
    ammo: bool,
    mana: u32,
    blocked: bool,
    reconcile: bool,
    quiver_slot: Option<i16>,
    (projectile, black, at_required_level): (u32, bool, Option<bool>),
    client_bow: bool,
    perfect_shot: bool,
    shot: Option<DueShot>,
) -> TestResult {
    let scripted = matches!(projectile, 3448 | 3449 | 35901);
    let area = matches!(projectile, 3449 | 35901) && !black;
    let starter_element = match weapon {
        21348 => Some(("fire", ProjectV2RangedElement::Fire)),
        21350 => Some(("ice", ProjectV2RangedElement::Ice)),
        _ => None,
    };
    let starter = starter_element.is_some();
    let (cast_vocation, vocation) = match weapon {
        21348 => (Vocation::Sorcerer, "sorcerer"),
        21350 => (Vocation::Druid, "druid"),
        _ => (Vocation::Paladin, "paladin"),
    };
    let initial_ammo = if quiver_slot.is_some() && reconcile {
        1
    } else {
        100
    };
    // restore_saved_vitals clamps to the owned maximum; all payment assertions start there.
    let mana = mana.min(crate::gameplay_transport::actor_spell::tests::FACTS.max_mana);
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "ranged_attack", false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        // The production generation, activated for the fixture's World on the Thalom source
        // world (its tiles carry the protection-zone flags the swing reads).
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let channel = ChannelId::decode(&id(43)).map_err(debug)?;
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let active = controller.active().expect("activated generation");
        let native = active.native_gameplay().expect("native gameplay state");
        let level = if let Some(at_required_level) = at_required_level {
            use crate::content::ReferenceItemField::Known;
            let ammo_policy = native
                .item_policy_for_source_id(projectile)
                .ok_or("quiver arrow policy")?;
            let Known(requirements) = &ammo_policy.record().semantics.use_requirements else {
                return Err("quiver arrow requirements".into());
            };
            let Known(required) = requirements.min_level else {
                return Err("quiver arrow level requirement".into());
            };
            u32::from(
                required
                    .checked_sub(u16::from(!at_required_level))
                    .ok_or("positive arrow level")?,
            )
        } else if scripted {
            150
        } else {
            crate::gameplay_transport::actor_spell::tests::FACTS.level
        };
        let room = pin.qualified_room().clone();
        // The Thalom entry start is a protection-zone cell, where no swing is legal: enter the
        // Channel on the open cell beside it instead (as the owner auto-attack tests do).
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            if blocked {
                (7, 13, -7)
            } else if matches!(projectile, 3449 | 35901) {
                // At melee distance even a missed area arrow lands on the aimed cell.
                // Keep the splash fixture independent of the content pin's scatter draw.
                (OPEN_RAT.x, OPEN_RAT.y + 1, OPEN_RAT.floor)
            } else {
                (OPEN_RAT.x + distance, OPEN_RAT.y, OPEN_RAT.floor)
            },
        );

        // Test-only custody provisioning. Every tested count change uses the real owner.
        {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            if let Some(slot) = quiver_slot {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        72,
                        "oteryn:item.tibia.i35562",
                        "definition-r1",
                        1,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(72).as_slice()).execute(&mut *tx).await?;
                if ammo {
                    sqlx::raw_sql(sqlx::AssertSqlSafe(
                        crate::durability::item_fee_burn::test_support::item(
                            73,
                            "oteryn:item.tibia.i3446",
                            "definition-r1",
                            100,
                        ),
                    ))
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,encode($1,'hex')::uuid)").bind(id(73).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
                }
            }
            for (seed, item, count, slot) in [
                (
                    70,
                    weapon,
                    if weapon == 3287 { 100 } else { 1 },
                    if quiver_slot.is_some() || starter {
                        5
                    } else {
                        6
                    },
                ),
                (71, projectile, initial_ammo, 10),
                (74, 21400, 1, 6),
            ] {
                if (slot == 10 && !ammo) || (item == 21400 && !starter) {
                    continue;
                }
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        &format!("oteryn:item.tibia.i{item}"),
                        "definition-r1",
                        count,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                if quiver_slot.is_some() && slot == 10 {
                    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)").bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
                    continue;
                }
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
                    .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot as i16).bind(id(seed).as_slice()).execute(&mut *tx).await?;
            }
            if quiver_slot == Some(10) && ammo {
                for (seed, key, count) in [
                    (75, "oteryn:item.tibia.i35562", 1),
                    (76, "oteryn:item.tibia.i3447", 100),
                ] {
                    sqlx::raw_sql(sqlx::AssertSqlSafe(
                        crate::durability::item_fee_burn::test_support::item(
                            seed,
                            key,
                            "definition-r1",
                            count,
                        ),
                    ))
                    .execute(&mut *tx)
                    .await?;
                }
                sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)").bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)").bind(id(76).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        // ATTACK-2: the swing weapon is read from the equipment owner, which checks the
        // Channel's durably active Content against the pin (the activation `serve` records) and
        // needs its empty seed (as fresh admission leaves it; no item worn, so fists).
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

        if projectile == 3449 {
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
                .bind(id(42).as_slice()).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'burst-arrow-fixture')")
                .bind(id(42).as_slice()).execute(&harness.pool).await?;
        }
        if black {
            sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 hour')")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&harness.pool).await?;
        }
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            if scripted { 3 } else { 2 },
            channel_pin.clone(),
        )
        .map_err(debug)?;
        if scripted || starter || matches!(weapon, 25760 | 3287) {
            let mut rat = native
                .policies()
                .policies()
                .iter()
                .find(|p| p.definition_key == "oteryn:creature.rat")
                .ok_or("rat policy")?
                .as_ref()
                .clone();
            if scripted {
                rat.maximum_health = 1000;
            } else {
                rat.damage_immunities.push("physical".into());
            }
            if area {
                rat.armor = Some(0);
                rat.defense = Some(0);
            }
            if let Some((element, _)) = starter_element {
                // The kill must come from the starter's own element.
                rat.damage_immunities.extend(
                    ["death", "earth", "energy", "fire", "ice"]
                        .into_iter()
                        .filter(|candidate| *candidate != element)
                        .map(str::to_owned),
                );
            }
            let policies =
                crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                    native.source_digest(),
                    vec![rat],
                )
                .map_err(debug)?;
            runtime
                .install_companion_policies(policies)
                .map_err(debug)?;
        } else {
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
        }
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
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
        let (rat, splash) = if scripted {
            let mut spawn = |position| -> Result<_, Box<dyn std::error::Error>> {
                let key = "oteryn:creature.rat";
                let rat = runtime
                    .admit_source_pinned_lab_creature(position, key, 1000)
                    .map_err(debug)?;
                runtime.install_creature_policy(rat, key).map_err(debug)?;
                Ok(rat)
            };
            let primary = spawn(OPEN_RAT)?;
            let other = spawn(MovementLocalPosition {
                x: OPEN_RAT.x + if projectile == 35901 { 2 } else { 1 },
                ..OPEN_RAT
            })?;
            (
                EntityRef {
                    identity: primary.placement_identity(),
                    generation: runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .find(|row| row.actor == primary)
                        .ok_or("primary visible")?
                        .generation,
                },
                Some((primary, other)),
            )
        } else {
            runtime
                .realize_native_qualification_spawn(channel_pin, "oteryn:creature.rat", OPEN_RAT)
                .map_err(debug)?;
            let creature = runtime
                .visible_entities()
                .creatures
                .first()
                .copied()
                .expect("the rat is visible");
            (
                EntityRef {
                    identity: creature.actor.placement_identity(),
                    generation: creature.generation,
                },
                None,
            )
        };

        let door_content =
            crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
                .map_err(debug)?;
        let fence = super::fixture::fence(1)?;
        let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
            fence.runtime_scope,
            fence.scope_ownership_generation,
            door_content,
        );
        let door = crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .map_err(debug)?;
        let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
            "platform-test".into(),
            ("127.0.0.1".into(), 1),
            "source.test".into(),
            "source.test".into(),
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec(),
            )],
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec(),
            )],
            rustls::pki_types::PrivateKeyDer::try_from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der")
                    .to_vec(),
            )?,
        )
        .map_err(debug)?;
        let evidence =
            crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
        let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
        let achievements =
            crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
        let charms =
            crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
        let runtime = Mutex::new(runtime);
        let door = Mutex::new(door);
        let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
            root: &harness.root,
            character: &authority,
            holder: &harness.node,
            evidence: &evidence,
            world_id: world,
            channel_id: channel,
            // Gameplay-only fixture: it never admits through this owner, so the ADMIT0 binding
            // declares nothing and only has to be a valid Channel boot binding.
            required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                crate::foundation::RuntimeScopeRefV1::channel(world, channel),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .expect("an empty declared set binds"),
            runtime: &runtime,
            door: &door,
            spells: &spells,
            achievements: &achievements,
            imported_charms: &charms,
            room: &room,
        }.build();
        owner.active_generation = Some(active);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        // In the past, so the owner clock already stands well after the swing clock's origin.
        owner.clock_origin = std::time::Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a monotonic clock older than a minute");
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
                            vocation: cast_vocation,
                            level,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .is_some()
            );
        }

        let mut command = 1;
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
            state.restore_saved_vitals(1000, mana);
            let build = crate::durability::character_build::DurableBuildState::new(
                vocation,
                (0, 0),
                [(80, 0); 7],
            )
            .map_err(debug)?;
            state
                .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
                .map_err(debug)?;
            if area {
                let offence = EquippedOffence {
                    weapon_tier: 10,
                    ..EquippedOffence::default()
                };
                let (_, neighbour) = splash.ok_or("area targets")?;
                let digest = runtime.content_pin().server_artifact_digest();
                let root = GameplayDecisionRoot::from_bytes(digest);
                let neighbour_root = GameplayDecisionRoot::from_bytes(
                    Sha256::new()
                        .chain_update(digest)
                        .chain_update(neighbour.placement_identity())
                        .finalize()
                        .into(),
                );
                // Pick a direct hit that crits and is fatal, with a nonfatal draw
                // under the neighbour's mitigation root.
                command = (1..=2_000_000)
                    .find(|&command| {
                        let actor = actor.placement_identity();
                        let lineage = (*session.as_bytes(), command);
                        let draw = |root, tag: &[u8], key: &str, min, max| {
                            swing_draw(root, actor, lineage, 0, tag, key, min, max)
                        };
                        let fatal = |root| {
                            draw(root, b"fatal-hit", "attack.fatal-hit", 0, FATAL_ROLL_MAX)
                                .and_then(|roll| u64::try_from(roll).ok())
                                .map(|roll| offence.fatal(100, roll))
                        };
                        draw(&root, b"hit-chance", "attack.hit-chance", 0, 99) == Some(0)
                            && draw(
                                &root,
                                b"critical-hit",
                                "attack.critical-hit",
                                CRITICAL_ROLL_MIN as i64,
                                CRITICAL_ROLL_MAX as i64,
                            )
                            .is_some_and(|roll| roll <= i64::from(offence.player_critical().0))
                            && fatal(&root) == Some(160)
                            && fatal(&neighbour_root) == Some(100)
                    })
                    .ok_or("shared critical and fatal blast command")?;
                state.install_equipped_offence(offence);
            }
        }
        if quiver_slot.is_some() || starter || client_bow {
            use crate::gameplay_transport::connection::{
                AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
                SessionContinuity,
            };
            let mut admitted = AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: Some(ControllerBinding {
                    transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                        .map_err(debug)?,
                    account_id: id(40),
                }),
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            };
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[6, 17],
                )
                .ok_or("attack capabilities")?;
            if client_bow {
                c02::exercise(&harness, &owner, admitted, rat, initial_ammo).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            let payload = oteryn_protocol_oteryn::attack::encode_attack_target_intent(Some(&rat))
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
            let (end, output) =
                super::weather_wire_fixtures::fixture_access::serve_input(&owner, admitted, &input)
                    .await?;
            let mut cursor = output.as_slice();
            let mut accepted = false;
            while !cursor.is_empty() {
                let length = u32::from_be_bytes(cursor.get(..4).ok_or("attack length")?.try_into()?)
                    as usize;
                let envelope = oteryn_protocol_oteryn::decode_wire_envelope(
                    cursor.get(4..4 + length).ok_or("attack frame")?,
                )
                .map_err(debug)?;
                cursor = &cursor[4 + length..];
                if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
                    let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        .map_err(debug)?;
                    assert_eq!(
                        reply.status,
                        crate::foundation::CommandStatus::Accepted,
                        "{end}"
                    );
                    assert_eq!(
                        oteryn_protocol_oteryn::attack::decode_attack_intent_result(reply.payload)
                            .map_err(debug)?,
                        AttackIntentDisposition::Ok
                    );
                    accepted = true;
                }
            }
            assert!(accepted, "attack travelled through serve_admitted: {end}");
        } else {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    owner.owner_now(),
                    Some(rat),
                    command
                ),
                AttackIntentDisposition::Ok
            );
        }
        if quiver_slot.is_some() {
            use crate::durability::item_loop_move::ItemLoopContent;
            let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
            let equipment =
                crate::gameplay_transport::equipment_move::read_current_equipment(&owner, session)
                    .await
                    .ok_or("quiver equipment read")?;
            assert!(
                equipment
                    .items
                    .iter()
                    .any(|i| weights.is_quiver(&i.definition)),
                "active quiver policy"
            );
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(session)
            .await?
            .0;
            let current =
                crate::gameplay_transport::item_fence_of(current).ok_or("quiver fence")?;
            let entries = harness
                .root
                .read_quiver_ammunition(&authority, &harness.node, &current, equipment, &weights)
                .await
                .map_err(|e| format!("quiver entries {e:?}"))?;
            assert_eq!(
                entries.len(),
                if ammo {
                    if quiver_slot == Some(10) { 3 } else { 2 }
                } else {
                    0
                },
                "direct quiver entries"
            );
        }
        if let Some(shot) = shot {
            use crate::gameplay_transport::attack::CLEAR_RANGED_TARGET_AFTER_PAYMENT;
            use crate::spell::soul_window::SoulWindowChange;
            let (target, initial_health) = {
                let runtime = runtime.lock().await;
                let target = runtime
                    .visible_entities()
                    .creatures
                    .first()
                    .ok_or("target creature")?
                    .actor;
                let health = runtime.companion_snapshot(target).map_err(debug)?.health;
                (target, health)
            };
            let now = owner.owner_now();
            owner.refresh_attack_weapon_at(actor, session, now).await;
            match shot {
                DueShot::ClearTarget => {
                    CLEAR_RANGED_TARGET_AFTER_PAYMENT
                        .scope(session, owner.drain_auto_attacks_at(now))
                        .await;
                    let state = owner
                        .observe_actor_combat_state(actor, session)
                        .await
                        .ok_or("attacker")?;
                    assert_eq!(state.target, None);
                    assert_eq!(
                        state.modes.fight_mode,
                        oteryn_protocol_oteryn::attack::FightMode::Defensive
                    );
                    let health = runtime
                        .lock()
                        .await
                        .companion_snapshot_including_dead(target)
                        .map_err(debug)?
                        .health;
                    assert!(health < initial_health, "the paid shot must still land");
                }
                DueShot::WaitForOwner => {
                    let held = owner.states.spell_states.lock().await;
                    let mut owners = std::pin::pin!(owner.lock_attack_owners());
                    tokio::select! {
                        biased;
                        _ = &mut owners => return Err("spell-state lock must block the swing".into()),
                        _ = tokio::task::yield_now() => {}
                    }
                    assert!(
                        runtime.try_lock().is_ok(),
                        "the position owner remains available"
                    );
                    drop(held);
                    drop(owners.await);
                    owner.drain_auto_attacks_at(now).await;
                    let health = runtime
                        .lock()
                        .await
                        .companion_snapshot_including_dead(target)
                        .map_err(debug)?
                        .health;
                    assert!(health < initial_health);
                }
                DueShot::WaitForShotRead => {
                    let (entered, reading) = tokio::sync::oneshot::channel();
                    let (resume, paused) = tokio::sync::oneshot::channel();
                    crate::gameplay_transport::attack::ranged::pause_shot_read_for(
                        session, entered, paused,
                    );
                    let shot = owner.drain_auto_attacks_at(now);
                    let observe = async {
                        reading.await?;
                        assert!(
                            runtime.try_lock().is_ok(),
                            "the projectile read holds the Channel"
                        );
                        // A hit of a monster trains during the read, without a new revision and at a
                        // newer time than the shot took.
                        {
                            let runtime = runtime.lock().await;
                            let mut states = owner.states.spell_states.lock().await;
                            states
                                .get_mut(&runtime, actor, session)
                                .ok_or("shooter")?
                                .train_skill(
                                    oteryn_gameplay_progression::hit_training::SkillFamily::Shielding,
                                    now.get() + 1,
                                    native.training_formula().ok_or("training formula")?,
                                    |_| 1,
                                )
                                .map_err(debug)?;
                        }
                        resume.send(()).map_err(|()| "shot read cancelled")?;
                        Ok::<(), Box<dyn std::error::Error>>(())
                    };
                    let (_, observed) = tokio::time::timeout(Duration::from_secs(5), async {
                        tokio::join!(shot, observe)
                    })
                    .await?;
                    observed?;
                    let runtime = runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    let checkpoint = states
                        .get(&runtime, actor, session)
                        .ok_or("shooter")?
                        .prepare_training_checkpoint(
                            now.get() + 1,
                            native.training_formula().ok_or("training formula")?,
                            crate::durability::character_build::BuildOccurrence::from_bytes(id(94))
                                .map_err(debug)?,
                            true,
                        )
                        .map_err(debug)?
                        .ok_or("the shot took the shielding try back")?;
                    assert_eq!(
                        checkpoint.request.after.skills()[5].1,
                        1,
                        "the shot keeps what was trained while it was read"
                    );
                }
                DueShot::WaitForPayment | DueShot::DieDuringPayment => {
                    let dies = matches!(shot, DueShot::DieDuringPayment);
                    let (entered, paying) = tokio::sync::oneshot::channel();
                    let (resume, paused) = tokio::sync::oneshot::channel();
                    crate::gameplay_transport::attack::ranged::pause_shot_payment_for(
                        session, entered, paused,
                    );
                    let shot = owner.drain_auto_attacks_at(now);
                    let observe = async {
                        paying.await?;
                        {
                            let mut runtime = runtime
                                .try_lock()
                                .map_err(|_| "the payment holds the Channel")?;
                            assert!(
                                owner.states.spell_states.try_lock().is_ok(),
                                "the payment holds the spell states"
                            );
                            assert!(door.try_lock().is_ok(), "the payment holds the objects");
                            let attack = owner
                                .states
                                .attack
                                .try_lock()
                                .map_err(|_| "the payment holds the attack states")?;
                            assert!(attack.shot_in_flight(actor));
                            if dies {
                                runtime.set_test_creature_health(target, 0).map_err(debug)?;
                            }
                        }
                        resume.send(()).map_err(|()| "shot payment cancelled")?;
                        Ok::<(), Box<dyn std::error::Error>>(())
                    };
                    let (_, observed) = tokio::time::timeout(Duration::from_secs(5), async {
                        tokio::join!(shot, observe)
                    })
                    .await?;
                    observed?;
                    let health = runtime
                        .lock()
                        .await
                        .companion_snapshot_including_dead(target)
                        .map_err(debug)?
                        .health;
                    let attack = owner.states.attack.lock().await;
                    assert!(!attack.shot_in_flight(actor), "the shot is over");
                    if dies {
                        assert_eq!(health, 0);
                        assert!(
                            !attack.kills().has_session(session),
                            "the late shot hit a dead target"
                        );
                    } else {
                        assert!(health < initial_health, "the paid shot must still land");
                    }
                }
                DueShot::CancelPayment => {
                    let (entered, paying) = tokio::sync::oneshot::channel();
                    let (_resume, paused) = tokio::sync::oneshot::channel();
                    crate::gameplay_transport::attack::ranged::pause_shot_payment_for(
                        session, entered, paused,
                    );
                    tokio::time::timeout(Duration::from_secs(5), async {
                        tokio::select! {
                            biased;
                            _ = owner.drain_auto_attacks_at(now) => Err("the payment did not wait"),
                            entered = paying => entered.map_err(|_| "the shot was never paid"),
                        }
                    })
                    .await??;
                    // The dropped turn left the shot to the lane, still claimed. The shooter's
                    // state moves before the lane settles it.
                    assert!(owner.states.attack.lock().await.shot_in_flight(actor));
                    {
                        let runtime = runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        states
                            .get_mut(&runtime, actor, session)
                            .ok_or("shooter")?
                            .restore_saved_vitals(1, mana);
                    }
                    for _ in 0..2 {
                        owner.drain_auto_attacks_at(now).await;
                    }
                    let runtime = runtime.lock().await;
                    let health = runtime.companion_snapshot(target).map_err(debug)?.health;
                    assert_eq!(health, initial_health, "a cancelled shot never lands late");
                    let states = owner.states.spell_states.lock().await;
                    let shooter = states.get(&runtime, actor, session).ok_or("shooter")?;
                    assert_eq!(shooter.vitals().health, 1);
                    assert!(!owner.states.attack.lock().await.shot_in_flight(actor));
                }
                DueShot::SoulWindow => {
                    let window = {
                        let runtime = runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        let caster = states.get_mut(&runtime, actor, session).ok_or("caster")?;
                        // A window opens only below the maximum soul.
                        let mut rest = caster.bed_rest_snapshot(now.get());
                        rest[0] = rest[0].checked_sub(10).ok_or("caster soul")?;
                        rest[1] = 0;
                        caster
                            .restore_bed_rest(rest, now.get())
                            .ok_or("caster rest")?;
                        caster.change_soul_window(
                            SoulWindowChange::Open {
                                seconds: 240,
                                promoted: false,
                            },
                            now.get(),
                        );
                        caster.soul_window().ok_or("Soul War window")?
                    };
                    owner.drain_auto_attacks_at(now).await;
                    let runtime = runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    let caster = states.get(&runtime, actor, session).ok_or("caster")?;
                    assert_eq!(caster.soul_window(), Some(window));
                    if !ammo {
                        assert!(caster.vitals().mana < mana, "the wand still pays mana");
                    }
                }
            }
            if ammo {
                let quantity: i64 = sqlx::query_scalar(
                    "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
                ).bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(quantity, i64::from(initial_ammo - 1));
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let Some(at_required_level) = at_required_level {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            for (seed, consumed) in [(71, at_required_level), (76, !at_required_level)] {
                let quantity: i64 = sqlx::query_scalar(
                    "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
                )
                .bind(id(seed).as_slice())
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(
                    quantity,
                    i64::from(initial_ammo) - i64::from(consumed),
                    "only the first eligible arrow stack pays for the swing at level {level}"
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let Some((primary, other)) = splash {
            use crate::foundation::DotElement;
            use oteryn_gameplay_domain::domain::condition::ConflictKey;
            use oteryn_gameplay_foundation::foundation::condition::TickKind;
            let initial = runtime
                .lock()
                .await
                .companion_snapshot(primary)
                .map_err(debug)?
                .health;
            for _ in 0..8 {
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                if area
                    || black
                    || runtime
                        .lock()
                        .await
                        .companion_snapshot(primary)
                        .map_err(debug)?
                        .health
                        < initial
                {
                    break;
                }
                owner.clock_origin = owner.clock_origin.checked_sub(PASS).ok_or("clock")?;
            }
            let mut runtime = runtime.lock().await;
            if black {
                let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(
                    quantity,
                    i64::from(initial_ammo - 1),
                    "the refused callback still spends one arrow"
                );
                assert_eq!(
                    runtime.companion_snapshot(primary).map_err(debug)?.health,
                    initial,
                    "black-skull burst refused the callback"
                );
                assert_eq!(
                    runtime.companion_snapshot(other).map_err(debug)?.health,
                    initial
                );
            } else {
                assert!(
                    runtime.companion_snapshot(primary).map_err(debug)?.health < initial,
                    "scripted arrow dealt direct damage through the paid attack"
                );
                if projectile == 3448 {
                    let snapshot = runtime.companion_snapshot(primary).map_err(debug)?;
                    let poison = snapshot
                        .state
                        .conditions
                        .get(ConflictKey::Element(DotElement::Poison))
                        .expect("poison arrow installed its delayed condition");
                    assert_eq!(poison.remaining_total(), 4 * 3 + 9 * 2 + 20);
                    let applied = poison.started_at();
                    let expected_damage =
                        oteryn_gameplay_combat_rules::resolution::creature_damage_response_with_reduction(
                            &snapshot.state.policy, 3, "earth", 0,
                        ).ok_or("rat poison damage response")?;
                    assert!(expected_damage > 0);
                    let mut states = owner.states.spell_states.lock().await;
                    for (time, expected, pulse) in [
                        (applied + 3_999_999, 0, None),
                        (
                            applied + 4_000_000,
                            expected_damage,
                            Some(TickKind::Damage {
                                element: DotElement::Poison,
                                amount: 3,
                                refused: false,
                            }),
                        ),
                    ] {
                        let result = states
                            .tick_source_creature_conditions(
                                &mut runtime,
                                primary,
                                Default::default(),
                                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                    time,
                                ),
                            )
                            .map_err(debug)?;
                        assert_eq!(result.ticks.len(), usize::from(pulse.is_some()));
                        assert_eq!(result.ticks.first().map(|tick| &tick.kind), pulse.as_ref());
                        assert_eq!(result.health_before - result.health_after, expected);
                    }
                } else {
                    assert_eq!(
                        runtime.companion_snapshot(other).map_err(debug)?.health,
                        runtime.companion_snapshot(primary).map_err(debug)?.health,
                        "scripted arrow {projectile} shares critical and fatal damage"
                    );
                }
            }
            drop(runtime);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if reconcile {
            owner.refresh_attack_weapon(actor, session).await;
            owner
                .park_committed_ranged_shot_for_test(actor, session)
                .await?;
            owner.drain_auto_attacks().await;
            let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(quantity, i64::from(initial_ammo - 1));
            if quiver_slot == Some(10) {
                let shield:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(76).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(shield, 100, "Extra precedes Shield on a reconciled shot");
            }

            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_spell_item_receipts WHERE swing_ordinal IS NOT NULL",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(count, 1, "reconciliation never burns a second arrow");
            let runtime = owner.runtime.lock().await;
            let creature = runtime.visible_entities().creatures[0].actor;
            let snapshot = runtime.companion_snapshot(creature).map_err(debug)?;
            assert_eq!(
                snapshot.health, snapshot.maximum_health,
                "unknown acknowledgement delivers no late hit"
            );
            let states = owner.states.spell_states.lock().await;
            let checkpoint = states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .prepare_training_checkpoint(
                    owner.owner_now().get(),
                    native.training_formula().ok_or("formula")?,
                    crate::durability::character_build::BuildOccurrence::from_bytes(id(93))
                        .map_err(debug)?,
                    true,
                )
                .map_err(debug)?;
            assert!(
                checkpoint.is_none(),
                "reconciliation credits no skill tries"
            );
            drop(states);
            drop(runtime);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if perfect_shot {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("bow caster")?;
            let mut offence = state.equipped_offence();
            // Crystal items.xml:67795-67796, eldritch quiver.
            offence.perfect_shot.insert(4, 20);
            state.install_equipped_offence(offence);
            owner
                .states
                .chat
                .admit(session, "Archer", owner.owner_now());
        }
        let mut shots = 0;
        let mut killed = false;
        for _ in 0..if weapon == 3287 { 100 } else { 30 } {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            killed = owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session);
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_spell_item_receipts WHERE swing_ordinal IS NOT NULL",
            )
            .fetch_one(&harness.pool)
            .await?;
            shots = count;
            if killed
                || blocked
                || distance > 6
                || (weapon == 3350 && !ammo)
                || (weapon == 25760 && mana == 0)
            {
                break;
            }
            owner.clock_origin = owner.clock_origin.checked_sub(PASS).ok_or("clock")?;
        }
        if perfect_shot {
            // Creature visuals live in the bundle map facts, and this fixture World has no map
            // view. The same committed hit also tells its attacker about the perfect shot.
            assert!(owner.bundle_map().is_none());
            let mark = oteryn_protocol_oteryn::chat::ChatLine::System {
                text: "perfect shot".into(),
            };
            // A client with system messages selected reads the line as one; `drain` reads it as
            // the private "Game" line of a client without them.
            let lines: Vec<_> =
                std::iter::from_fn(|| owner.states.chat.next_line(session, true, None)).collect();
            assert!(
                lines.contains(&mark),
                "the attack owner must mark its committed perfect shot"
            );
            eprintln!("RANGED_PERFECT_SHOT_ASSERTED range=4 bonus=20");
        }
        if weapon == 3350 && distance <= 6 && ammo && !blocked {
            assert!(killed, "bow kills from range {distance}");
            assert!(shots > 0);
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let checkpoint = states
                .get(&runtime, actor, session)
                .ok_or("bow caster")?
                .prepare_training_checkpoint(
                    owner.owner_now().get(),
                    native.training_formula().ok_or("formula")?,
                    crate::durability::character_build::BuildOccurrence::from_bytes(id(91))
                        .map_err(debug)?,
                    true,
                )
                .map_err(debug)?
                .ok_or("distance training")?;
            assert!(
                checkpoint.request.after.skills()[4].1 > 0,
                "bow trains distance"
            );
            drop(states);
            drop(runtime);
            let remaining: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(
                remaining,
                100 - shots,
                "durable reload sees exactly one arrow per shot"
            );
            if quiver_slot == Some(10) {
                let shield:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(76).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(shield, 100, "Extra precedes Shield");
            }
        } else if weapon == 3287 {
            assert!(!killed, "physical immunity blocks the throwing damage");
            let remaining: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(70).as_slice()).fetch_one(&harness.pool).await?;
            assert!(
                shots > 0 && shots < 100,
                "source break chance breaks some, retains others"
            );
            assert_eq!(
                remaining,
                100 - shots,
                "only broken throwing stars leave the hand"
            );
        } else if (starter || weapon == 25760) && mana > 0 && distance <= 3 {
            assert!(killed, "wand damage reaches the monster");
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let caster = states.get(&runtime, actor, session).ok_or("wand caster")?;
            assert!(caster.vitals().mana < mana);
            if let Some((_, element)) = starter_element {
                let policy = native
                    .item_policy(&format!("oteryn:item.tibia.i{weapon}"), "definition-r1")
                    .ok_or("starter weapon")?;
                let profile = match (weapon, &policy.record().authoring.ranged) {
                    (21348, Some(ProjectV2RangedWeapon::Wand(profile)))
                    | (21350, Some(ProjectV2RangedWeapon::Rod(profile))) => profile,
                    _ => return Err("wrong Newhaven ranged profile".into()),
                };
                assert_eq!(profile.element, element);
            }
            let checkpoint = caster
                .prepare_training_checkpoint(
                    owner.owner_now().get(),
                    native.training_formula().ok_or("formula")?,
                    crate::durability::character_build::BuildOccurrence::from_bytes(id(92))
                        .map_err(debug)?,
                    true,
                )
                .map_err(debug)?
                .ok_or("mana training")?;
            // Crossing a magic level consumes its required mana; compare both level and remainder.
            let expected = oteryn_gameplay_progression::mana_training::advance(
                native.training_formula().ok_or("formula")?,
                vocation,
                0,
                checkpoint.request.before.magic(),
                u64::from(mana - caster.vitals().mana),
            );
            assert_eq!(
                checkpoint.request.after.magic(),
                expected,
                "mana spent trains magic"
            );
            if let Some((element, _)) = starter_element {
                eprintln!(
                    "POSTGRES_ASSERTIONS_PASS item={weapon} element={element} mana_paid={}",
                    mana - caster.vitals().mana
                );
            }
        } else {
            assert!(!killed);
            assert_eq!(shots, 0, "a refused shot consumes nothing");
            let runtime = owner.runtime.lock().await;
            let visible = runtime.visible_entities();
            let rat = visible.creatures.first().ok_or("live refused target")?;
            let snapshot = runtime.companion_snapshot(rat.actor).map_err(debug)?;
            assert_eq!(snapshot.health, snapshot.maximum_health);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
