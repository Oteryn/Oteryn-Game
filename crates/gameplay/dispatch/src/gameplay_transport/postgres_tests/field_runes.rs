//! FIELD-RUNES-1: real USE -> authored geometry -> atomic charge/field writer.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, join_two, run};
use super::item_look_fixtures::{large_stack, read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, test_command};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, LivenessPolicy, serve_admitted,
};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{SeamRooms, item_fence_of};
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};
use tokio::io::AsyncWriteExt;

#[test]
fn static_energy_field_step_postgres_publishes_damage_vitals() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run(async |_| {
                field_scenario(admin, 0, 0, 0, true, false, false, Scenario::StaticEnergyField).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "static Energy Field scenario panicked")??;
    Ok(())
}


#[path = "client_e2e/c07.rs"]
mod c07;

#[test]
fn field_runes_all_profiles_use_the_existing_caster() -> TestResult {
    large_stack(|| {
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, _) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        for id in [
            3148, 3149, 3156, 3164, 3166, 3172, 3173, 3176, 3180, 3188, 3190, 3192,
        ] {
            let spell = native.spell_book().rune(id).ok_or("activated field rune")?;
            assert!(
                oteryn_gameplay_spell_rules::dispatch_plans::rune_use::direct_rune(spell),
                "{id}"
            );
        }
        for (id, flags) in [
            (2128, (true, true)),
            (2130, (true, false)),
            (10181, (false, true)),
            (10182, (false, false)),
        ] {
            let policy = native
                .item_policy_for_source_id(id)
                .ok_or("barrier policy")?;
            let key = &policy.record().production_definition;
            assert!(
                native
                    .item_index()
                    .ok_or("item index")?
                    .definition_ref(&key.family, &key.production_key, &key.revision_ref)
                    .is_some(),
                "barrier {id} {:?} indexed revision {:?}",
                key,
                native
                    .item_index()
                    .and_then(|index| index.revision(&key.production_key))
            );
            assert_eq!(
                oteryn_gameplay_items::native_world_items::source_barrier_collision(
                    native
                        .item_policy_for_source_id(id)
                        .ok_or("barrier policy")?
                ),
                Some(flags)
            );
        }
        Ok(())
    })
}

#[test]
fn nbroute_field_step_busy_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::HolderBusy,
            )
            .await
        })
    })
}

#[path = "field_runes/door.rs"]
mod door;
#[path = "field_runes/entry_recovery.rs"]
mod entry_recovery;
#[path = "field_runes/follow.rs"]
mod follow;
#[path = "field_runes/soul_reward.rs"]
mod soul_reward;
#[path = "field_runes/step_contention.rs"]
mod step_contention;

#[test]
fn field_step_refuses_a_retired_follow_target_postgres() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::FollowTargetGone,
            )
            .await
        })
    })
}

#[test]
fn field_step_soul_reward_waits_for_committed_damage_recovery() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::PendingSoulReward,
            )
            .await
        })
    })
}

#[test]
fn field_step_commit_leaves_position_observable_postgres() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::StepCommit,
            )
            .await
        })
    })
}

#[test]
fn field_step_recovery_serializes_level_refresh_postgres() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for committed in [true, false] {
                field_scenario(
                    admin.clone(),
                    3188,
                    1,
                    2118,
                    true,
                    false,
                    false,
                    Scenario::LevelDuringRecovery { committed },
                )
                .await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_step_recollects_after_a_competing_lane_owner_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::RecollectStep,
            )
            .await
        })
    })
}

#[test]
fn committed_field_step_retains_callbacks_after_lane_resume_failure_postgres() -> TestResult {
    retained_step_case::<false>()
}

#[test]
fn committed_field_step_retains_callbacks_after_spite_resolution_failure_postgres() -> TestResult {
    retained_step_case::<true>()
}

fn retained_step_case<const SPITE_FAULT: bool>() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::RetainedStep(SPITE_FAULT),
            )
            .await
        })
    })
}

#[test]
fn field_runes_postgres_player_contact_ticks_and_incidental_skull() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            let mut reached = crate::gameplay_transport::field_removal::faults::arm(
                crate::gameplay_transport::field_removal::faults::PLAYER,
                false,
            );
            field_case(admin, 3188, 1, 2118, true, false, false).await?;
            assert_eq!(
                reached.try_recv(),
                Ok(()),
                "the real field writer reached the requested COMMIT interruption"
            );
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_idle_fire_expires_at_final_tick() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(admin, 3188, 1, 2118, true, false, false, Scenario::FireExpiry).await
        })
    })
}

#[test]
fn field_runes_postgres_player_contact_recovers_committed_damage() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            let mut reached = crate::gameplay_transport::field_removal::faults::arm(
                crate::gameplay_transport::field_removal::faults::PLAYER,
                true,
            );
            field_case(admin, 3188, 1, 2118, true, false, false).await?;
            assert_eq!(reached.try_recv(), Ok(()));
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_gift_commits_shortened_cooldown() -> TestResult {
    large_stack(|| run(async |admin| gift_field_case(admin, false).await))
}

#[test]
fn field_runes_postgres_gift_restages_shortened_cooldown_after_rollback() -> TestResult {
    large_stack(|| run(async |admin| gift_field_case(admin, true).await))
}

async fn gift_field_case(admin: String, rollback: bool) -> TestResult {
    field_scenario(
        admin,
        3188,
        1,
        2118,
        true,
        false,
        false,
        Scenario::GiftOfLife(rollback),
    )
    .await
}

#[test]
fn field_runes_postgres_safe_wall_rollback_keeps_step_and_barrier_atomic() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for after in [false, true] {
                let mut reached = crate::gameplay_transport::field_removal::faults::arm(
                    crate::gameplay_transport::field_removal::faults::REMOVAL,
                    after,
                );
                field_case(admin.clone(), 3180, 1, 10181, true, false, false).await?;
                assert_eq!(reached.try_recv(), Ok(()));
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_snow_progress_replays_with_safe_wall_removal() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3180,
                1,
                10181,
                true,
                false,
                false,
                Scenario::SnowSafeWall,
            )
            .await
        })
    })
}

#[test]
fn field_runes_postgres_safe_wall_requires_live_lane() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            field_scenario(admin, 3180, 1, 10181, true, false, false, Scenario::SafeWallLane).await
        })
    })
}

#[test]
fn field_runes_postgres_field_restage_requires_live_lane() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(admin, 3188, 1, 2118, true, false, false, Scenario::EquippedBusyLane).await
        })
    })
}

#[test]
fn c07_safe_fire_rune_publishes_regular_fire_and_idle_expiry_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    super::kill_reward_e2e_fixtures::scenario_thread::run("c07-safe-fire-expiry", move || {
        run(async |_| {
            field_scenario(admin, 3188, 1, 2118, true, false, false, Scenario::SafeFireExpiry).await
        })
    })
}

#[test]
fn field_runes_postgres_safe_fire_stays_safe_after_creator_loss_through_decay() -> TestResult {
    large_stack(|| run(async |admin| field_case(admin, 3188, 1, 2118, true, false, true).await))
}

#[test]
fn field_runes_postgres_real_dispatch_casts_fields_walls_and_bombs() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for (rune, count, item) in [
                (3188, 1, 2118),
                (3164, 1, 2135),
                (3172, 1, 2134),
                (3190, 5, 2118),
                (3166, 7, 2135),
                (3176, 5, 2134),
                (3192, 9, 2118),
                (3149, 9, 2135),
                (3173, 9, 2134),
            ] {
                let scenario = if item == 2118 { Scenario::SafeFire } else { Scenario::Ordinary };
                field_scenario(admin.clone(), rune, count, item, true, false, false, scenario).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_real_dispatch_casts_blocking_and_safe_barriers() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for (rune, count, item) in [
                (3180, 1, 10181),
                (3156, 1, 10182),
                (3180, 1, 2128),
                (3156, 1, 2130),
            ] {
                field_case(admin.clone(), rune, count, item, true, false, false).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_secret_agent_tool_removes_wild_growth() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for tool in [9594, 9596, 9598] {
                field_scenario(admin.clone(), 3156, 1, 2130, true, false, false,
                    Scenario::SecretMachete(tool)).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_secret_agent_jam_preserves_wild_growth() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for tool in [9594, 9596, 9598] {
                field_scenario(admin.clone(), 3156, 1, 2130, true, false, false, Scenario::SecretJam(tool)).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_missing_extension_cannot_pay_or_create() -> TestResult {
    large_stack(|| run(async |admin| field_case(admin, 3164, 0, 2135, false, false, false).await))
}

#[test]
fn field_runes_postgres_protection_zone_refuses_fields_and_barriers_without_payment() -> TestResult
{
    large_stack(|| {
        run(async |admin| {
            for rune in [3188, 3164, 3172, 3180, 3156] {
                field_case(admin.clone(), rune, 0, 0, true, true, false).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_destroy_field_removes_listed_field_and_refuses_without_payment()
-> TestResult {
    large_stack(|| {
        run(async |admin| {
            // Crystal 201189f8 destroy_field_rune.lua:2 includes 2135 but not Magic Wall 2128.
            for (rune, output) in [(3164, 2135), (3180, 2128)] {
                field_scenario(
                    admin.clone(),
                    rune,
                    1,
                    output,
                    true,
                    false,
                    false,
                    Scenario::DestroyField,
                )
                .await?;
            }
            field_case(admin, 3148, 0, 0, true, true, false).await?;
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_destroy_field_visible_screen_and_los() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for scenario in [
                Scenario::DestroyFar,
                Scenario::DestroyBlocked,
                Scenario::DestroyOffScreen,
            ] {
                field_scenario(admin.clone(), 3164, 1, 2135, true, false, false, scenario).await?;
            }
            for (rune, output) in [(3188, 2118), (3156, 2130)] {
                field_scenario(
                    admin.clone(),
                    rune,
                    1,
                    output,
                    true,
                    false,
                    false,
                    Scenario::DestroyField,
                )
                .await?;
            }
            Ok(())
        })
    })
}

fn destroy_scenario(scenario: Scenario) -> bool {
    matches!(
        scenario,
        Scenario::DestroyField
            | Scenario::DestroyFar
            | Scenario::DestroyBlocked
            | Scenario::DestroyOffScreen
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    ClientFire,
    SafeFire,
    SafeFireExpiry,
    Ordinary,
    StaticEnergyField,
    HolderBusy,
    RecollectStep,
    FollowTargetGone,
    PendingSoulReward,
    EntryRecovery { change_victim: bool },
    StepCommit,
    StepContention(step_contention::Contention),
    LevelDuringRecovery { committed: bool },
    RetainedStep(bool),
    DestroyField,
    DestroyFar,
    DestroyBlocked,
    DestroyOffScreen,
    Aged,
    ProtectedTarget,
    ProtectedCaster,
    Hardcore,
    SelfHardcore,
    SelfOpen,
    SecretMachete(u32),
    SecretJam(u32),
    NoPvp,
    PzTick,
    NoPvpTick,
    WorldProtectionTick,
    Death,
    GiftOfLife(bool),
    RevokedCaster,
    DepartedCaster,
    SafeWallLane,
    SnowSafeWall,
    PeriodicContended(&'static str),
    PeriodicRollback,
    PeriodicCommit,
    PeriodicPermissionChange,
    FireExpiry,
    Creature,
    ResistedCreature,
    ElementPlayer,
    ElementCreature,
    Equipped,
    EquippedPair,
    EquippedMantra,
    EquippedMantraAmmo,
    EquippedLastCharge,
    EquippedWrongSlot,
    EquippedDeadline,
    EquippedBusyLane,
    EquippedRollback,
    EquippedCommit,
}

fn equipped(scenario: Scenario) -> bool {
    matches!(
        scenario,
        Scenario::Equipped
            | Scenario::EquippedPair
            | Scenario::EquippedMantra
            | Scenario::EquippedMantraAmmo
            | Scenario::EquippedLastCharge
            | Scenario::EquippedWrongSlot
            | Scenario::EquippedDeadline
            | Scenario::EquippedBusyLane
            | Scenario::EquippedRollback
            | Scenario::EquippedCommit
    )
}

fn equipped_hit(scenario: Scenario, output: u32, ordinal: u32) -> u32 {
    if scenario == Scenario::EquippedPair {
        return 0;
    }
    let damage = field_player_hit(output, ordinal);
    if scenario == Scenario::EquippedMantraAmmo {
        return damage.saturating_sub(if ordinal == 0 { 3 } else { 0 });
    }
    if !equipped(scenario)
        || matches!(scenario, Scenario::EquippedWrongSlot | Scenario::EquippedDeadline)
        || scenario == Scenario::EquippedLastCharge && ordinal > 0
    {
        return damage;
    }
    // The admitted fixture profile combines 30% elemental + 20% field absorb,
    // after (for the initial Mantra hit) three flat points. It exercises the real owners
    // without claiming these altered values are a new production Item definition.
    let damage = damage.saturating_sub(if scenario == Scenario::EquippedMantra && ordinal == 0 {
        3
    } else {
        0
    });
    damage - damage / 2
}

#[test]
fn field_runes_postgres_equipped_step_tick_charges_and_mantra() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for scenario in [
                Scenario::Equipped,
                Scenario::EquippedPair,
                Scenario::EquippedMantra,
                Scenario::EquippedLastCharge,
                Scenario::EquippedWrongSlot,
                Scenario::EquippedRollback,
                Scenario::EquippedCommit,
            ] {
                field_scenario(admin.clone(), 3188, 1, 2118, true, false, false, scenario).await?;
            }
            for (rune, output) in [(3164, 2122), (3172, 105)] {
                field_scenario(
                    admin.clone(),
                    rune,
                    1,
                    output,
                    true,
                    false,
                    false,
                    Scenario::Equipped,
                )
                .await?;
            }
            Ok(())
        })
    })
}

#[test]
fn crystal_equipment_deadline_helmet_allows_field_damage_postgres() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(admin, 3188, 1, 2118, true, false, false, Scenario::EquippedDeadline).await
        })
    })
}

#[test]
fn field_runes_postgres_equipped_step_unknown_commit() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for after in [false, true] {
                let mut reached = crate::gameplay_transport::field_removal::faults::arm(
                    crate::gameplay_transport::field_removal::faults::PLAYER,
                    after,
                );
                field_scenario(
                    admin.clone(),
                    3188,
                    1,
                    2118,
                    true,
                    false,
                    false,
                    Scenario::Equipped,
                )
                .await?;
                assert_eq!(
                    reached.try_recv(),
                    Ok(()),
                    "equipped STEP reaches its exact unknown COMMIT boundary"
                );
            }
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::EquippedMantraAmmo,
            )
            .await?;
            Ok(())
        })
    })
}

fn equipped_generation(
    world: crate::foundation::WorldId,
    scenario: Scenario,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    use crate::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room_with_gameplay,
    };
    use sha2::{Digest, Sha256};
    let mut input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json"),
    )?;
    input.source_world = None;
    input
        .build_training
        .as_mut()
        .ok_or("training")?
        .content_revision = "content-1".into();
    let pin = input.item_profiles.as_mut().ok_or("profiles")?;
    let mut profiles: serde_json::Value = serde_json::from_slice(&pin.bytes)?;
    let record = profiles["records"]
        .as_array_mut()
        .ok_or("records")?
        .iter_mut()
        .find(|record| {
            record["production_definition"]["production_key"] == "oteryn:item.tibia.i3081"
        })
        .ok_or("amulet")?;
    let mut resistances = Vec::new();
    for kind in ["EARTH", "ENERGY", "FIRE"] {
        resistances.push(serde_json::json!({"kind":kind,"percent":{"state":"KNOWN","value":{"numerator":if kind=="FIRE" {30}else{50},"denominator":1}}}));
    }
    // FIRE_FIELD is the typed schema's field-only protection; energy/earth
    // receive 50% elemental protection in the per-element scenarios below.
    resistances.push(serde_json::json!({"kind":"FIRE_FIELD","percent":{"state":"KNOWN","value":{"numerator":20,"denominator":1}}}));
    record["semantics"]["protection"] = serde_json::json!({"state":"KNOWN","value":{"armor":{"state":"UNKNOWN"},"resistances":{"state":"KNOWN","value":resistances}}});
    record["semantics"]["charges"]["value"]["count"]["value"] =
        serde_json::json!(match scenario {
            Scenario::EquippedLastCharge => 1,
            Scenario::EquippedBusyLane => 2,
            _ => 5,
        });
    record["semantics"]["skill_modifiers"] = serde_json::json!({"state":"KNOWN","value":{"modifiers":{"state":"KNOWN","value":if matches!(scenario,Scenario::EquippedMantra|Scenario::EquippedMantraAmmo) {vec![serde_json::json!({"kind":"MANTRA","parameter":{"state":"KNOWN","value":{"kind":"SIGNED_POINTS","value":3}},"evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}})]}else{vec![]}}}});
    if scenario == Scenario::EquippedPair {
        let patterns = record["semantics"]["equipment"]["value"]["patterns"]["value"]
            .as_array_mut()
            .ok_or("patterns")?;
        let mut ring = patterns.first().ok_or("pattern")?.clone();
        ring["pattern_id"] = serde_json::json!(2);
        ring["primary_slot"]["value"] = serde_json::json!("RING");
        patterns.push(ring);
    }
    pin.bytes = serde_json::to_vec(&profiles)?;
    pin.sha256 = Sha256::digest(&pin.bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let room =
        crate::content::qualify_selected_native_gameplay_room(world, &input).map_err(debug)?;
    let issuance = NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let mut controller = ContentActivationController::new();
    let pin = activate_native_entry_room_with_gameplay(
        &mut controller,
        &NodeBootQuiescence::before_channel_runtime(),
        world,
        &issuance,
        &input,
    )
    .map_err(debug)?;
    Ok((controller, pin))
}

#[test]
fn field_runes_postgres_player_legality_and_death() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for scenario in [
                Scenario::Aged,
                Scenario::ProtectedTarget,
                Scenario::ProtectedCaster,
                Scenario::Hardcore,
                Scenario::NoPvp,
            ] {
                field_scenario(
                    admin.clone(),
                    3188,
                    1,
                    2118,
                    true,
                    false,
                    false,
                    scenario,
                )
                .await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_zone_tick_suppression() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for scenario in [Scenario::PzTick, Scenario::NoPvpTick] {
                field_scenario(admin.clone(), 3188, 1, 2118, true, false, false, scenario).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_delayed_tick_uses_published_world_protection_level() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::WorldProtectionTick,
            )
            .await
        })
    })
}

#[test]
fn field_runes_postgres_player_death_and_source_loss() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for scenario in [
                Scenario::Death,
                Scenario::RevokedCaster,
                Scenario::DepartedCaster,
            ] {
                field_scenario(admin.clone(), 3188, 1, 2118, true, false, false, scenario).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_periodic_sql_wait_leaves_peer_position_available() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for lock in [
                "LOCK TABLE game_durability_admission_account_guards IN SHARE MODE",
                "LOCK TABLE game_item_ground_locations IN ACCESS EXCLUSIVE MODE",
                "LOCK TABLE game_player_field_cycles IN ACCESS EXCLUSIVE MODE",
            ] {
                field_scenario(
                    admin.clone(),
                    3188,
                    1,
                    2118,
                    true,
                    false,
                    false,
                    Scenario::PeriodicContended(lock),
                )
                .await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_periodic_unknown_commit() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for scenario in [
                Scenario::PeriodicRollback,
                Scenario::PeriodicCommit,
                Scenario::PeriodicPermissionChange,
            ] {
                field_scenario(admin.clone(), 3188, 1, 2118, true, false, false, scenario).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_caster_entry_respects_world_type() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for scenario in [Scenario::SelfOpen, Scenario::SelfHardcore] {
                field_scenario(admin.clone(), 3188, 1, 2118, true, false, false, scenario).await?;
            }
            Ok(())
        })
    })
}

#[test]
fn field_runes_postgres_resisted_creature_contact_starts_combat() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::ResistedCreature,
            )
            .await
        })
    })
}

#[test]
fn field_runes_postgres_creature_entry_and_residual_tick() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::Creature,
            )
            .await
        })
    })
}

#[test]
fn field_runes_postgres_energy_and_poison_hit_players_and_creatures() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            for (rune, output) in [(3164, 2122), (3172, 105)] {
                for scenario in [Scenario::ElementPlayer, Scenario::ElementCreature] {
                    field_scenario(admin.clone(), rune, 1, output, true, false, false, scenario)
                        .await?;
                }
            }
            Ok(())
        })
    })
}

fn field_player_hit(output: u32, ordinal: u32) -> u32 {
    // C07-2 Global entry/residual recipes, then the accepted 50% PvP factor.
    match (output, ordinal) {
        (2122, 0) => 15,
        (2122, _) => 12,
        (105, _) => 2,
        (_, 0) => 10,
        _ => 5,
    }
}

fn field_creature_hit(output: u32, ordinal: u32) -> i64 {
    // Cyclops: 0.97% mitigation, 25% energy resistance, -10% earth resistance.
    // Mitigation truncates before resistance; Global entry differs from residual.
    match (output, ordinal) {
        (2122, 0) => 22,
        (2122, _) => 18,
        // Owner Global 2026-10-30 poison 4: trunc(4 * 0.9903) = 3, then trunc(3 * 1.1) = 3.
        (105, _) => 3,
        (_, 0) => 19,
        _ => 9,
    }
}

fn field_residual_ticks(output: u32) -> u32 {
    match output {
        // Two four-second poison ticks in the eleven-second turn.
        105 => 2,
        // Fire at nine seconds; energy at eleven seconds.
        _ => 1,
    }
}

async fn protective_field_writes(harness: &Harness) -> TestResult<(i64, i64, i64, i16, Option<i32>)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_player_field_charge_writes),
                (SELECT count(*) FROM game_player_field_cycles),
                (SELECT count(*) FROM game_character_pvp_harm WHERE octet_length(field_occurrence)=32),
                i.lifecycle,t.charges
         FROM game_item_instances i LEFT JOIN game_item_timed_states t USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(180).as_slice()).fetch_one(&harness.pool).await?)
}

async fn safe_wall_without_lane(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    use crate::gameplay_transport::actor_spell::field_step_ingress::{FIELD_STEP_READ, FieldStepTurn};
    use std::sync::Arc;
    use tokio::sync::Notify;

    // PostgreSQL sequences survive rollback, so this also detects a write in a rejected STEP.
    sqlx::raw_sql(
        "CREATE SEQUENCE wall_write_attempts;
         CREATE FUNCTION count_wall_write() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM nextval('wall_write_attempts'); RETURN NEW; END $$;
         CREATE TRIGGER count_wall_write BEFORE INSERT ON game_field_removals
         FOR EACH ROW EXECUTE FUNCTION count_wall_write();",
    ).execute(&harness.pool).await?;
    let pass = owner
        .acquire_field_step_pass()
        .await
        .map_err(|error| format!("detached safe-wall STEP checkout: {error:?}"))?;
    let mut turn = Some(FieldStepTurn {
        permit: owner.optional_spell_lane_permit().await.ok_or("STEP permit")?,
        runtime: owner.runtime.lock().await,
        states: owner.states.spell_states.lock().await,
        objects: Some(owner.door.lock().await),
    });
    let blocking = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
    let read = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let stepping = FIELD_STEP_READ.scope(
        std::cell::Cell::new(Some((Arc::clone(&read), Arc::clone(&resume)))),
        owner.step_with_field_ingress(&mut turn, Ok(pass), actor, session, owner.owner_now().get(),
            crate::movement::CardinalStep::East, &blocking, None, None),
    );
    tokio::pin!(stepping);
    tokio::select! {
        () = read.notified() => {}
        result = &mut stepping => return Err(format!("STEP ended before detached read: {result:?}").into()),
    }
    let intervening = owner.spell_lane.try_acquire_unparked().ok_or("detached STEP lane")?;
    resume.notify_one();
    assert!(matches!(stepping.await, Err(crate::movement::MovementError::NotQualified)));
    drop(intervening);
    let attempted: bool = sqlx::query_scalar("SELECT is_called FROM wall_write_attempts")
        .fetch_one(&harness.pool).await?;
    assert!(!attempted, "detached STEP attempted safe-wall retirement without a live lane");
    Ok(())
}

async fn read_field_setup_fence(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult<crate::durability::character_progression::CurrentCharacterGameplayFence> {
    // The two independent reads share the root's bounded holder with its
    // asynchronous pool cleanup. A retry obtains a completely fresh fence;
    // an unavailable read never substitutes persisted setup evidence.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Ok(fence) = current_fence(owner, session).await {
                return fence;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(debug)
}

/// These scenarios run long owner-side checks (SQL, map observation, fixture moves) while
/// the test client is not reading the wire. Under CI load that exceeds the idle cadence and
/// ends the session mid-scenario. Liveness is not under test here (`idle_kick` and the
/// connection tests own it), so the probe interval outlasts the 180-second scenario timeout.
const FIELD_SCENARIO_LIVENESS: LivenessPolicy = LivenessPolicy {
    interval: std::time::Duration::from_secs(600),
    missed_limit: 3,
};

const STATIC_ENERGY_START: MovementLocalPosition =
    MovementLocalPosition { x: 32473, y: 32249, floor: 8 };

async fn static_energy_field_step(
    harness: &Harness,
    deps: &Dependencies,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pin: &ChannelContentPin,
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::{STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals};

    deps.initialize(owner).await;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let _simulation_clock = owner.freeze_owner_clock_for_test();
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states.get_mut(&runtime, actor, session).ok_or("field victim")?
            .install_equipped_mana_shield(true);
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice()).execute(&harness.pool).await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(session).await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14],
    ).ok_or("step capabilities")?;
    let (before_revision, before) = owner.observe_vitals(actor, session).await.ok_or("before vitals")?;
    assert!(super::proficiency_select_perk_fixtures::connection(owner, admitted, async |client| {
        let payload = encode_step_intent(StepDirection::East);
        let frame = test_command(1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &payload);
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let frame = read_frame(client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(
                    decode_step_result(result.payload).map_err(debug)?,
                    StepDisposition::Moved,
                );
                break;
            }
        }
        let landed = deps.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position();
        assert_eq!(landed, MovementLocalPosition { x: 32474, ..STATIC_ENERGY_START });
        let (after_revision, after) = owner.observe_vitals(actor, session).await.ok_or("after vitals")?;
        assert!(after.mana < before.mana, "entering the pinned static Energy Field consumes shield mana");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let frame = read_frame(client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_ACTOR_VITALS {
                        assert_eq!((delta.base_revision, delta.new_revision), (before_revision, after_revision));
                        assert_eq!(decode_actor_vitals(delta.payload).map_err(debug)?, after);
                        return TestResult::Ok(());
                    }
                }
            }
        }).await??;
        Ok(())
    }).await?);
    Ok(())
}

async fn field_case(
    admin: String,
    rune: u32,
    count: i64,
    output: u32,
    enabled: bool,
    protection: bool,
    owner_loss: bool,
) -> TestResult {
    field_scenario(
        admin,
        rune,
        count,
        output,
        enabled,
        protection,
        owner_loss,
        Scenario::Ordinary,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn field_scenario(
    admin: String,
    rune: u32,
    count: i64,
    output: u32,
    enabled: bool,
    protection: bool,
    owner_loss: bool,
    scenario: Scenario,
) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "field_runes_wire", true, false).await?;
    harness
        .run_case(async |harness| {
            tokio::time::timeout(
                std::time::Duration::from_secs(180),
                field_scenario_inner(
                    harness, rune, count, output, enabled, protection, owner_loss, scenario,
                ),
            )
            .await
            .map_err(debug)?
        })
        .await
}

#[allow(clippy::too_many_arguments)]
async fn field_scenario_inner(
    harness: &Harness,
    rune: u32,
    count: i64,
    output: u32,
    enabled: bool,
    protection: bool,
    owner_loss: bool,
    scenario: Scenario,
) -> TestResult {
    eprintln!("FIELD-RUNES start rune={rune} scenario={scenario:?}");
    let committed = enabled && !protection;
    let pvp_barrier = matches!(output, 2128 | 2130);
    let safe_fire = output == 2118
        && (owner_loss
            || matches!(
                scenario,
                Scenario::SafeFire | Scenario::SafeFireExpiry | Scenario::Creature | Scenario::ResistedCreature | Scenario::DestroyField | Scenario::ClientFire
            ));
    let player_field = !safe_fire
        && matches!(output, 2118 | 2122 | 105)
        && !matches!(scenario, Scenario::SelfHardcore | Scenario::SelfOpen | Scenario::ElementCreature);
    let harmful = player_field
        && !matches!(
            scenario,
            Scenario::Aged
                | Scenario::NoPvp
                | Scenario::ProtectedTarget
                | Scenario::ProtectedCaster
        );
    let mut creature = None;
    prepare_current_session(harness).await?;
    if player_field || owner_loss {
        harness.seed_pvp_target().await?;
        super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(harness).await?;
    }
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = if equipped(scenario) && scenario != Scenario::EquippedDeadline {
        equipped_generation(world, scenario)?
    } else {
        production_generation_with_pin(world, "content-1")?
    };
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let entry_room = pin.qualified_room();
    let static_energy = if scenario == Scenario::StaticEnergyField {
        let index = native.item_index().ok_or("item index")?;
        let key = "oteryn:item.tibia.i2126";
        let revision = index.revision(key).ok_or("energy field revision")?;
        Some(index.definition_ref("Item", key, revision).ok_or("energy field reference")?)
    } else {
        None
    };
    let map = if static_energy.is_some() {
        field_world_inner(world, 0, false, static_energy, false)?
    } else if scenario == Scenario::DestroyBlocked {
        field_world_inner(world, 0, true, None, false)?
    } else if matches!(scenario, Scenario::PzTick | Scenario::NoPvpTick) {
        field_world(world, if scenario == Scenario::PzTick { 1 } else { 4 })?
    } else if scenario == Scenario::SnowSafeWall {
        field_world_inner(world, 0, false, None, true)?
    } else if protection {
        crate::map::spell_tiles::tests::world()
    } else {
        crate::map::spell_tiles::tests::movement_arena::world()
    };
    let cells = map
        .movement_cells(entry_room.movement_cells())
        .map_err(debug)?;
    // Runtime floors are the negation of the bundle's native floors.
    let start = if static_energy.is_some() {
        STATIC_ENERGY_START
    } else {
        MovementLocalPosition {
            x: if protection { 1 } else { 100 },
            y: if protection { 0 } else { 100 },
            floor: 7,
        }
    };
    let room = entry_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle field room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies =
        Dependencies::with_content(channel_pin.clone(), entry_room.clone(), native.spell_book().clone())?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let caster_lease =
        CharacterLease::new(crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?, 2)
            .map_err(debug)?;
    {
        let mut runtime = dependencies.runtime.lock().await;
        runtime
            .bind_attacker_lease(actor, session, caster_lease)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
    }
    let mut owner = dependencies.owner(harness, &authority);
    // Residual damage is driven explicitly after the wire phase. Hold simulation
    // time still in these cases so SQL latency cannot inject an ambient fire pulse
    // between entry and replay. Movement pacing and SQL keep their real clocks.
    let _simulation_clock = (equipped(scenario)
        || matches!(scenario, Scenario::Death | Scenario::RevokedCaster | Scenario::DepartedCaster))
    .then(|| owner.freeze_owner_clock_for_test());
    owner.emit = |_, line| {
        eprintln!(
            "FIELD-RUNES owner module={} event={} code={:?}",
            line.module, line.event, line.code
        )
    };
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(None, Some(&room));
    owner.movement_cells = (&cells).into();
    if static_energy.is_some() {
        return static_energy_field_step(harness, &dependencies, &owner, &channel_pin).await;
    }
    // Client intents use the same sealed wire frame as the published map;
    // runtime positions above remain physical +z, while Bundle wire uses -z.
    let wire_frame = {
        let runtime = owner.runtime.lock().await;
        owner.wire_position_frame(&runtime).ok_or("field wire frame")?
    };
    let wire_start = wire_frame.project(start).ok_or("project field caster")?;
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            read_field_setup_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // Use the real build writer and reload its durable magic level before USE.
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            read_field_setup_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let target = if player_field || owner_loss {
        let target = super::appearance_change_postgres_fixtures::observer_visibility_tests::initialize(
            &dependencies,
            &owner,
        )
        .await?;
        let mut runtime = dependencies.runtime.lock().await;
        for x in [start.x + 1, start.x + 2] {
            let before = runtime.read_actor_position(target).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    before,
                    MovementLocalPosition {
                        x,
                        y: start.y,
                        floor: start.floor,
                    },
                )
                .map_err(debug)?;
        }
        drop(runtime);
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(101).as_slice()).execute(&harness.pool).await?;
        {
            let runtime = dependencies.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let target_session =
                crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
            let state = states
                .get_mut(&runtime, target, target_session)
                .ok_or("target state")?;
            // These assertions isolate field damage. Unfed actors now regenerate too;
            // keep this fresh fixture's regeneration deadline beyond the 180-second
            // scenario timeout and its 11-second clock advance. Preserve Monk state.
            let monk = state.monk.take();
            crate::spell::actor_conditions::clear_on_lifecycle(state);
            state
                .make_playable(
                    owner
                        .owner_now()
                        .checked_add(3_600_000_000)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
            state.monk = monk;
            if matches!(scenario, Scenario::Death | Scenario::RevokedCaster) {
                // These cases require attribution to a live caster at entry.
                // Seed the exact attack history so they do not race the database's
                // five-second field age cutoff between USE and the victim's STEP.
                state
                    .stage_committed_player_hit_history(
                        actor,
                        session,
                        caster_lease.generation(),
                        owner.owner_now().get(),
                    )
                    .map_err(debug)?;
            }
            if scenario == Scenario::Death {
                state.health = 8;
            }
        }
        Some(target)
    } else {
        None
    };
    if equipped(scenario) {
        let policy = native
            .item_policy_for_source_id(if scenario == Scenario::EquippedDeadline { 22127 } else { 3081 })
            .ok_or("equipment policy")?;
        let definition = &policy.record().production_definition;
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(180).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(181).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid)")
            .bind(id(101).as_slice()).bind(match scenario { Scenario::EquippedWrongSlot | Scenario::EquippedMantraAmmo => 10_i16, Scenario::EquippedDeadline => 1_i16, _ => 7_i16 }).bind(id(180).as_slice()).bind(id(42).as_slice()).bind(id(182).as_slice()).execute(&mut *tx).await?;
        if scenario == Scenario::EquippedPair {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
                .bind(id(183).as_slice()).bind(id(42).as_slice()).bind(&definition.production_key).bind(&definition.revision_ref).bind(id(184).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,8,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(101).as_slice()).bind(id(183).as_slice()).bind(id(42).as_slice()).bind(id(185).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    let mut inventory = vec![(format!("oteryn:item.tibia.i{rune}"), 3)];
    let machete_id = match scenario {
        Scenario::SecretMachete(tool) => tool,
        Scenario::SecretJam(tool) => tool,
        _ => 3308,
    };
    let jam = matches!(scenario, Scenario::SecretJam(_));
    if matches!(output, 2128 | 2130) {
        inventory.push((format!("oteryn:item.tibia.i{machete_id}"), 1));
    }
    if destroy_scenario(scenario) {
        inventory.push(("oteryn:item.tibia.i3148".into(), 3));
    }
    seed_main_backpack(
        harness,
        &inventory
            .iter()
            .map(|(key, count)| (key.as_str(), *count))
            .collect::<Vec<_>>(),
    )
    .await?;
    if jam {
        // Cast, step in, move out and back, then use the tool on command 8.
        super::item_look_fixtures::force_seeded_tool_jam(harness, session, 8, 72).await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,$3,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'field-runes-fixture')")
        .bind(id(42).as_slice()).bind(if matches!(scenario,Scenario::Hardcore|Scenario::SelfHardcore) {3_i16} else if pvp_barrier||scenario==Scenario::SelfOpen||scenario==Scenario::ElementCreature||player_field&&scenario!=Scenario::NoPvp { 2_i16 } else { 1_i16 }).bind(if scenario==Scenario::ProtectedCaster {51_i32} else if scenario==Scenario::ProtectedTarget {20_i32} else if player_field {8_i32}else{20_i32}).execute(&harness.pool).await?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let admissions = FreshAdmissionStore::from_root(harness.root.clone());
    let (current, _) = crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, owner.root)
        .retry_durability("field_runes_current_caster", || admissions.current_session_at(session))
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(if enabled {
            &[4, 6, 11, 15, 18, 22, 30, 91]
        } else {
            &[4, 6, 11, 15, 18, 22, 30]
        })
        .map_err(debug)?
        .selected();
    let before = {
        let runtime = dependencies.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .vitals()
    };
    if scenario == Scenario::ClientFire {
        let key = format!("oteryn:item.tibia.i{rune}");
        let index = native.item_index().ok_or("item index")?;
        let definition = index
            .definition_ref("Item", &key, index.revision(&key).ok_or("rune revision")?)
            .ok_or("Fire Field definition")?;
        c07::exercise(&owner, admitted, definition, start, output, committed).await?;
        let fields: i64 = sqlx::query_scalar(
            "SELECT count(*)
             FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
             WHERE i.definition_production_key=$1",
        )
        .bind(format!("oteryn:item.tibia.i{output}"))
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(fields, i64::from(committed));
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(receipts, i64::from(committed));
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    let fire_clock = (scenario == Scenario::FireExpiry).then(|| {
        let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
        clock.set(owner.owner_now().get().div_ceil(1_000) * 1_000 + 1);
        clock
    });
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, FIELD_SCENARIO_LIVENESS).await;
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(_) => {}
            other => return Err(format!("unexpected connection end: {other:?}").into()),
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let mut map_view = crate::gameplay_transport::world_map::SessionMapView::default();
    let mut map_items = crate::gameplay_transport::item_view::SessionItemView::resume(
        crate::gameplay_transport::connection::SessionContinuity::FRESH.item_view,
    )
    .with_map_view();
    let baseline = owner
        .observe_world_map(actor, &mut map_view, &mut map_items)
        .await
        .ok_or("map baseline")?
        .map_err(debug)?
        .ok_or("map baseline")?;
    let crate::gameplay_transport::world_map::MapUpdate::Snapshot(baseline) = baseline else {
        return Err("map baseline snapshot".into());
    };
    let baseline =
        oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&baseline.payload)
            .map_err(debug)?;
    let map_header = baseline.header;
    let inventory_definition = |id| -> TestResult<std::num::NonZeroU32> {
        let key = format!("oteryn:item.tibia.i{id}");
        let index = native.item_index().ok_or("inventory index")?;
        let revision = index.revision(&key).ok_or("inventory revision")?;
        index
            .definition_ref("Item", &key, revision)
            .ok_or_else(|| "inventory definition".into())
    };
    let rune_definition = inventory_definition(rune)?;
    let machete_definition = inventory_definition(machete_id)?;
    let destroy_definition = inventory_definition(3148)?;
    let cast_position = SpellTargetPosition {
        x: start.x + 1,
        y: start.y,
        floor: wire_start.floor,
    };
    let casting = async {
        // Drop the endpoint on every return, including an early client error.
        // Otherwise join_two can retain that error while the server waits for EOF.
        let mut client = client;
        let mut handle = None;
        let mut field_handle = None;
        let mut machete = None;
        let mut destroy = None;
        let mut saw_map = false;
        loop {
            let bytes = read_frame(&mut client).await.map_err(|error| {
                format!("field rune={rune} enabled={enabled} protection={protection}: {error}")
            })?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            field_handle = field_handle.or(field_handle_from_wire(&envelope, &map_header, start)?);
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    saw_map |= domain.domain_id
                        == oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW;
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        handle = inventory
                            .entries
                            .iter()
                            .find(|item| item.item_definition_ref == rune_definition)
                            .map(|item| item.handle);
                        destroy = inventory
                            .entries
                            .iter()
                            .find(|item| item.item_definition_ref == destroy_definition)
                            .map(|item| item.handle);
                        machete = inventory
                            .entries
                            .iter()
                            .find(|item| item.item_definition_ref == machete_definition)
                            .map(|item| item.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        assert!(
            saw_map,
            "the required map capability has a real bundle baseline"
        );
        if player_field || matches!(scenario, Scenario::SelfHardcore | Scenario::SelfOpen) {
            wait_field_client(&mut client, std::time::Duration::from_secs(10)).await?;
        }
        let intent = UseIntent {
            target: UseTarget::Item(handle.ok_or("rune handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(cast_position),
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let bytes = test_command(
            admitted.continuity.next_command_id,
            COMMAND_TYPE_USE_INTENT,
            &payload,
        );
        client.write_u32(u32::try_from(bytes.len())?).await?;
        client.write_all(&bytes).await?;
        loop {
            let bytes = read_frame(&mut client).await.map_err(|error| {
                format!("field rune={rune} enabled={enabled} protection={protection}: {error}")
            })?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            field_handle = field_handle.or(field_handle_from_wire(&envelope, &map_header, start)?);
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                let disposition = decode_use_result(result.payload).map_err(debug)?;
                assert_eq!(
                    disposition,
                    if protection {
                        UseDisposition::TargetIllegal
                    } else if enabled {
                        UseDisposition::Committed
                    } else {
                        UseDisposition::Rejected
                    },
                    "rune {rune} enabled={enabled} protection={protection}"
                );
                break;
            }
        }
        if committed {
            // Map publication has its own cadence: a command result does not
            // guarantee that the client has received the field's session handle.
            // Await that dependency before cooldown readers can discard its delta.
            if matches!(output, 2128 | 2130 | 10181 | 10182) {
                while field_handle.is_none() {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    // The wait can span idle probes; an unanswered probe ends the session.
                    if envelope.message_type() == MessageType::LivenessProbe {
                        let probe =
                            oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                                .map_err(debug)?;
                        let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0)
                            .map_err(debug)?;
                        client.write_u32(u32::try_from(ack.len())?).await?;
                        client.write_all(&ack).await?;
                        continue;
                    }
                    field_handle = field_handle_from_wire(&envelope, &map_header, start)?;
                }
            }
            let delta = owner
                .observe_world_map(actor, &mut map_view, &mut map_items)
                .await
                .ok_or("map appearance")?
                .map_err(debug)?
                .ok_or("field appearance delta")?;
            let crate::gameplay_transport::world_map::MapUpdate::Delta(delta) = delta else {
                return Err("field appearance must be a delta".into());
            };
            let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                &map_header,
                &delta.payload,
            )
            .map_err(debug)?;
            assert!(
                delta.tiles.iter().any(|tile| tile.position.x == start.x + 1
                    && tile.position.y == start.y
                    && tile.position.floor == start.floor
                    && tile.items.len() > 1),
                "appearance reaches the persistent real map consumer"
            );
            if scenario == Scenario::SafeFireExpiry {
                let reference = inventory_definition(output)?;
                let medium = inventory_definition(2119)?;
                let target = oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: wire_start.x + 1,
                    ..wire_start
                };
                let placed = read_field_tile(&mut client, &map_header, target).await?;
                assert!(placed.iter().any(|item| item.definition
                    == oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference)),
                    "safe Fire Field places regular Fire (2118)");
                {
                    let mut tx = harness.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                    sqlx::query("UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms=1 WHERE source_stage=1")
                        .execute(&mut *tx).await?;
                    tx.commit().await?;
                }
                owner.states.spell_states.lock().await.next_item_deadline_pass_us = 0;
                owner.drain_source_item_deadlines().await;
                let decayed = read_field_tile(&mut client, &map_header, target).await?;
                assert!(decayed.iter().any(|item| item.definition
                    == oteryn_protocol_oteryn::world_map::MapDefinition::Item(medium)),
                    "first-stage expiry publishes medium Fire while the connection is idle");
            }
            if matches!(
                scenario,
                Scenario::Creature | Scenario::ElementCreature | Scenario::ResistedCreature
            ) {
                creature = Some(
                    qualify_creature_entry(
                        &owner,
                        (actor, session),
                        start,
                        output,
                        scenario == Scenario::ResistedCreature,
                    )
                    .await?,
                );
            }
            if matches!(output, 2128 | 2130 | 10181 | 10182) {
                qualify_barrier_consumers(&owner, start, output).await?;
            }
            let projected_id = if scenario == Scenario::SafeFireExpiry { 2119 } else { output };
            let projected = projected_field_count(&owner, actor, projected_id).await?;
            assert_eq!(
                projected, count,
                "the existing map consumer shows every field on the converted bundle floor"
            );
            let lock_before: (String, String) = sqlx::query_as(
                "SELECT pz_block_until::text,revision::text FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert!(crate::gameplay_transport::pvp_live::pz_blocked(
                &*owner.states.spell_states.lock().await,
                actor,
                session,
                owner.owner_now(),
            ));
            client.write_u32(u32::try_from(bytes.len())?).await?;
            client.write_all(&bytes).await?;
            loop {
                let bytes = read_frame(&mut client).await.map_err(|error| {
                    format!("field rune={rune} enabled={enabled} protection={protection}: {error}")
                })?;
                let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                field_handle =
                    field_handle.or(field_handle_from_wire(&envelope, &map_header, start)?);
                assert_ne!(envelope.message_type(), MessageType::ProtocolError);
                if envelope.message_type() == MessageType::CommandResult {
                    // FND-02 §13.2: the retained outcome replays; the family is not called
                    // again, which the single receipt and quantity below prove durably.
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        decode_use_result(result.payload).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    break;
                }
            }
            let lock_after: (String, String) = sqlx::query_as(
                "SELECT pz_block_until::text,revision::text FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(
                lock_after, lock_before,
                "a replay never refreshes the cast block"
            );
        }
        if destroy_scenario(scenario) {
            wait_field_client(&mut client, std::time::Duration::from_secs(2)).await?;
            let eligible = matches!(output, 2135 | 2118);
            let mut first_command = admitted.continuity.next_command_id + 1;
            let probes = if scenario == Scenario::DestroyField {
                vec![
                    (2, start.floor, UseDisposition::TargetIllegal),
                    (6, start.floor, UseDisposition::TargetIllegal),
                    (1, start.floor + 1, UseDisposition::TargetIllegal),
                    (
                        1,
                        start.floor,
                        if eligible {
                            UseDisposition::Committed
                        } else {
                            UseDisposition::TargetIllegal
                        },
                    ),
                ]
            } else {
                // Walk around the static wall; the field remains at x=101.
                move_field_caster(&mut client, first_command, StepDirection::North).await?;
                first_command += 1;
                for _ in 0..if scenario == Scenario::DestroyOffScreen {
                    11
                } else {
                    8
                } {
                    move_field_caster(&mut client, first_command, StepDirection::East).await?;
                    first_command += 1;
                }
                move_field_caster(&mut client, first_command, StepDirection::South).await?;
                first_command += 1;
                let expected = match scenario {
                    Scenario::DestroyFar => UseDisposition::Committed,
                    Scenario::DestroyOffScreen => UseDisposition::TooFar,
                    _ => UseDisposition::TargetIllegal,
                };
                vec![(1, start.floor, expected)]
            };
            let removed = probes
                .iter()
                .any(|(_, _, expected)| *expected == UseDisposition::Committed);
            for (offset, (dx, floor, expected)) in probes.into_iter().enumerate() {
                let command_id = first_command + u64::try_from(offset)?;
                let wire_target = wire_frame.project(MovementLocalPosition {
                    x: start.x + dx,
                    y: start.y,
                    floor,
                }).ok_or("project Destroy Field target")?;
                let destroy_intent = UseIntent {
                    target: UseTarget::Item(destroy.ok_or("Destroy Field handle")?),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: Some(SpellTargetPosition {
                        x: wire_target.x,
                        y: wire_target.y,
                        floor: wire_target.floor,
                    }),
                };
                let command = test_command(
                    command_id,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_item_use_intent(&destroy_intent).map_err(debug)?,
                );
                client.write_u32(u32::try_from(command.len())?).await?;
                client.write_all(&command).await?;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(
                            decode_use_result(result.payload).map_err(debug)?,
                            expected,
                            "Destroy Field dx={dx} floor={floor} output={output}"
                        );
                        break;
                    }
                }
                let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3148'").fetch_one(&harness.pool).await?;
                assert_eq!(
                    quantity,
                    if expected == UseDisposition::Committed {
                        2
                    } else {
                        3
                    },
                    "only a successful removal consumes one charge"
                );
            }
            if scenario == Scenario::DestroyOffScreen {
                for command_id in first_command + 1..first_command + 4 {
                    move_field_caster(&mut client, command_id, StepDirection::West).await?;
                }
            }
            assert_eq!(
                projected_field_count(&owner, actor, output).await?,
                if removed { 0 } else { 1 }
            );
            let remaining: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(
                remaining,
                if removed { 0 } else { 1 },
                "removal changes durable Ground custody"
            );
            client.shutdown().await?;
            return Ok::<_, Box<dyn std::error::Error>>(());
        }
        if committed && !player_field && !owner_loss {
            let projectile_probe = matches!(output, 2128 | 10181);
            if projectile_probe {
                wait_field_client(&mut client, std::time::Duration::from_secs(2)).await?;
                let behind_wall = UseIntent {
                    use_with_position: Some(SpellTargetPosition {
                        x: start.x + 2,
                        y: start.y,
                        floor: wire_start.floor,
                    }),
                    ..intent.clone()
                };
                let probe = test_command(
                    admitted.continuity.next_command_id + 1,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_item_use_intent(&behind_wall).map_err(debug)?,
                );
                client.write_u32(u32::try_from(probe.len())?).await?;
                client.write_all(&probe).await?;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(
                            decode_use_result(result.payload).map_err(debug)?,
                            UseDisposition::TargetIllegal,
                            "the real cast ray cannot cross a live Magic Wall"
                        );
                        break;
                    }
                }
            }
            let step_command =
                admitted.continuity.next_command_id + 1 + u64::from(projectile_probe);
            if matches!(output, 2128 | 10181 | 2130 | 10182) {
                let flags: (bool, bool, bool) = sqlx::query_as(
                    "SELECT blocks_movement,blocks_projectile,immovable_block_solid FROM game_spell_item_lines WHERE operation_kind=1",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(
                    flags,
                    (pvp_barrier, matches!(output, 2128 | 10181), pvp_barrier),
                    "rune {rune} retains its effective barrier flags"
                );
                let duplicate_deadline: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules)",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert!(
                    !duplicate_deadline,
                    "rune {rune} has only its callback's per-instance deadline"
                );
            }
            let before = dependencies
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?;
            if scenario == Scenario::SafeWallLane {
                // The independent STEP probe and the wire server are polled in one task.
                // A server spell-lane permit must not suppress the probe's holder retry.
                crate::durability::DurabilityRoot::with_holder_owner(safe_wall_without_lane(
                    &owner, harness, actor, session,
                ))
                .await?;
            }
            let mut self_interrupted = if scenario == Scenario::SelfHardcore {
                Some(crate::gameplay_transport::field_removal::faults::arm(
                    crate::gameplay_transport::field_removal::faults::PLAYER,
                    false,
                ))
            } else {
                None
            };
            let mut snow_interrupted = (scenario == Scenario::SnowSafeWall).then(|| {
                crate::gameplay_transport::field_removal::faults::arm(
                    crate::gameplay_transport::field_removal::faults::REMOVAL,
                    false,
                )
            });
            let step = test_command(
                step_command,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &encode_step_intent(StepDirection::East),
            );
            client.write_u32(u32::try_from(step.len())?).await?;
            client.write_all(&step).await?;
            loop {
                let bytes = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                field_handle =
                    field_handle.or(field_handle_from_wire(&envelope, &map_header, start)?);
                assert_ne!(envelope.message_type(), MessageType::ProtocolError);
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, step_command);
                    assert_eq!(
                        decode_step_result(result.payload).map_err(debug)?,
                        if pvp_barrier {
                            StepDisposition::Blocked
                        } else {
                            StepDisposition::Moved
                        },
                        "rune {rune}"
                    );
                    break;
                }
            }
            let after = dependencies
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?;
            drop(
                owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("field removal reconciliation")?,
            );
            if let Some(interrupted) = &mut snow_interrupted {
                assert_eq!(interrupted.try_recv(), Ok(()));
                let progress: Option<i64> = sqlx::query_scalar(
                    "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
                )
                .bind(crate::durability::account_achievement::SNOWBUNNY_KEY)
                .fetch_optional(&harness.pool)
                .await?;
                assert_eq!(
                    progress,
                    Some(1),
                    "field recovery retains the committed movement's footprint"
                );
            }
            if scenario == Scenario::SelfHardcore {
                assert_eq!(
                    self_interrupted
                        .as_mut()
                        .ok_or("self hit fault")?
                        .try_recv(),
                    Ok(()),
                    "the self hit also reconciles a rolled back COMMIT"
                );
                assert_eq!(
                    player_health(&owner, actor, session).await?,
                    crate::gameplay_transport::actor_spell::tests::FACTS.max_health - 10,
                    "Hardcore fields hurt their caster through the native HP owner"
                );
            }
            if scenario == Scenario::SelfOpen {
                assert_eq!(
                    player_health(&owner, actor, session).await?,
                    crate::gameplay_transport::actor_spell::tests::FACTS.max_health,
                    "Open PvP fields do not harm their caster"
                );
            }
            if pvp_barrier {
                assert_eq!(after, before);
            } else {
                assert_eq!(after.position().x, start.x + 1);
                assert_eq!(after.position().y, start.y);
                if matches!(output, 10181 | 10182) {
                    let durable_barrier: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1)",
                    )
                    .bind(format!("oteryn:item.tibia.i{output}"))
                    .fetch_one(&harness.pool)
                    .await?;
                    assert!(
                        !durable_barrier,
                        "a completed safe-wall step cannot leave its durable barrier behind"
                    );
                    if scenario == Scenario::SafeWallLane {
                        let removals: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_field_removals r JOIN game_item_instances i USING(item_instance_id) WHERE i.lifecycle=2 AND i.quantity=0",
                        ).fetch_one(&harness.pool).await?;
                        assert_eq!(removals, 1, "the normal STEP retires the wall once");
                        eprintln!("safe-wall STEP refused its detached write and retired the wall under the live lane");
                    }
                }
            }
            if matches!(output, 2128 | 2130) {
                let use_tool = UseIntent {
                    target: if matches!(scenario, Scenario::SecretMachete(_) | Scenario::SecretJam(_)) {
                        UseTarget::ItemByDefinition(machete_definition)
                    } else {
                        UseTarget::Item(machete.ok_or("machete handle")?)
                    },
                    use_with: None,
                    use_with_map_item: Some(
                        oteryn_protocol_oteryn::world_object::MapUseTarget::Item(
                            field_handle.ok_or("wire field handle")?,
                        ),
                    ),
                    use_with_position: None,
                };
                move_field_caster(&mut client, step_command + 1, StepDirection::West).await?;
                move_field_caster(&mut client, step_command + 2, StepDirection::West).await?;
                let far = use_tool.clone();
                let refused = test_command(
                    step_command + 3,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_item_use_intent(&far).map_err(debug)?,
                );
                client.write_u32(u32::try_from(refused.len())?).await?;
                client.write_all(&refused).await?;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(decode_use_result(result.payload).map_err(debug)?, UseDisposition::TargetIllegal,
                            "machete reach is checked before any Item removal");
                        break;
                    }
                }
                move_field_caster(&mut client, step_command + 4, StepDirection::East).await?;
                move_field_caster(&mut client, step_command + 5, StepDirection::East).await?;
                let bytes = test_command(
                    step_command + 6,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_item_use_intent(&use_tool).map_err(debug)?,
                );
                for replay in [false, true] {
                    client.write_u32(u32::try_from(bytes.len())?).await?;
                    client.write_all(&bytes).await?;
                    loop {
                        let frame = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        if envelope.message_type() == MessageType::CommandResult {
                            let result =
                                decode_command_result(envelope.payload()).map_err(debug)?;
                            assert_eq!(
                                decode_use_result(result.payload).map_err(debug)?,
                                if output == 2130 {
                                    UseDisposition::Committed
                                } else {
                                    UseDisposition::TargetIllegal
                                }
                            );
                            if replay {
                                assert_eq!(result.status, CommandStatus::DuplicateReplay);
                            }
                            break;
                        }
                    }
                }
            }
            if jam {
                let timers: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT definition_production_key, duration_millis FROM game_spell_item_temporal_schedules WHERE target_production_key=$1",
                ).bind(format!("oteryn:item.tibia.i{machete_id}")).fetch_all(&harness.pool).await?;
                assert_eq!(timers, [(format!("oteryn:item.tibia.i{}", machete_id + 1), 60_000)]);
                let field: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_item_ground_locations g JOIN game_item_instances i USING (item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i2130' AND i.lifecycle=1)",
                ).fetch_one(&harness.pool).await?;
                assert!(field, "a jam leaves the durable field in place");
            } else if matches!(output, 2128 | 2130) {
                let tool:(i16,i64)=sqlx::query_as("SELECT lifecycle,quantity::bigint FROM game_item_instances WHERE definition_production_key=$1").bind(format!("oteryn:item.tibia.i{machete_id}")).fetch_one(&harness.pool).await?;
                assert_eq!(
                    tool,
                    (1, 1),
                    "a machete removes growth without being consumed"
                );
            }
            let removals: i64 = sqlx::query_scalar("SELECT count(*) FROM game_field_removals")
                .fetch_one(&harness.pool)
                .await?;
            assert_eq!(
                removals,
                i64::from(!jam && matches!(output, 10181 | 10182 | 2130)),
                "safe entry and machete retire the exact barrier once"
            );
        }
        if !jam && matches!(output, 10181 | 10182 | 2130) {
            let delta = owner
                .observe_world_map(actor, &mut map_view, &mut map_items)
                .await
                .ok_or("map retirement")?
                .map_err(debug)?
                .ok_or("field leave delta")?;
            let crate::gameplay_transport::world_map::MapUpdate::Delta(delta) = delta else {
                return Err("field leave must be a delta".into());
            };
            let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                &map_header,
                &delta.payload,
            )
            .map_err(debug)?;
            assert!(
                delta.tiles.iter().any(|tile| tile.position.x == start.x + 1
                    && tile.position.y == start.y
                    && tile.items.len() == 1),
                "durable removal emits the field leave through the existing map delta consumer"
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(
        std::time::Duration::from_secs(if player_field { 90 } else { 30 }),
        async {
            let (served, result) = join_two(serving, casting).await;
            result.map_err(|error| {
                format!("FIELD-RUNES caster rune={rune} scenario={scenario:?}: {error}")
            })?;
            served?;
            // The fixture root has one SQL holder. Finish the caster's wire
            // phase before driving the victim: the caster's vitals cadence
            // reads equipment outside the spell lane and can otherwise make
            // STEP's fresh PvP read unavailable. Ending this wire driver does
            // not end the Game session or its field ownership.
            if player_field && let Some(target) = target {
                if equipped(scenario) {
                    assert!(
                        owner
                            .runtime
                            .lock()
                            .await
                            .player_control_facts(actor, session)
                            .is_ok_and(|facts| facts.control_loss.is_none()),
                        "the field caster remains controlled after its wire phase"
                    );
                }
                drive_player_field(
                    &owner, harness, admitted, target, start, scenario, harmful, output,
                )
                .await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        },
    )
    .await
    .map_err(|error| {
        format!("FIELD-RUNES transport rune={rune} scenario={scenario:?}: {error}")
    })??;
    drop(fire_clock);
    eprintln!("FIELD-RUNES transport complete rune={rune} scenario={scenario:?}");
    if destroy_scenario(scenario)
        || matches!(
            scenario,
            Scenario::GiftOfLife(_)
                | Scenario::FollowTargetGone
                | Scenario::PendingSoulReward
                | Scenario::EntryRecovery { .. }
        )
    {
        return Ok(());
    }
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(receipts, i64::from(committed));
    assert_eq!(quantity, if committed { 2 } else { 3 });
    let locks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND logout_block_until>clock_timestamp() AND pz_block_until>clock_timestamp() AND skull=0 AND white_skull_until IS NULL",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        locks,
        i64::from(
            committed
                && (!harmful || matches!(scenario, Scenario::Hardcore | Scenario::DepartedCaster))
        ),
        "a cast holds PZ without granting a skull"
    );
    if !committed {
        let runtime = dependencies.runtime.lock().await;
        assert_eq!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .vitals(),
            before
        );
    }
    // Reload durable Ground custody independently of the runtime's physical installation.
    let ground: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_spell_item_lines l USING(item_instance_id) WHERE l.transaction_id IN(SELECT transaction_id FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid)")
        .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
    let remaining_count = if committed && !jam && matches!(output, 10181 | 10182 | 2130) {
        0
    } else {
        count
    };
    assert_eq!(ground, remaining_count, "rune {rune}");
    if committed {
        let expected_on_ground = if scenario == Scenario::SafeFireExpiry { 2119 } else { output };
        let outputs: Vec<String> = sqlx::query_scalar("SELECT i.definition_production_key FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) ORDER BY g.stack_ordinal LIMIT 20")
            .fetch_all(&harness.pool).await?;
        assert_eq!(outputs.len(), usize::try_from(remaining_count)?);
        assert!(
            outputs
                .iter()
                .all(|key| key == &format!("oteryn:item.tibia.i{expected_on_ground}")),
            "rune {rune}: {outputs:?}"
        );
        let origins: i64 = sqlx::query_scalar("SELECT count(*) FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id) WHERE r.character_id=encode($1,'hex')::uuid AND l.operation_kind=1 AND r.caster_lease_generation=2")
            .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(origins, count, "every field retains its caster");
        let timed: i64 = sqlx::query_scalar("SELECT count(DISTINCT l.item_instance_id) FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id) LEFT JOIN game_spell_field_temporal_schedules s ON s.item_instance_id=l.item_instance_id AND s.source_transaction_id=l.transaction_id WHERE l.operation_kind=1 AND (l.expires_at_unix_ms>r.occurred_at_unix_ms OR s.expires_at_unix_ms>r.occurred_at_unix_ms)")
            .fetch_one(&harness.pool).await?;
        assert_eq!(timed, count, "every field has a bounded lifetime");
        if matches!(output, 2128 | 10181 | 2130 | 10182) {
            let expected = if matches!(output, 2128 | 10181) {
                (16_000_i64, 24_000_i64)
            } else {
                // Global's variable 30–60 s duration is the accepted projection
                // (WORLDINT0-RL-11), despite the pinned OTS Lua's fixed 30 s.
                (30_000_i64, 60_000_i64)
            };
            let duration: i64 = sqlx::query_scalar(
                "SELECT l.expires_at_unix_ms-r.occurred_at_unix_ms FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id) WHERE l.operation_kind=1 AND r.character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert!(
                (expected.0..=expected.1).contains(&duration),
                "rune {rune} duration={duration}"
            );
            assert_eq!(duration % 1_000, 0);
        }
        if owner_loss {
            qualify_safe_field_after_owner_loss(
                &owner,
                harness,
                admitted,
                actor,
                target.ok_or("recovery peer")?,
            )
            .await?;
        }
        let projection_actor = if owner_loss {
            qualify_field_restart(&mut owner, harness).await?
        } else {
            actor
        };
        // Test-only clock provisioning. The production owner still performs every
        // transform, terminal removal and receipt write using its original schedule.
        let mut aging = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *aging)
            .await?;
        sqlx::query("UPDATE game_spell_item_lines SET expires_at_unix_ms=1 WHERE operation_kind=1 AND expires_at_unix_ms IS NOT NULL")
            .execute(&mut *aging).await?;
        sqlx::query(
            "UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms=source_stage+1",
        )
        .execute(&mut *aging)
        .await?;
        aging.commit().await?;
        // Aging is fixture time provisioning, so make the next real owner pass
        // due as well; the serving connection may just have polled the clock.
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_spell_item_lines l USING(item_instance_id) WHERE l.operation_kind=1")
            .fetch_one(&harness.pool).await?;
        assert_eq!(remaining, 0, "rune {rune} decays to nothing");
        let retired: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances i JOIN game_spell_item_lines l USING(item_instance_id) WHERE l.operation_kind=1 AND i.lifecycle=2 AND i.quantity=0")
            .fetch_one(&harness.pool).await?;
        assert_eq!(retired, count, "rune {rune} expires through the Item owner");
        assert_eq!(
            projected_field_count(&owner, projection_actor, expected_on_ground).await?,
            0,
            "the cached map drops expired or removed fields"
        );
        if remaining_count > 0 && !owner_loss {
            let delta = owner
                .observe_world_map(actor, &mut map_view, &mut map_items)
                .await
                .ok_or("expiry map consumer")?
                .map_err(debug)?
                .ok_or("expiry leave delta")?;
            let crate::gameplay_transport::world_map::MapUpdate::Delta(delta) = delta else {
                return Err("expiry leave must be a delta".into());
            };
            let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                &map_header,
                &delta.payload,
            )
            .map_err(debug)?;
            let original_tile = baseline
                .tiles
                .iter()
                .find(|tile| {
                    tile.position.x == cast_position.x
                        && tile.position.y == cast_position.y
                        && tile.position.floor == start.floor
                })
                .ok_or("cast tile in baseline")?;
            assert!(
                delta.tiles.iter().any(|tile| tile.position == original_tile.position
                    && tile.items.len() == original_tile.items.len()),
                "expiry invalidates the cache and sends a leave on the converted floor"
            );
        }
        if let Some(creature) = creature
            && scenario != Scenario::ResistedCreature
        {
            qualify_creature_residual(&owner, (actor, session), creature, output).await?;
        }
        if player_field
            && scenario != Scenario::Death
            && let Some(target) = target
        {
            let target_session =
                crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
            let before = player_health(&owner, target, target_session).await?;
            // Eleven seconds from application, not eleven seconds plus all the
            // SQL/map work above. Poison's third pulse is due at twelve seconds;
            // CI load must not silently turn this two-pulse assertion into three.
            let started_at = {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states
                    .get(&runtime, target, target_session)
                    .ok_or("player state")?;
                let field = state
                    .owned_conditions()
                    .instances()
                    .iter()
                    .find(|condition| {
                        condition
                            .provenance()
                            .source
                            .as_deref()
                            .is_some_and(|source| source.starts_with("player:field:"))
                    });
                if scenario == Scenario::WorldProtectionTick {
                    assert!(field.is_some(), "the initial hit installs a delayed PvP condition");
                }
                field.map_or(owner.owner_now().get(), |condition| condition.started_at())
            };
            let periodic_now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                started_at.div_ceil(1_000) * 1_000,
            )
            .checked_add(11_000_000)
            .map_err(debug)?;
            if let Scenario::PeriodicContended(lock) = scenario {
                qualify_periodic_contention(
                    &owner,
                    &harness.pool,
                    lock,
                    actor,
                    (target, target_session),
                    periodic_now,
                )
                .await?;
            }
            let mut interrupted = if matches!(
                scenario,
                Scenario::PeriodicRollback
                    | Scenario::PeriodicCommit
                    | Scenario::PeriodicPermissionChange
                    | Scenario::EquippedBusyLane
                    | Scenario::EquippedRollback
                    | Scenario::EquippedCommit
            ) {
                Some(crate::gameplay_transport::field_removal::faults::arm(
                    crate::gameplay_transport::field_removal::faults::PLAYER,
                    matches!(
                        scenario,
                        Scenario::PeriodicCommit | Scenario::EquippedCommit
                    ),
                ))
            } else {
                None
            };
            if scenario == Scenario::WorldProtectionTick {
                // The fixture rewrites its otherwise immutable policy row to isolate the
                // threshold change. Production reads the same policy through its World guard.
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role = replica")
                    .execute(&mut *tx)
                    .await?;
                let changed = sqlx::query(
                    "UPDATE game_spell_field_world_policies SET protection_level=51 \
                     WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-1'",
                )
                .bind(id(42).as_slice())
                .execute(&mut *tx)
                .await?;
                assert_eq!(changed.rows_affected(), 1);
                tx.commit().await?;
            }
            eprintln!("FIELD-RUNES periodic begin {scenario:?}");
            let tick = owner
                .tick_spell_periodic_at(target, target_session, periodic_now)
                .await;
            eprintln!("FIELD-RUNES periodic returned {scenario:?}");
            if scenario == Scenario::PeriodicPermissionChange {
                // Change exactly the current source liveness at the retained
                // successor boundary. The original transaction rolled back;
                // its historical lineage must neither grant damage nor keep
                // the channel lane occupied after reconciliation.
                let source = owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .actors
                    .iter()
                    .find(|(_, held, _)| *held == session)
                    .map(|(actor, _, _)| *actor)
                    .ok_or("source actor")?;
                owner
                    .runtime
                    .lock()
                    .await
                    .record_control_loss(
                        source,
                        session,
                        oteryn_gameplay_entities::ControlLossMark {
                            epoch: 1,
                            grace_deadline: i64::MAX,
                        },
                    )
                    .map_err(debug)?;
            }
            if scenario == Scenario::EquippedBusyLane {
                use crate::gameplay_transport::actor_spell::player_field::FIELD_RESTAGE_BUSY_LANE;

                let before = protective_field_writes(harness).await?;
                assert_eq!(before, (1, 1, 1, 1, Some(1)), "rolled back pulse leaves only the entry hit");
                drop(FIELD_RESTAGE_BUSY_LANE.scope((), owner.optional_spell_lane_permit()).await);
                assert_eq!(
                    protective_field_writes(harness).await?,
                    before,
                    "detached restage cannot write a charge, field cycle, or PvP harm without a live lane",
                );
            }
            drop(
                owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("periodic reconciliation")?,
            );
            eprintln!("FIELD-RUNES reconciliation returned {scenario:?}");
            if let Some(reached) = interrupted.as_mut() {
                assert_eq!(reached.try_recv(), Ok(()));
            }
            let residual = harmful
                && scenario != Scenario::EquippedPair
                && field_residual_ticks(output) > 0
                && !matches!(
                    scenario,
                    Scenario::PzTick
                        | Scenario::NoPvpTick
                        | Scenario::PeriodicPermissionChange
                        | Scenario::WorldProtectionTick
                );
            if residual && interrupted.is_none() {
                assert!(
                    tick.is_some(),
                    "the real periodic owner consumes the residual condition after decay"
                );
            }
            assert_eq!(
                player_health(&owner, target, target_session).await?,
                before
                    - if matches!(
                        scenario,
                        Scenario::Aged | Scenario::RevokedCaster | Scenario::DepartedCaster
                    ) {
                        10
                    } else if residual {
                        (1..=field_residual_ticks(output))
                            .map(|ordinal| equipped_hit(scenario, output, ordinal))
                            .sum()
                    } else {
                        0
                    }
            );
            let harm:(i64,i64)=sqlx::query_as("SELECT count(*),COALESCE(sum(damage),0)::bigint FROM game_character_pvp_harm WHERE octet_length(field_occurrence)=32").fetch_one(&harness.pool).await?;
            assert_eq!(
                harm,
                if scenario == Scenario::DepartedCaster {
                    (0, 0)
                } else if scenario == Scenario::RevokedCaster {
                    (1, i64::from(equipped_hit(scenario, output, 0)))
                } else if residual {
                    let ticks = i64::from(field_residual_ticks(output));
                    (
                        1 + ticks,
                        (0..=field_residual_ticks(output))
                            .map(|ordinal| i64::from(equipped_hit(scenario, output, ordinal)))
                            .sum(),
                    )
                } else if harmful {
                    (1, i64::from(equipped_hit(scenario, output, 0)))
                } else {
                    (0, 0)
                },
                "only legal entry and residual ticks have distinct durable occurrences"
            );
            if scenario == Scenario::FireExpiry {
                assert_idle_fire_expiry(&owner, target, target_session, started_at).await?;
            }
        }
    }
    if equipped(scenario) {
        let (lifecycle, charges, writes): (i16, Option<i32>, i64) = sqlx::query_as("SELECT i.lifecycle,t.charges,(SELECT count(*) FROM game_item_timed_state_writes w WHERE w.item_instance_id=i.item_instance_id) FROM game_item_instances i LEFT JOIN game_item_timed_states t USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid").bind(id(180).as_slice()).fetch_one(&harness.pool).await?;
        let spent = if matches!(
            scenario,
            Scenario::EquippedWrongSlot | Scenario::EquippedMantraAmmo | Scenario::EquippedDeadline
        ) {
            0
        } else if matches!(
            scenario,
            Scenario::EquippedLastCharge | Scenario::EquippedPair
        ) {
            1
        } else {
            1 + field_residual_ticks(output)
        };
        assert_eq!(
            writes,
            i64::from(spent),
            "each applied field pulse consumes exactly one durable charge, including after unknown COMMIT"
        );
        if matches!(scenario, Scenario::EquippedLastCharge | Scenario::EquippedBusyLane) {
            assert_eq!(lifecycle, 2, "the last charge retires its real Item");
        } else {
            assert_eq!(lifecycle, 1);
            assert_eq!(
                charges,
                if spent == 0 {
                    None
                } else {
                    Some(5 - i32::try_from(spent)?)
                }
            );
        }
    }
    if scenario == Scenario::EquippedBusyLane {
        let (charges, cycles, harms, lifecycle, _) = protective_field_writes(harness).await?;
        assert_eq!((charges, cycles, harms, lifecycle), (2, 2, 2, 2));
        eprintln!("field restage refused detached writes and then spent exactly one charge under the live lane");
    }
    if scenario == Scenario::EquippedPair {
        let charges: i32=sqlx::query_scalar("SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(183).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            charges, 4,
            "both charged protectors spend once in the same zero-HP hit"
        );
    }
    if scenario == Scenario::Equipped && output == 2118 {
        // A genuine held protective Item and current victim fence are insufficient:
        // the charge also needs this transaction's own cycle, not a past receipt.
        let victim_session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
        let fence = read_field_setup_fence(&owner, victim_session)
            .await?
            .item_fence();
        let permit = owner.optional_spell_lane_permit().await.ok_or("proof permit")?;
        let target_actor = target.ok_or("proof victim")?;
        let position = owner
            .runtime
            .lock()
            .await
            .read_actor_position(target_actor)
            .map_err(debug)?
            .position();
        let address = {
            let runtime = owner.runtime.lock().await;
            crate::durability::spell_items_abi::SpellGroundTarget::for_native_tile_read(
                &room, &runtime, position,
            )
            .map_err(debug)?
        };
        let stale:Vec<u8>=sqlx::query_scalar("SELECT occurrence FROM game_player_field_cycles WHERE victim=encode($1,'hex')::uuid ORDER BY occurred_at LIMIT 1").bind(id(101).as_slice()).fetch_one(&harness.pool).await?;
        let stale: [u8; 32] = stale.try_into().map_err(|_| "cycle bytes")?;
        let charges_before:i32=sqlx::query_scalar("SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(180).as_slice()).fetch_one(&harness.pool).await?;
        for cycle in [stale, [0; 32]] {
            let mut tx = crate::durability::item_mint_audit::Type2Transaction::open(
                harness.pool.begin().await?,
            )
            .await?;
            let read=crate::durability::spell_item_transaction::read_standing_player_tile_in_transaction(&mut tx,&permit,owner.root,owner.character,owner.holder,&fence,native.source_digest(),&address).await.map_err(debug)?;
            let write = read.authorize_write(&mut tx, &permit, owner.root).await.map_err(debug)?;
            assert_eq!(
                owner
                    .equipped_field_damage(
                        &mut tx,
                        &write,
                        oteryn_gameplay_domain::domain::condition::DotElement::Fire,
                        10,
                        false,
                        cycle
                    )
                    .await?,
                5
            );
            let error = tx
                .into_inner()
                .commit()
                .await
                .expect_err("a charge cannot reuse a stale or absent field cycle");
            assert!(
                error.as_database_error().is_some_and(|error| matches!(
                    error.code().as_deref(),
                    Some("23514" | "23503")
                ))
            );
            let after:i32=sqlx::query_scalar("SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(180).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(
                after, charges_before,
                "rejected proof rolls back the timed Item write"
            );
        }
    }
    Ok(())
}

async fn read_field_tile(
    client: &mut tokio::io::DuplexStream,
    header: &oteryn_protocol_oteryn::world_map::MapViewHeader,
    target: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> TestResult<Vec<oteryn_protocol_oteryn::world_map::MapItem>> {
    use oteryn_protocol_oteryn::world_map::{STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_delta};

    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
            let delta = decode_world_map_delta(header, delta.payload).map_err(debug)?;
            if let Some(tile) = delta.tiles.into_iter().find(|tile| tile.position == target) {
                return Ok(tile.items);
            }
        }
    }
}

fn field_handle_from_wire(
    envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
    header: &oteryn_protocol_oteryn::world_map::MapViewHeader,
    start: MovementLocalPosition,
) -> TestResult<Option<std::num::NonZeroU64>> {
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
    if delta.domain_id != oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
        return Ok(None);
    }
    let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(header, delta.payload)
        .map_err(debug)?;
    Ok(delta
        .tiles
        .iter()
        .find(|tile| tile.position.x == start.x + 1 && tile.position.y == start.y)
        .and_then(|tile| {
            tile.items.iter().find_map(|item| match item.origin {
                oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => Some(handle),
                _ => None,
            })
        }))
}

// Move through dispatch so each step publishes its map cursor. Directly committing two
// fixture moves can race the visibility cadence: a two-tile jump needs a map snapshot,
// which the live connection cannot send, so it disconnects before the machete command.
async fn move_field_caster(
    client: &mut tokio::io::DuplexStream,
    command_id: u64,
    direction: StepDirection,
) -> TestResult {
    let command = test_command(
        command_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(direction),
    );
    client.write_u32(u32::try_from(command.len())?).await?;
    client.write_all(&command).await?;
    let mut moved = false;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(
                decode_step_result(result.payload).map_err(debug)?,
                StepDisposition::Moved
            );
            moved = true;
        }
        // The result precedes moved_step_frames. Require its real map delta before
        // sending another move, independently of the periodic visibility timer.
        if moved && envelope.message_type() == MessageType::StateDelta {
            let delta =
                oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                return Ok(());
            }
        }
    }
}

fn field_world(
    world: crate::foundation::WorldId,
    zone: u32,
) -> TestResult<crate::map::boot::BundleWorld> {
    field_world_inner(world, zone, false, None, false)
}

fn field_world_inner(
    world: crate::foundation::WorldId,
    zone: u32,
    wall: bool,
    static_energy: Option<std::num::NonZeroU32>,
    snow: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{
        sector::{Attrs, Item, Tile},
        writer::{
            self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
            TerrainKind,
        },
    };
    let (sx, sy, floor, size) = if static_energy.is_some() {
        (1014, 1007, -8, 32)
    } else {
        (3, 3, -7, 16)
    };
    let (min_x, min_y) = (sx * 32, sy * 32);
    let mut manifest = Manifest {
        subareas: Default::default(),
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "field-runes-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x,
            min_y,
            max_x: min_x + size,
            max_y: min_y + size,
            floors: vec![floor],
        },
        palette: vec![
            PaletteEntry {
                family: Family::Terrain,
                key: "oteryn:item.tibia.i100".into(),
                id: 0,
                terrain: Some(Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(true),
                    ground_speed: Some(150),
                    blocks_projectile: None,
                }),
            },
            PaletteEntry {
                family: Family::Terrain,
                key: "oteryn:item.tibia.i1100".into(),
                id: 1,
                terrain: Some(Terrain {
                    kind: TerrainKind::Wall,
                    walkable: None,
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            },
        ],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    if let Some(reference) = static_energy {
        manifest.palette[0].key = "oteryn:item.tibia.i410".into();
        if let Some(terrain) = &mut manifest.palette[0].terrain {
            terrain.ground_speed = Some(100);
        }
        manifest.palette.push(PaletteEntry {
            family: Family::Item,
            key: "oteryn:item.tibia.i2126".into(),
            id: reference.get() - 1,
            terrain: Some(Terrain {
                kind: TerrainKind::Field,
                walkable: Some(true),
                ground_speed: None,
                blocks_projectile: None,
            }),
        });
    }
    if snow {
        for appearance in [799_u16, 6594] {
            manifest.palette.push(PaletteEntry {
                family: Family::Terrain,
                key: format!("oteryn:terrain.tibia.i{appearance}"),
                id: u32::from(appearance),
                terrain: manifest.palette[0].terrain.clone(),
            });
        }
    }
    let mut tiles = Vec::new();
    for y in min_y..min_y + size {
        for x in min_x..min_x + size {
            tiles.push(Tile {
                x,
                y,
                flags: if (x, y) == (101, 98) { zone } else { 0 },
                house: 0,
                zones: vec![],
                items: vec![Item {
                    palette: if snow && (x, y) == (100, 100) {
                        2
                    } else if wall && (x, y) == (104, 100) {
                        1
                    } else {
                        0
                    },
                    depth: 0,
                    attrs: Attrs::default(),
                }],
            });
            if static_energy.is_some() && (x, y) == (32474, 32249) {
                tiles.last_mut().ok_or("destination tile")?.items.push(Item {
                    palette: 2, depth: 0, attrs: Attrs::default(),
                });
            }
        }
    }
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor,
            sx,
            sy,
            tiles,
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let pins = crate::map::BundlePins {
        digest: oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest,
        project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
        world_schema_version: "world-schema-1".into(),
        content_revision: "rev-1".into(),
        production: false,
    };
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: if static_energy.is_some() { 32473 } else { 100 },
                y: if static_energy.is_some() { 32249 } else { 100 },
                floor,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            (key == "oteryn:item.tibia.i2126").then_some(crate::map::facts::ItemDefinition {
                reference: static_energy?, solid: Some(false), blocks_projectile: false, pickupable: false, door: false,
            })
        },
    )
    .map_err(debug)
}

async fn qualify_periodic_contention(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    lock: &'static str,
    actor: crate::foundation::ExactActorRef,
    (target, target_session): (
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    ),
    periodic_now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> TestResult {
    let mut blocker = pool.begin().await?;
    sqlx::query(sqlx::AssertSqlSafe(lock))
        .execute(&mut *blocker)
        .await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let mut tick =
        std::pin::pin!(owner.tick_spell_periodic_at(target, target_session, periodic_now));
    let finished = tokio::select! {
        result = &mut tick => {
            assert!(result.is_none(), "a blocked cycle cannot publish");
            true
        }
        result = async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))",
                ).bind(blocker_pid).fetch_one(pool).await?;
                if waiting { break Ok::<_, sqlx::Error>(()); }
                tokio::task::yield_now().await;
            }
        } => { result?; false }
    };
    let (position, finished) = if finished {
        (owner.observe_actor_position(actor).await, true)
    } else {
        let observe = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            owner.observe_actor_position(actor),
        );
        tokio::select! {
            result = observe => (result.ok().flatten(), false),
            result = &mut tick => {
                assert!(result.is_none(), "a blocked cycle cannot publish");
                (owner.observe_actor_position(actor).await, true)
            }
        }
    };
    assert!(
        position.is_some(),
        "peer position waits on periodic SQL: {lock}"
    );
    // Let the blocked pass return its holder before retrying the same due tick.
    if !finished {
        assert!(tick.await.is_none(), "a blocked cycle cannot publish");
    }
    blocker.rollback().await?;
    // A pass abandoned at its deadline retires the holder; the next cadence needs it again.
    owner.root.await_ready().await?;
    Ok(())
}

async fn qualify_creature_entry(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    caster: (
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    ),
    start: MovementLocalPosition,
    output: u32,
    resisted: bool,
) -> TestResult<crate::foundation::ExactActorRef> {
    let definition = if resisted {
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_monster_ai_pass_us = u64::MAX;
        "oteryn:creature.fire_elemental"
    } else {
        "oteryn:creature.cyclops"
    };
    let creature = {
        let mut runtime = owner.runtime.lock().await;
        let native = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("native content")?;
        // Keep damage/replay observations deterministic across the Forge population tick.
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == definition)
            .ok_or("target creature policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                vec![policy],
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(policies)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        runtime
            .realize_native_qualification_spawn(
                pin,
                definition,
                MovementLocalPosition {
                    x: start.x + 1,
                    y: start.y + 1,
                    ..start
                },
            )
            .map_err(debug)?
            .actor
    };
    step_creature_on_field(
        owner,
        creature,
        crate::movement::CardinalStep::North,
        resisted.then_some(caster),
    )
    .await?;
    if !resisted {
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_monster_ai_pass_us = 0;
        owner.drain_monster_melee().await;
    }
    let snapshot = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(creature)
        .map_err(debug)?;
    assert_eq!(
        snapshot.health,
        snapshot.maximum_health
            - if resisted {
                0
            } else {
                field_creature_hit(output, 0)
            },
        "the real creature entry owner applies its source mitigation and elemental resistance"
    );
    assert!(
        !snapshot.state.conditions.instances().is_empty(),
        "Global fire, energy and poison retain residual segments after entry"
    );
    assert!(
        owner
            .combat_lock_fact(caster.0, caster.1)
            .await
            .pve_in_fight_until
            .is_some()
    );
    step_creature_on_field(owner, creature, crate::movement::CardinalStep::South, None).await?;
    Ok(creature)
}

async fn step_creature_on_field(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    creature: crate::foundation::ExactActorRef,
    direction: crate::movement::CardinalStep,
    credit: Option<(
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    )>,
) -> TestResult {
    use crate::durability::spell_item_transaction::{
        assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
    };
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("creature field lane")?;
    let names = if credit.is_some() {
        Some(
            owner
                .read_native_health_names(&permit)
                .await
                .map_err(debug)?,
        )
    } else {
        None
    };
    let mut runtime = owner.runtime.lock().await;
    let names = names
        .map(|names| owner.seal_native_health_names(&runtime, names))
        .transpose()
        .map_err(debug)?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let room = owner
        .rooms()
        .gate_field_step_ingress()
        .ok_or("field room")?;
    let pass = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()) {
                Ok(pass) => break Ok(pass),
                Err(crate::durability::DurabilityError::RootNotReady) => {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await
                }
                Err(error) => break Err(debug(error)),
            }
        }
    })
    .await
    .map_err(debug)??;
    let mut context = (owner, &mut *runtime, &permit, names.as_ref());
    pass.run_with_context(&mut context, |holder, deadline, context| {
        Box::pin(async move {
            let (owner, runtime, permit, names) = context;
            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
            let binding = runtime.binding();
            let authority = assert_spell_item_scope_in_transaction(
                &mut tx,
                permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let objects = owner.door.lock().await;
            let mut map = crate::movement::monster_map::CurrentMonsterMap::new(
                &mut tx, &authority, runtime, room, &objects, native,
            );
            let before = runtime
                .read_actor_position(creature)
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let (dx, dy) = direction.delta();
            let at = before.position();
            let destination = MovementLocalPosition {
                x: at.x + dx,
                y: at.y + dy,
                ..at
            };
            assert_eq!(map.read(runtime, destination).await, Some(true));
            assert!(map.validate_transaction(runtime).await);
            if direction == crate::movement::CardinalStep::North {
                assert_eq!(
                    map.view().field_path_cost(destination, [false; 3]),
                    Some(180),
                    "the current path consumer observes the real harmful field surcharge"
                );
                assert_eq!(
                    map.view().field_path_cost(destination, [true; 3]),
                    Some(0),
                    "a profile that walks on fire pays no field surcharge"
                );
            }

            map.view()
                .step(runtime, room.movement_cells(), creature, before, direction)
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            if let (Some((caster, session)), Some(names)) = (credit, names) {
                let mut states = owner.states.spell_states.lock().await;
                let mut attack = owner.states.attack.lock().await;
                // Isolate combat credit from the preceding rune cast.
                *attack = Default::default();
                let now = owner.owner_now();
                assert_eq!(attack.in_fight_until(caster, session, now), None);
                owner
                    .tick_creature_fields(
                        &mut map,
                        runtime,
                        &mut states,
                        &mut attack,
                        native,
                        now.get(),
                        names,
                    )
                    .await?;
                assert!(attack.in_fight_until(caster, session, now).is_some());
            }
            drop(map);
            tx.rollback().await?;
            Ok(())
        })
    })
    .await
    .map_err(debug)
}

async fn qualify_creature_residual(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    (caster, session): (
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    ),
    creature: crate::foundation::ExactActorRef,
    output: u32,
) -> TestResult {
    let (before, periodic_now) = {
        let snapshot = owner
            .runtime
            .lock()
            .await
            .companion_snapshot(creature)
            .map_err(debug)?;
        let started_at = snapshot
            .state
            .conditions
            .instances()
            .iter()
            .find(|condition| {
                condition.provenance().source_kind
                    == oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::Field
            })
            .ok_or("creature field condition")?
            .started_at();
        // Match the player's eleven-second residual window, independent of
        // real time spent projecting and expiring the durable field.
        let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            started_at.div_ceil(1_000) * 1_000,
        )
        .checked_add(11_000_000)
        .map_err(debug)?;
        (snapshot.health, now)
    };
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_monster_ai_pass_us = 0;
    let before_fight = owner
        .combat_lock_fact(caster, session)
        .await
        .pve_in_fight_until;
    owner.drain_monster_melee_at(periodic_now).await;
    let after = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(creature)
        .map_err(debug)?
        .health;
    assert_eq!(
        after,
        before - field_creature_hit(output, 1) * i64::from(field_residual_ticks(output)),
        "the real periodic creature owner consumes residual damage after the durable field decays"
    );
    assert!(
        owner
            .combat_lock_fact(caster, session)
            .await
            .pve_in_fight_until
            > before_fight,
        "residual damage extends the caster's combat deadline"
    );
    Ok(())
}

async fn projected_field_count(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    source_id: u32,
) -> TestResult<i64> {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let policy = native
        .item_policy_for_source_id(source_id)
        .ok_or("field policy")?;
    let index = native.item_index().ok_or("item index")?;
    let reference = index
        .definition_ref(
            "Item",
            &policy.record().production_definition.production_key,
            &policy.record().production_definition.revision_ref,
        )
        .ok_or("field definition")?;
    let mut map = crate::gameplay_transport::world_map::SessionMapView::default();
    let mut items = crate::gameplay_transport::item_view::SessionItemView::resume(
        crate::gameplay_transport::connection::SessionContinuity::FRESH.item_view,
    )
    .with_map_view();
    let update = owner
        .observe_world_map(actor, &mut map, &mut items)
        .await
        .ok_or("map consumer unavailable")?
        .map_err(debug)?
        .ok_or("map snapshot")?;
    let crate::gameplay_transport::world_map::MapUpdate::Snapshot(snapshot) = update else {
        return Err("expected fresh snapshot".into());
    };
    let snapshot = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(debug)?;
    let mut count = 0;
    for tile in snapshot.tiles {
        for item in tile.items {
            if item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference)
            {
                assert_eq!(
                    tile.position.floor, 7,
                    "the map snapshot publishes the Global floor"
                );
                count += 1;
            }
        }
    }
    Ok(count)
}

async fn qualify_safe_field_after_owner_loss(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    creator: crate::foundation::ExactActorRef,
    peer: crate::foundation::ExactActorRef,
) -> TestResult {
    assert_eq!(
        owner
            .commit_control_loss(
                admitted.game_session_id,
                creator,
                admitted.controller.ok_or("creator controller")?
            )
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
    let health = player_health(owner, peer, session).await?;
    for (stage, definition, direction) in [
        (None, 2118, StepDirection::West),
        (Some(1), 2119, StepDirection::South),
        (Some(2), 2120, StepDirection::South),
    ] {
        if let Some(stage) = stage {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms=source_stage+1 WHERE source_stage=$1").bind(stage).execute(&mut *tx).await?;
            tx.commit().await?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .next_item_deadline_pass_us = 0;
            owner.drain_source_item_deadlines().await;
        }
        assert_eq!(
            projected_field_count(owner, peer, definition).await?,
            1,
            "the real map consumer follows the original field's transform chain"
        );
        let (entry, _) = owner
            .ordinary_paced_step(peer, session, direction, None, None)
            .await;
        assert_eq!(
            entry.disposition,
            StepDisposition::Moved,
            "safe field phase {definition} remains traversable without its creator"
        );
        assert_eq!(player_health(owner, peer, session).await?, health);
        let (leave, _) = owner
            .ordinary_paced_step(peer, session, StepDirection::North, None, None)
            .await;
        assert_eq!(leave.disposition, StepDisposition::Moved);
    }
    let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(
        harm, 0,
        "safe decay phases never become player damage or attribution"
    );
    Ok(())
}

async fn wait_field_client(
    client: &mut tokio::io::DuplexStream,
    duration: std::time::Duration,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        let frame = match tokio::time::timeout_at(deadline, read_frame(client)).await {
            Ok(frame) => frame?,
            Err(_) => return Ok(()),
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            let probe =
                oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload()).map_err(debug)?;
            let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0).map_err(debug)?;
            client.write_u32(u32::try_from(ack.len())?).await?;
            client.write_all(&ack).await?;
        }
    }
}

async fn assert_idle_fire_expiry(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    started_at: u64,
) -> TestResult {
    use crate::domain::condition::{ConflictKey, DotElement};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    // Tibia Fandom, Fire Field Rune: 10 damage over 7 turns, every 9 seconds.
    // The earlier eleven-second owner turn already dispatched the first pulse.
    const FIRE_INTERVAL_US: u64 = 9_000_000;
    const FIRE_PULSES: u64 = 7;
    assert_eq!(
        started_at % 1_000,
        1,
        "the field must start between milliseconds"
    );
    for ordinal in 2..FIRE_PULSES {
        let at = started_at + ordinal * FIRE_INTERVAL_US + 1_000;
        assert!(
            owner
                .tick_spell_periodic_at(actor, session, SemanticTimeMicros::from_micros(at))
                .await
                .is_some()
        );
    }

    let deadline = started_at + FIRE_PULSES * FIRE_INTERVAL_US;
    let fire = ConflictKey::Element(DotElement::Fire);
    owner
        .tick_spell_periodic_at(actor, session, SemanticTimeMicros::from_micros(deadline - 1))
        .await;
    let before = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("burning player")?;
        assert!(
            state.owned_conditions().get(fire).is_some(),
            "Fire must last until its final pulse"
        );
        (state.revision(), state.vitals().health)
    };
    let (_, vitals) = owner
        .tick_spell_periodic_at(actor, session, SemanticTimeMicros::from_micros(deadline))
        .await
        .filter(|(revision, _)| *revision > before.0)
        .ok_or("the final Fire pulse must publish a new vitals revision at its exact deadline")?;
    assert_eq!(vitals.health, before.1 - field_player_hit(2118, 7));
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states.get(&runtime, actor, session).ok_or("player after expiry")?;
    assert!(
        state.owned_conditions().get(fire).is_none(),
        "the final receipt removes Fire"
    );
    Ok(())
}

async fn player_health(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    Ok(owner
        .states
        .spell_states
        .lock()
        .await
        .get(&runtime, actor, session)
        .ok_or("player state")?
        .vitals()
        .health)
}

async fn drive_gift_field_entry(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    rollback: bool,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::field_removal::faults;
    use crate::spell::cast::PlayerSpellState;
    use oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects;
    use oteryn_protocol_oteryn::presentation as wire;
    use oteryn_simulation_determinism::SemanticTimeMicros;
    use std::num::NonZeroU32;

    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    let offered =
        crate::gameplay_transport::native_cue_offer::offered(owner.offered_capabilities(), true);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(
            &offered,
            &[
                6,
                wire::CAPABILITY_PRESENTATION_V1,
                wire::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
            ],
        )
        .ok_or("presentation capability")?;
    let book = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?
        .spell_book();
    let key = &book.spoken("exura").ok_or("exura")?.spell.key;
    let spell_id = (1..=u32::try_from(book.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|i| {
            book.source_indexed(*i)
                .is_some_and(|(spell, _)| &spell.key == key)
        })
        .ok_or("exura index")?
        .get();
    let cooldown = (wire::ActorCooldownKind::Spell, spell_id);
    let _clock = owner.freeze_owner_clock_for_test();
    let now = owner.owner_now().get();
    let deadline = now + 90_000_000;
    let shortened = now + 30_000_000;
    let mut feed = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("victim")?;
        let facts = CharacterCastFacts {
            vocation: crate::spell::Vocation::ElderDruid,
            level: oteryn_gameplay_progression::wheel::WHEEL_LEVEL_OFFSET + 1,
            ..state.character_facts()
        };
        let mut ready = PlayerSpellState::new(facts, 0, 0).ok_or("Wheel-eligible victim")?;
        ready
            .apply_owner_promotion_transition(true, true, Some(u64::MAX))
            .map_err(debug)?;
        let mut effects = WheelRuntimeEffects::default();
        effects.revelation_stages.insert("gift_of_life".into(), 1);
        ready.install_wheel_effects(effects);
        assert!(ready.restore_wheel_gift(0, now));
        ready.install_wheel_gift_spellbook(book);
        // Exercise zero mana on commit and a two-mana shield spend on restaging.
        ready.restore_saved_vitals(1, if rollback { 2 } else { 0 });
        ready.install_equipped_mana_shield(rollback);
        ready
            .cooldowns
            .spells
            .insert(key.clone(), SemanticTimeMicros::from_micros(deadline));
        *state = ready;
        states
            .subscribe_cooldowns(&runtime, actor, admitted, book)
            .ok_or("victim cooldown subscription")?
    };
    let snapshot = feed.take_snapshot().await.ok_or("current cooldown snapshot")?;
    assert_eq!(snapshot.get(&cooldown), Some(&deadline));

    owner.root.await_ready().await?;
    let mut interrupted = rollback.then(|| faults::arm(faults::PLAYER, false));
    let (step, _) = owner
        .ordinary_paced_step(actor, session, StepDirection::West, None, None)
        .await;
    assert_eq!(step.disposition, StepDisposition::Moved);
    if let Some(reached) = interrupted.as_mut() {
        assert_eq!(
            reached.try_recv(),
            Ok(()),
            "field STEP reached its COMMIT fault"
        );
        drop(
            owner
                .optional_spell_lane_permit()
                .await
                .ok_or("field STEP recovery")?,
        );
    }
    let (revision, vitals, attributed_damage) = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("victim")?;
        assert_eq!(
            state.wheel_gift_activation(),
            Some(1),
            "field STEP triggers Gift once"
        );
        assert!(state.vitals().health > 1, "Gift rescues the field victim");
        assert_eq!(state.vitals().mana, state.character_facts().max_mana / 5);
        assert_eq!(
            state.cooldowns.spells[key].get().checked_sub(now),
            Some(30_000_000),
            "Gift leaves 30 seconds on the active instant spell",
        );
        let vitals = state.vitals();
        let health_spent = 1 + vitals.max_health / 5 - vitals.health;
        (
            state.revision(),
            vitals,
            health_spent + if rollback { 2 } else { 0 },
        )
    };
    let published = feed
        .take(generation, None)
        .ok_or("current cooldown subscription")?;
    assert_eq!(published.deadlines, Some([(cooldown, shortened)].into()));
    assert_eq!(published.rescued, Some((revision, vitals)));
    let harm: (i64, i64) = sqlx::query_as(
        "SELECT count(*), COALESCE(sum(damage), 0)::bigint
         FROM game_character_pvp_harm WHERE octet_length(field_occurrence)=32",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(harm, (1, i64::from(attributed_damage)));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn drive_player_field(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    target: crate::foundation::ExactActorRef,
    start: MovementLocalPosition,
    scenario: Scenario,
    harmful: bool,
    output: u32,
) -> TestResult {
    eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=setup");
    let creator_session = admitted.game_session_id;
    let session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
    let mut admitted = admitted;
    admitted.game_session_id = session;
    admitted.runtime_actor = Some(target);
    let selected = admitted.continuity.selected_capabilities;
    admitted.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
    admitted.continuity.selected_capabilities = selected;
    let admissions = FreshAdmissionStore::from_root(harness.root.clone());
    let current = crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, owner.root)
        .retry_durability("field_runes_current_target", || admissions.current_session_at(session))
        .await?
        .0;
    let account:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(current.commit().character_id().as_bytes().as_slice()).fetch_one(&harness.pool).await?;
    admitted.controller = Some(crate::gameplay_transport::connection::ControllerBinding {
        account_id: account.try_into().map_err(|_| "account bytes")?,
        transport: current
            .current_transport()
            .ok_or("current target transport")?,
    });
    admitted.continuity.connection_generation = current.current_connection_generation().get();
    admitted.item_fence = item_fence_of(current);
    if let Scenario::GiftOfLife(rollback) = scenario {
        return drive_gift_field_entry(owner, harness, admitted, target, rollback).await;
    }
    if scenario == Scenario::FollowTargetGone {
        return follow::assert_retired_target_refused(owner, target, session, creator_session)
            .await;
    }
    if let Scenario::EntryRecovery { change_victim } = scenario {
        return entry_recovery::assert_replacement(
            owner,
            harness,
            target,
            session,
            equipped_hit(scenario, output, 0),
            change_victim,
        )
        .await;
    }
    if scenario == Scenario::PendingSoulReward {
        return soul_reward::assert_waits_for_damage(
            owner,
            admitted,
            target,
            session,
            equipped_hit(scenario, output, 0),
        )
        .await;
    }
    if scenario == Scenario::Death {
        owner.admit_progression_session(&mut admitted).await;
        assert!(
            owner.progression_binding(session).is_some(),
            "the actual death owner requires its admitted progression binding"
        );
    }
    if scenario == Scenario::DepartedCaster {
        let creator = owner
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .find(|(_, held, _)| *held == creator_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("creator")?;
        owner
            .runtime
            .lock()
            .await
            .record_control_loss(
                creator,
                creator_session,
                oteryn_gameplay_entities::ControlLossMark {
                    epoch: 1,
                    grace_deadline: i64::MAX,
                },
            )
            .map_err(debug)?;
    }
    if let Scenario::LevelDuringRecovery { committed } = scenario {
        use crate::durability::character_progression::{
            ExperienceAwardRequest, ExperienceRewardOccurrence,
        };
        use crate::gameplay_transport::{
            actor_spell::player_field::FIELD_RESTAGE_BUSY_LANE, field_removal::faults,
            level_up_live::leveled_character,
        };

        use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
        use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

        owner.admit_progression_session(&mut admitted).await;
        let formula = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let before_build = DurableBuildState::default();
        owner
            .root
            .commit_character_build(
                owner.character,
                &harness.node,
                read_field_setup_fence(owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(93)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    after: convert_vocation(formula, &before_build, "monk").map_err(debug)?,
                    before: before_build,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("level target fence")?;
        let binding = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        let progression = owner
            .root
            .read_character_progression(owner.character, fence.character_id)
            .await?
            .ok_or("current progression")?;
        let before = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, target, session)
                .ok_or("field target")?
                .character_facts()
                .level
        };
        let threshold = binding
            .policy
            .thresholds
            .iter()
            .find(|threshold| threshold.level > progression.level.max(before))
            .ok_or("next level")?;
        let amount = threshold
            .minimum_experience
            .checked_sub(progression.total_experience)
            .map_err(debug)?;
        let award = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_experience(
                owner.root,
                owner.character,
                &harness.node,
                fence,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount,
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
                None,
            )
            .await?;
        assert_eq!(leveled_character(&award), Some(fence.character_id));
        owner.states.level_refresh.mark(leveled_character(&award));
        assert!(
            threshold.level > before,
            "award must advance the live level"
        );

        let pusher = owner
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .find(|(_, session, _)| *session == creator_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("pusher")?;
        let intent = {
            let mut runtime = owner.runtime.lock().await;
            for (x, y) in [(start.x, start.y + 1), (start.x + 1, start.y + 1)] {
                let at = runtime.read_actor_position(pusher).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(at, MovementLocalPosition { x, y, ..start })
                    .map_err(debug)?;
            }
            let target_entity = runtime
                .visible_entities()
                .players
                .into_iter()
                .find(|entity| entity.actor == target)
                .ok_or("push target")?;
            let destination = owner
                .wire_position_frame(&runtime)
                .and_then(|frame| {
                    frame.project(MovementLocalPosition {
                        x: start.x + 1,
                        ..start
                    })
                })
                .ok_or("field destination")?;
            CreaturePushIntent {
                target: EntityRef {
                    identity: target.placement_identity(),
                    generation: target_entity.generation,
                },
                destination,
            }
        };
        let mut interrupted = faults::arm(faults::PLAYER, committed);
        // The forced STEP drains its publication through the lane, which would resolve the
        // field entry at once. The busy-lane seam keeps it parked for the refresh below.
        assert_eq!(
            FIELD_RESTAGE_BUSY_LANE
                .scope(
                    (),
                    owner.push_creature_now(pusher, creator_session, intent),
                )
                .await,
            CreaturePushDisposition::Moved
        );
        assert_eq!(
            interrupted.try_recv(),
            Ok(()),
            "the pushed target's field attempt parked"
        );
        owner.refresh_level_up_vitals(target, session).await;
        let deferred = owner.states.level_refresh.is_marked(fence.character_id);
        drop(
            owner
                .optional_spell_lane_permit()
                .await
                .ok_or("field recovery left the lane parked")?,
        );
        assert!(
            deferred,
            "level refresh must preserve the retained field predecessor"
        );
        owner.refresh_level_up_vitals(target, session).await;
        assert!(!owner.states.level_refresh.is_marked(fence.character_id));
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, target, session)
                    .ok_or("field target")?
                    .character_facts()
                    .level,
                threshold.level
            );
        }

        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_field_cycles")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(receipts, 1, "recovery installed one occurrence");
        return Ok(());
    }
    if let Scenario::StepContention(contention) = scenario {
        return step_contention::assert_peer_position_available(
            owner, harness, target, session, creator_session, equipped_hit(scenario, output, 0), contention,
        ).await;
    }
    if scenario == Scenario::StepCommit {
        // A deferred constraint trigger reaches PostgreSQL's real COMMIT and
        // holds it until the unrelated player's position read has been polled.
        sqlx::raw_sql(
            "CREATE FUNCTION hold_field_cycle_commit() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_advisory_xact_lock(48048); RETURN NEW; END $$;
             CREATE CONSTRAINT TRIGGER hold_field_cycle_commit
             AFTER INSERT ON game_player_field_cycles DEFERRABLE INITIALLY DEFERRED
             FOR EACH ROW EXECUTE FUNCTION hold_field_cycle_commit();",
        )
        .execute(&harness.pool)
        .await?;
        let observer = owner
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .find(|(_, session, _)| *session == creator_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("position observer")?;
        let mut hold = harness.pool.begin().await?;
        let blocker: i32 =
            sqlx::query_scalar("SELECT pg_backend_pid() FROM pg_advisory_xact_lock(48048)")
                .fetch_one(&mut *hold)
                .await?;
        let step = owner.ordinary_paced_step(target, session, StepDirection::West, None, None);
        let observe = async {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                         AND $1=ANY(pg_blocking_pids(pid)) AND query = 'COMMIT')",
                    )
                    .bind(blocker)
                    .fetch_one(&harness.pool)
                    .await?;
                    if waiting {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            }).await??;
            let observation = owner.observe_actor_position(observer);
            tokio::pin!(observation);
            let ready = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(observation.as_mut(), cx))
            })
            .await;
            hold.rollback().await?;
            assert!(
                matches!(ready, std::task::Poll::Ready(Some(_))),
                "field STEP COMMIT held the Channel runtime"
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let ((step, _), observed) = tokio::join!(step, observe);
        observed?;
        assert!(
            step.moved_to.is_some(),
            "released field commit must move: {step:?}"
        );
        return Ok(());
    }
    if scenario == Scenario::HolderBusy {
        use std::time::{Duration, Instant};
        let origin = owner
            .runtime
            .lock()
            .await
            .read_actor_position(target)
            .map_err(debug)?;
        // Retain checkout for the entire command budget. No SQL transaction is
        // open while waiting and neither Channel guard nor the spell lane is held.
        let held = owner.root.issue_ready_semantic_pass().await?;
        let started = Instant::now();
        let unavailable = owner.acquire_field_step_pass().await;
        assert!(
            matches!(
                unavailable,
                Err(crate::gameplay_transport::connection::AdmissionRefusal::Unavailable)
            ),
            "persistent contention must refuse"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(500),
            "command retry budget executed"
        );
        {
            let mut turn = Some(crate::gameplay_transport::actor_spell::field_step_ingress::FieldStepTurn {
                permit: owner.spell_lane.try_acquire_unparked().ok_or("field lane")?,
                runtime: owner.runtime.lock().await,
                states: owner.states.spell_states.lock().await,
                objects: Some(owner.door.lock().await),
            });
            let blocking = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
            let now = owner.owner_now().get();
            let result = owner
                .step_with_field_ingress(
                    &mut turn,
                    unavailable,
                    target,
                    session,
                    now,
                    crate::movement::CardinalStep::West,
                    &blocking,
                    None,
                    None,
                )
                .await;
            assert!(matches!(
                result,
                Err(crate::movement::MovementError::NotQualified)
            ));
            assert_eq!(turn.as_ref().ok_or("rejected step turn")?.runtime.read_actor_position(target).map_err(debug)?, origin);
        }
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let held = owner.root.issue_ready_semantic_pass().await?;
        // Poll checkout once while occupied, then release on that observation.
        // This condition-driven handshake makes the regression red without relying
        // on a guessed sleep, and proves both Channel locks remain available.
        let pass = owner.acquire_field_step_pass();
        tokio::pin!(pass);
        let polled = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(pass.as_mut(), cx))
        })
        .await;
        assert!(polled.is_pending(), "busy field checkout must wait");
        assert!(owner.runtime.try_lock().is_ok());
        assert!(owner.states.spell_states.try_lock().is_ok());
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let pass = pass.await.map_err(debug)?;
        use crate::gameplay_transport::actor_spell::field_step_ingress::{FIELD_STEP_READ, FieldStepTurn};
        use std::sync::Arc;
        let blocking = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
        let now = owner.owner_now().get();
        {
            let mut turn = Some(FieldStepTurn {
                permit: owner.spell_lane.try_acquire_unparked().ok_or("field lane")?,
                runtime: owner.runtime.lock().await,
                states: owner.states.spell_states.lock().await,
                objects: Some(owner.door.lock().await),
            });
            let read = Arc::new(tokio::sync::Notify::new());
            let resume = Arc::new(tokio::sync::Notify::new());
            let stepping = FIELD_STEP_READ.scope(
                std::cell::Cell::new(Some((Arc::clone(&read), Arc::clone(&resume)))),
                owner.step_with_field_ingress(&mut turn, Ok(pass), target, session, now,
                    crate::movement::CardinalStep::West, &blocking, None, None),
            );
            tokio::pin!(stepping);
            tokio::select! {
                _ = read.notified() => {},
                result = &mut stepping => return Err(format!("STEP ended before detached read: {result:?}").into()),
            }
            assert!(owner.runtime.try_lock().is_ok());
            assert!(owner.states.spell_states.try_lock().is_ok());
            assert!(owner.door.try_lock().is_ok());
            // An intervening owner takes a new lane generation. The previous
            // SQL read may no longer publish against that predecessor.
            let intervening = owner.spell_lane.try_observe_read_fence().ok_or("detached lane")?;
            drop(owner.spell_lane.try_resume_read(&intervening).ok_or("intervening lane owner")?);
            resume.notify_one();
            assert!(matches!(stepping.await, Err(crate::movement::MovementError::NotQualified)));
            assert_eq!(owner.runtime.lock().await.read_actor_position(target).map_err(debug)?, origin);
        }
        let pass = owner.acquire_field_step_pass().await.map_err(debug)?;
        let mut turn = Some(FieldStepTurn {
            permit: owner.optional_spell_lane_permit().await.ok_or("resumed lane")?,
            runtime: owner.runtime.lock().await,
            states: owner.states.spell_states.lock().await,
            objects: Some(owner.door.lock().await),
        });
        let result = owner
            .step_with_field_ingress(
                &mut turn,
                Ok(pass),
                target,
                session,
                now,
                crate::movement::CardinalStep::West,
                &blocking,
                None,
                None,
            )
            .await;
        assert!(result.is_ok(), "released holder must move: {result:?}");
        assert_ne!(turn.as_ref().ok_or("resumed step turn")?.runtime.read_actor_position(target).map_err(debug)?, origin);
        eprintln!("NBROUTE-3 executed persistent rejection and released-holder field STEP");
        return Ok(());
    }
    if scenario == Scenario::RecollectStep {
        use crate::gameplay_transport::actor_spell::field_step_ingress::FIELD_STEP_READ;
        use std::sync::Arc;
        use tokio::sync::Notify;

        let origin = owner.runtime.lock().await.read_actor_position(target).map_err(debug)?;
        let read = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let step = FIELD_STEP_READ.scope(
            std::cell::Cell::new(Some((Arc::clone(&read), Arc::clone(&resume)))),
            owner.ordinary_paced_step(target, session, StepDirection::West, Some(origin), None),
        );
        tokio::pin!(step);
        tokio::select! {
            () = read.notified() => {},
            result = &mut step => return Err(format!("STEP finished before detached read: {result:?}").into()),
        }
        let predecessor = owner.spell_lane.try_observe_read_fence().ok_or("detached lane")?;
        drop(owner.spell_lane.try_resume_read(&predecessor).ok_or("intervening lane owner")?);
        assert_eq!(owner.runtime.lock().await.read_actor_position(target).map_err(debug)?, origin);
        resume.notify_one();

        let (outcome, _) = step.await;
        assert_eq!(outcome.disposition, StepDisposition::Moved, "{outcome:?}");
        let current = owner.runtime.lock().await.read_actor_position(target).map_err(debug)?;
        assert_eq!(origin.revision().checked_add(1), Some(current.revision()));
        assert_eq!(origin.position().x.checked_sub(1), Some(current.position().x));
        assert_eq!(origin.position().y, current.position().y);
        assert_eq!(origin.position().floor, current.position().floor);
        return Ok(());
    }
    if let Scenario::RetainedStep(spite_fault) = scenario {
        use crate::gameplay_transport::{
            actor_spell::field_step_ingress::FIELD_STEP_BEFORE_RESUME,
            paced_movement::STEP_SPITE_RESOLUTION_FAULT,
        };
        use std::sync::Arc;
        use tokio::sync::Notify;
        let step = || owner.ordinary_paced_step(target, session, StepDirection::West, None, None);
        let (outcome, _) = if spite_fault {
            STEP_SPITE_RESOLUTION_FAULT
                .scope((target, session, std::cell::Cell::new(false)), async {
                    let result = step().await;
                    assert!(STEP_SPITE_RESOLUTION_FAULT.with(|(_, _, fired)| fired.get()));
                    result
                })
                .await
        } else {
            let barrier = Arc::new((Notify::new(), Notify::new()));
            let moved = FIELD_STEP_BEFORE_RESUME.scope(Arc::clone(&barrier), step());
            tokio::pin!(moved);
            tokio::select! {
                () = barrier.0.notified() => {}
                result = &mut moved => return Err(format!("STEP finished before lane resumption: {result:?}").into()),
            }
            let intervening = owner
                .spell_lane
                .acquire()
                .await
                .map_err(|_| "intervening lane")?;
            barrier.1.notify_one();
            let result = moved.await;
            drop(intervening);
            result
        };
        assert_eq!(outcome.disposition, StepDisposition::Moved);
        assert!(owner.states.step_publications.contains(target, session));
        assert!(
            owner
                .drain_step_publication(target, session)
                .await
                .is_ok_and(|at| at.is_some())
        );
        assert!(!owner.states.step_publications.contains(target, session));
        return Ok(());
    }
    if scenario == Scenario::EquippedRollback {
        // Reserve the holder before taking the lane, and finish this probe before
        // starting the victim's serve cadence. Waiting for SQL under a lane permit
        // is forbidden, even when the fixture only wants to simulate contention.
        let pass = owner.root.issue_ready_semantic_pass().await?;
        let permit = owner
            .spell_lane
            .try_acquire_unparked()
            .ok_or("contended field lane")?;
        {
            let step =
                owner.ordinary_paced_step(target, session, StepDirection::West, None, None);
            tokio::pin!(step);
            let polled = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(step.as_mut(), cx))
            })
            .await;
            assert!(
                polled.is_pending(),
                "STEP must await the occupied field lane, got {polled:?}"
            );
        }
        drop(permit);
        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
    }
    let original = player_health(owner, target, session).await?;
    let initial_damage = if matches!(scenario, Scenario::Aged | Scenario::DepartedCaster) {
        20
    } else if harmful {
        equipped_hit(scenario, output, 0)
    } else {
        0
    };
    let (server, client) = tokio::io::duplex(1 << 20);
    let serving = async {
        // Close this endpoint on return so a waiting client observes EOF.
        let mut server = server;
        serve_admitted(&mut server, admitted, owner, FIELD_SCENARIO_LIVENESS).await
    };
    let driving = async {
        let mut client = client;
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=snapshot");
        loop {
            let frame = read_frame(&mut client).await.map_err(|error| {
                format!("FIELD-RUNES victim scenario={scenario:?} stage=snapshot: {error}")
            })?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=ready");
        if scenario == Scenario::Aged {
            wait_field_client(&mut client, std::time::Duration::from_secs(6)).await?;
        }
        if scenario == Scenario::Death {
            client.shutdown().await?;
            return Ok(());
        }
        let step = async |client: &mut tokio::io::DuplexStream, id, direction, replay| -> TestResult {
            eprintln!(
                "FIELD-RUNES victim scenario={scenario:?} stage=step command={id} replay={replay}"
            );
            if id > 1 {
                // Drive the actor-owned pacing clock instead of guessing its deadline. If the
                // fixed sleep wakes just before the deadline, the connection buffers this step
                // and its cadence can race the field owner for the next semantic pass.
                if let Some(due) = owner.actor_step_deadline_now(target).await {
                    tokio::time::sleep_until(due).await;
                }
            }
            let frame = test_command(
                id,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &encode_step_intent(direction),
            );
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let frame = read_frame(client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        decode_step_result(result.payload).map_err(debug)?,
                        StepDisposition::Moved,
                        "scenario={scenario:?} step={id} replay={replay}"
                    );
                    if replay {
                        assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    }
                    break;
                }
            }
            Ok(())
        };
        for (id, direction, replay) in [
            (1, StepDirection::West, false),
            (1, StepDirection::West, true),
            (2, StepDirection::North, false),
        ] {
            step(&mut client, id, direction, replay).await?;
            eprintln!(
                "FIELD-RUNES victim scenario={scenario:?} stage=reconciliation command={id} replay={replay}"
            );
            drop(
                owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("player field reconciliation")?,
            );
            assert_eq!(
                player_health(owner, target, session).await?,
                original - initial_damage,
                "scenario={scenario:?} output={output} step={id} replay={replay}: the actual player entry owner enforces protection and World policy; replay does no extra damage"
            );
        }
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=harm");
        let harm:(i64,i64)=sqlx::query_as("SELECT count(*),COALESCE(sum(damage),0)::bigint FROM game_character_pvp_harm WHERE octet_length(field_occurrence)=32").fetch_one(&harness.pool).await?;
        assert_eq!(
            harm,
            if harmful && scenario != Scenario::DepartedCaster {
                (1, i64::from(equipped_hit(scenario, output, 0)))
            } else {
                (0, 0)
            }
        );
        if matches!(scenario, Scenario::PzTick | Scenario::NoPvpTick) {
            // Route the final move through the same connection as its periodic turns.
            step(&mut client, 3, StepDirection::North, false).await?;
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(target)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: start.x + 1,
                    y: start.y - 2,
                    floor: start.floor
                }
            );
        }
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=shutdown");
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = join_two(serving, driving).await;
    result.map_err(|error| format!("FIELD-RUNES victim scenario={scenario:?}: {error}"))?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    if scenario == Scenario::Death {
        // The wire phase ended at SnapshotCommit. Its vitals cadence can no
        // longer compete for the holder or settle this death before inspection.
        owner.root.await_ready().await?;
        let (outcome, _) = owner
            .ordinary_paced_step(target, session, StepDirection::West, None, None)
            .await;
        assert_eq!(outcome.disposition, StepDisposition::Moved);
        let death = {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .player_death(&runtime, target, session)
                .ok_or("field lethal receipt")?
        };
        assert_eq!(player_health(owner, target, session).await?, 0);
        let creator = owner
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .find(|(_, held, _)| *held == creator_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("creator actor")?;
        owner.root.await_ready().await?;
        let (moved, _) = owner
            .ordinary_paced_step(creator, creator_session, StepDirection::West, None, None)
            .await;
        assert_eq!(
            moved.disposition,
            StepDisposition::Moved,
            "the real respawn landing must be free"
        );
        // Retry settlement of this exact death until the durable owner refills the actor.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let _ = owner.respawn_after_death(target, session, death).await;
                if player_health(owner, target, session).await? > 0 {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await??;
        {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(target)
                    .map_err(debug)?
                    .position(),
                runtime.respawn_position()
            );
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .player_death(&runtime, target, session)
                    .is_none()
            );
        }
        let deaths:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(101).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(deaths, 1, "the real field death is settled durably once");
        let points:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_unjustified_points WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            points, 1,
            "field harm receipts supply the real death ledger"
        );
        return Ok(());
    }
    if scenario == Scenario::RevokedCaster {
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=current-source");
        let creator = owner
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .find(|(_, held, _)| *held == creator_session)
            .map(|(actor, _, _)| *actor)
            .ok_or("creator")?;
        let current = crate::gameplay_transport::AdmissionRetryBudget::for_root(&creator_session, owner.root)
            .retry_durability("field_runes_current_source", || admissions.current_session_at(creator_session))
            .await?
            .0;
        let controller = crate::gameplay_transport::connection::ControllerBinding {
            account_id: id(40),
            transport: current.current_transport().ok_or("creator transport")?,
        };
        eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=control-loss");
        assert_eq!(
            owner
                .commit_control_loss(
                    crate::foundation::GameSessionId::decode(&id(50)).map_err(debug)?,
                    creator,
                    controller
                )
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
    }
    eprintln!("FIELD-RUNES victim scenario={scenario:?} stage=skull");
    let skull:bool=sqlx::query_scalar("SELECT COALESCE((SELECT white_skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid),false)").bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
    assert!(
        skull
            == (harmful && !matches!(scenario, Scenario::Hardcore | Scenario::DepartedCaster)),
        "only incidental field harm gives a skull, including with secure mode on"
    );
    Ok(())
}

// These are the actual map readers used by monster movement/pathing and sight,
// in the same sealed scope transaction used by the production owner cycle.
async fn qualify_barrier_consumers(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    start: MovementLocalPosition,
    definition: u32,
) -> TestResult {
    use crate::durability::spell_item_transaction::{
        assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
    };
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("barrier consumer lane")?;
    let runtime = owner.runtime.lock().await;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let room = owner
        .rooms()
        .gate_field_step_ingress()
        .ok_or("field room")?;
    let pass = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()) {
                Ok(pass) => break Ok(pass),
                Err(crate::durability::DurabilityError::RootNotReady) => {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await
                }
                Err(error) => break Err(debug(error)),
            }
        }
    })
    .await
    .map_err(debug)??;
    let mut context = (owner, &*runtime, &permit);
    pass.run_with_context(&mut context, |holder, deadline, context| {
        Box::pin(async move {
            let (owner, runtime, permit) = context;
            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
            let binding = runtime.binding();
            let scope = binding.runtime_scope();
            let authority = assert_spell_item_scope_in_transaction(
                &mut tx,
                permit,
                owner.root,
                owner.character,
                owner.holder,
                scope,
                binding.scope_generation().get(),
            )
            .await
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            let objects = owner.door.lock().await;
            let mut map = crate::movement::monster_map::CurrentMonsterMap::new(
                &mut tx, &authority, runtime, room, &objects, native,
            );
            let target = MovementLocalPosition {
                x: start.x + 1,
                ..start
            };
            let behind = MovementLocalPosition {
                x: start.x + 2,
                ..start
            };
            assert_eq!(
                map.read(runtime, target).await,
                Some(matches!(definition, 10181 | 10182)),
                "monster pathing observes the effective barrier collision"
            );
            map.read_sight(runtime, start, behind).await;
            assert!(map.validate_transaction(runtime).await);
            assert_eq!(
                map.view().sight(start, behind),
                !matches!(definition, 2128 | 10181),
                "Magic Wall blocks the real sight/projectile ray; Wild Growth does not"
            );
            tx.rollback().await?;
            Ok(())
        })
    })
    .await
    .map_err(debug)?;
    Ok(())
}

// A real assignment replacement fences the predecessor. Rebuild its volatile
// runtime and publish readiness through the owning API before the expiry pass.
async fn qualify_field_restart(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
) -> TestResult<crate::foundation::ExactActorRef> {
    let peer = super::corpse_decay_fixtures::restart_channel_owner(owner, harness).await?;
    assert_eq!(
        projected_field_count(owner, peer, 2120).await?,
        0,
        "an old-generation field is never projected into the new channel incarnation"
    );
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    let retired: i64 = sqlx::query_scalar("SELECT count(*) FROM game_field_restart_retirements")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(
        retired, 1,
        "the current fenced owner retires a transformed field without adopting its lineage"
    );
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    let again: i64 = sqlx::query_scalar("SELECT count(*) FROM game_field_restart_retirements")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(
        again, retired,
        "retrying the recovery pass never retires twice"
    );
    Ok(peer)
}
