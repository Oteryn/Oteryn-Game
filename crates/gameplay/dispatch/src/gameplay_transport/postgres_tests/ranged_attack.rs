//! RANGED-ATTACK-1: real admission, equipment owner, auto-attack and durable reload.
#![allow(clippy::expect_used, clippy::unwrap_used)]
use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::gameplay_transport::attack::ranged::{ShotPausePoint, pause_shot_for};
use crate::content::{ProjectV2RangedElement, ProjectV2RangedWeapon};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId, WorldId,
};
use crate::spell::Vocation;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;
use tokio::sync::Mutex;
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
        (3447, false),
        None,
    )
}

#[test]
fn ammunition_minimum_level_is_enforced() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ammunition-minimum-level", || {
        for (level, spent) in [(149, None), (150, Some(71))] {
            ranged_scenario(
                3350, 3, true, 100, false, false, None, (35901, false), Some(AmmunitionCheck::Spend(level, spent)),
            )?;
        }
        Ok(())
    })
}

#[test]
fn ammunition_without_level_requirement_fires() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ammunition-without-level", || {
        ranged_scenario(
            3350, 3, true, 100, false, false, None, (3447, false), Some(AmmunitionCheck::Spend(149, Some(71))),
        )
    })
}

#[test]
fn ammunition_level_skips_diamond_arrow_for_shield_quiver_arrow() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ammunition-next-quiver", || {
        ranged_scenario(
            3350, 3, true, 100, false, false, Some(10), (35901, false), Some(AmmunitionCheck::Spend(149, Some(76))),
        )
    })
}

#[test]
fn ammunition_level_skips_spectral_bolt_for_legacy_slot_bolt() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ammunition-legacy-slot", || {
        ranged_scenario(
            3349, 3, true, 100, false, false, Some(6), (35902, false), Some(AmmunitionCheck::Spend(149, Some(73))),
        )
    })
}

#[test]
fn ranged_refresh_discards_ammunition_selected_before_level_up() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-level-change", || {
        ranged_scenario(
            3350, 3, true, 100, false, false, Some(10), (35901, false), Some(AmmunitionCheck::LevelUp),
        )
    })
}

#[test]
fn ranged_refresh_leaves_positions_available_while_spell_state_is_busy() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-refresh-contention", || {
        ranged_scenario(
            3350, 3, true, 100, false, false, None, (3447, false), Some(AmmunitionCheck::BusySpellState),
        )
    })
}

#[test]
fn due_ranged_shot_leaves_positions_available_during_session_read() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-shot-contention", || {
        ranged_scenario(
            3350, 3, true, 100, false, false, None, (3447, false), Some(AmmunitionCheck::BusyShotRead),
        )
    })
}

#[test]
fn due_ranged_shot_lands_after_target_clear_and_stance_change() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-accepted-shot", || {
        ranged_scenario(
            3350, 1, true, 100, false, false, None, (3447, false),
            Some(AmmunitionCheck::AcceptedShot),
        )
    })
}

#[test]
fn due_ranged_shot_preserves_live_soul_window_for_bow_and_wand() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-live-caster", || {
        for (weapon, ammo) in [(3350, true), (25760, false)] {
            ranged_scenario(
                weapon, 3, ammo, 100, false, false, None, (3447, false),
                Some(AmmunitionCheck::LiveCaster),
            )?;
        }
        Ok(())
    })
}

#[test]
fn due_ranged_shot_leaves_positions_available_when_reacquiring_spell_state() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ranged-reacquisition", || {
        for point in [ShotPausePoint::Prepared, ShotPausePoint::Committed] {
            ranged_scenario(
                3350, 3, true, 100, false, false, None, (3447, false),
                Some(AmmunitionCheck::BusyReturningShot(point)),
            )?;
        }
        Ok(())
    })
}

#[derive(Clone, Copy)]
enum AmmunitionCheck {
    Spend(u32, Option<u8>),
    LevelUp,
    BusySpellState,
    BusyShotRead,
    AcceptedShot,
    LiveCaster,
    BusyReturningShot(ShotPausePoint),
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
        ranged_scenario(3350, 3, true, 100, false, false, None, (projectile, black), None)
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
    (projectile, black): (u32, bool),
    ammunition_check: Option<AmmunitionCheck>,
) -> TestResult {
    // The crossbow fixture puts its ordinary bolt in the legacy Extra slot.
    let legacy_bolt = weapon == 3349 && quiver_slot == Some(6);
    let scripted = matches!(projectile, 3448 | 3449 | 35901);
    let level = match ammunition_check {
        Some(AmmunitionCheck::Spend(level, _)) => level,
        Some(_) => 149,
        None if scripted => 150,
        None => crate::gameplay_transport::actor_spell::tests::FACTS.level,
    };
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
                    if legacy_bolt {
                        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,10,encode($3,'hex')::uuid,encode($3,'hex')::uuid)").bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(73).as_slice()).execute(&mut *tx).await?;
                    } else {
                        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,encode($1,'hex')::uuid)").bind(id(73).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
                    }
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

        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
            state.restore_saved_vitals(1000, mana);
            if matches!(ammunition_check, Some(AmmunitionCheck::LiveCaster)) {
                state.apply_owner_promotion_transition(true, true, Some(u64::MAX)).map_err(debug)?;
            }
            let build = crate::durability::character_build::DurableBuildState::new(
                vocation,
                (0, 0),
                [(80, 0); 7],
            )
            .map_err(debug)?;
            state
                .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
                .map_err(debug)?;
        }
        if quiver_slot.is_some() || starter {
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
                    1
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
                    if quiver_slot == Some(10) {
                        3
                    } else if legacy_bolt {
                        1
                    } else {
                        2
                    }
                } else {
                    0
                },
                "direct quiver entries"
            );
        }
        if let Some(check) = ammunition_check {
            let now = owner.owner_now();
            let spent = match check {
                AmmunitionCheck::Spend(_, spent) => spent,
                AmmunitionCheck::LevelUp => {
                    owner.refresh_attack_weapon_at(actor, session, now).await;
                    {
                        let runtime = owner.runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
                        // Model delayed live publication after the equipment read.
                        *state = state
                            .after_level_up(crate::spell::cast::CharacterCastFacts {
                                level: 150,
                                ..state.character_facts()
                            })
                            .ok_or("publish level-up")?;
                    }
                    owner.drain_auto_attacks_at(now).await;
                    assert_eq!(
                        ammunition_quantity(&harness, 76).await?,
                        i64::from(initial_ammo),
                        "a swing at level 150 must not spend the cached fallback"
                    );
                    Some(71)
                }
                AmmunitionCheck::BusyShotRead => {
                    let (entered, reading) = tokio::sync::oneshot::channel();
                    let (resume, paused) = tokio::sync::oneshot::channel();
                    pause_shot_for(ShotPausePoint::Read, session, entered, paused);
                    owner.refresh_attack_weapon_at(actor, session, now).await;
                    let observe = async {
                        tokio::time::timeout(PASS, reading).await??;
                        assert!(
                            tokio::time::timeout(PASS, owner.observe_actor_position(actor))
                                .await
                                .map_err(|_| "position read timed out while the shot read was paused")?
                                .is_some(),
                            "the position read must reach the live channel"
                        );
                        {
                            let runtime = owner.runtime.lock().await;
                            let mut states = owner.states.spell_states.try_lock()?;
                            let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
                            *state = state.after_level_up(crate::spell::cast::CharacterCastFacts {
                                level: 150,
                                ..state.character_facts()
                            }).ok_or("publish level-up during the shot read")?;
                        }
                        resume.send(()).map_err(|_| "shot read ended")?;
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    let (_, observed) = tokio::join!(owner.drain_auto_attacks_at(now), observe);
                    observed?;
                    assert_eq!(
                        ammunition_quantity(&harness, 71).await?,
                        i64::from(initial_ammo),
                        "a shot staged at the old level cannot consume a projectile"
                    );
                    Some(71)
                }
                AmmunitionCheck::AcceptedShot
                | AmmunitionCheck::LiveCaster
                | AmmunitionCheck::BusyReturningShot(_) => {
                    use crate::spell::soul_window::SoulWindowChange;
                    use oteryn_protocol_oteryn::attack::{FightModes, FightMode};
                    use std::task::Poll;

                    let point = match check {
                        AmmunitionCheck::AcceptedShot => ShotPausePoint::Committed,
                        AmmunitionCheck::LiveCaster => ShotPausePoint::Read,
                        AmmunitionCheck::BusyReturningShot(point) => point,
                        _ => return Err("unexpected shot check".into()),
                    };
                    let (entered, arrived) = tokio::sync::oneshot::channel();
                    let (resume, paused) = tokio::sync::oneshot::channel();
                    pause_shot_for(point, session, entered, paused);
                    owner.refresh_attack_weapon_at(actor, session, now).await;
                    let mut shot = Box::pin(owner.drain_auto_attacks_at(now));
                    let target = runtime.lock().await.visible_entities().creatures[0].actor;
                    let initial = runtime.lock().await.companion_snapshot(target).map_err(debug)?.health;
                    tokio::select! {
                        result = tokio::time::timeout(PASS, arrived) => result??,
                        () = &mut shot => return Err("shot completed before pause".into()),
                    }
                    match check {
                        AmmunitionCheck::AcceptedShot => {
                            use crate::gameplay_transport::connection::FreshAdmissionAuthority;
                            use oteryn_protocol_oteryn::world_spatial::StepDirection;

                            assert!(owner.turn_actor(actor, session, StepDirection::East).await);
                            assert_eq!(
                                owner.set_fight_modes(actor, session, FightModes {
                                    fight_mode: FightMode::Defensive,
                                    ..FightModes::DEFAULT
                                }).await,
                                AttackIntentDisposition::Ok
                            );
                            assert_eq!(
                                owner.select_attack_target(actor, session, 2, None).await,
                                AttackIntentDisposition::Ok
                            );
                            resume.send(()).map_err(|_| "shot ended")?;
                            shot.as_mut().await;
                            assert!(
                                runtime.lock().await.companion_snapshot_including_dead(target).map_err(debug)?.health < initial,
                                "the paid shot still lands after later combat intent"
                            );
                        }
                        AmmunitionCheck::LiveCaster => {
                            let window = {
                                let runtime = runtime.lock().await;
                                let mut states = owner.states.spell_states.lock().await;
                                let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
                                state.change_soul_window(SoulWindowChange::Open { seconds: 240, promoted: false }, now.get());
                                state.soul_window().ok_or("soul window did not open")?
                            };
                            resume.send(()).map_err(|_| "shot ended")?;
                            shot.as_mut().await;
                            let runtime = runtime.lock().await;
                            let states = owner.states.spell_states.lock().await;
                            let caster = states.get(&runtime, actor, session).ok_or("caster")?;
                            assert_eq!(caster.soul_window(), Some(window));
                            if !ammo {
                                assert!(caster.vitals().mana < mana, "the wand still pays mana");
                            }
                        }
                        AmmunitionCheck::BusyReturningShot(_) => {
                            let states = owner.states.spell_states.lock().await;
                            resume.send(()).map_err(|_| "shot ended")?;
                            std::future::poll_fn(|cx| {
                                assert!(shot.as_mut().poll(cx).is_pending());
                                let mut position = std::pin::pin!(owner.observe_actor_position(actor));
                                assert!(matches!(position.as_mut().poll(cx), Poll::Ready(Some(_))));
                                Poll::Ready(())
                            }).await;
                            drop(states);
                            shot.as_mut().await;
                        }
                        _ => return Err("unexpected shot check".into()),
                    }
                    drop(shot);
                    if ammo {
                        assert_eq!(ammunition_quantity(&harness, 71).await?, i64::from(initial_ammo - 1));
                    }
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    return harness.cleanup().await;
                }
                AmmunitionCheck::BusySpellState => {
                    use std::task::Poll;

                    let _states = owner.states.spell_states.lock().await;
                    let mut refresh = std::pin::pin!(owner.refresh_attack_weapon(actor, session));
                    tokio::time::timeout(PASS, std::future::poll_fn(|cx| {
                        let refreshed = refresh.as_mut().poll(cx);
                        let mut position = std::pin::pin!(owner.observe_actor_position(actor));
                        assert!(
                            matches!(position.as_mut().poll(cx), Poll::Ready(Some(_))),
                            "a weapon refresh must leave position reads available"
                        );
                        refreshed
                    })).await?;
                    Some(71)
                }
            };
            owner.refresh_attack_weapon_at(actor, session, now).await;
            owner.drain_auto_attacks_at(now).await;
            for seed in std::iter::once(71).chain(spent.filter(|&seed| seed != 71)) {
                assert_eq!(
                    ammunition_quantity(&harness, seed).await?,
                    i64::from(initial_ammo) - i64::from(spent == Some(seed)),
                    "ammunition {projectile} at level {level}: remaining quantity for stack {seed}"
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
                if black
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
                    let states = owner.states.spell_states.lock().await;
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
                    assert!(
                        runtime.companion_snapshot(other).map_err(debug)?.health < initial,
                        "scripted arrow {projectile} damaged its splash target"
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

async fn ammunition_quantity(harness: &Harness, seed: u8) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(seed).as_slice())
    .fetch_one(&harness.pool)
    .await?)
}
